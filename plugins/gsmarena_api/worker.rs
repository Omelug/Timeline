use super::db::{Brand, Phone, PluginDb};
use super::scraper::{self};
use super::spec_map;
use crate::plugin::{EventImport, ImportData};
use crate::workers::WorkerHandle;
use chrono::Utc;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub type ImportQueue = Arc<Mutex<Vec<(String, ImportData)>>>;

// ── Staleness helpers ─────────────────────────────────────────────────────────

fn phones_ttl(db: &PluginDb) -> i64 {
    db.get_setting("phones_ttl_days")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}
fn brands_ttl(db: &PluginDb) -> i64 {
    db.get_setting("brands_ttl_days")
        .and_then(|s| s.parse().ok())
        .unwrap_or(7)
}
fn details_ttl(db: &PluginDb) -> i64 {
    db.get_setting("details_ttl_days")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}
fn download_delay_ms(db: &PluginDb) -> u64 {
    db.get_setting("download_delay_secs")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(3)
        * 1000
}
fn is_stale(fetched_at: Option<chrono::DateTime<Utc>>, ttl_days: i64) -> bool {
    if ttl_days == 0 {
        return false;
    }
    if ttl_days < 0 {
        return true;
    }
    match fetched_at {
        None => true,
        Some(t) => (Utc::now() - t).num_days() >= ttl_days,
    }
}

// ── Proxy helpers ─────────────────────────────────────────────────────────────

/// Auto-releases the held proxy on drop.
struct ProxyGuard(pub Option<String>);

impl Drop for ProxyGuard {
    fn drop(&mut self) {
        if let Some(ref url) = self.0 {
            crate::proxy::release(url);
        }
    }
}

const PROXY_CONNECT_WAIT_MS: u64 = 1_000;

/// Acquire the best available proxy (LRU, never-used first).
/// - Pool disabled/empty → Ok(None), no wait.
/// - All proxies in use  → pause "No valid proxy" until one is released.
/// - Got proxy          → wait 5 s for connection establishment, then Ok(Some(url)).
/// Returns Err(()) if cancelled while waiting.
fn acquire_proxy(handle: &WorkerHandle) -> Result<Option<String>, ()> {
    loop {
        // Read wake_count and request() under the same lock so we never miss a release.
        let arc = crate::proxy::pool();
        let (result, start) = {
            let mut p = arc.lock().unwrap();
            let r = p.request();
            let w = p.wake_count;
            (r, w)
        };
        match result {
            crate::proxy::ProxyRequest::Proxy(url) => {
                handle.log(format!("Proxy acquired: {url}"));
                if sleep_interruptible(handle, PROXY_CONNECT_WAIT_MS) {
                    return Err(());
                }
                return Ok(Some(url));
            }
            crate::proxy::ProxyRequest::NoProxy => return Ok(None),
            crate::proxy::ProxyRequest::AllInUse => {
                if handle.self_pause_with_wakeup(
                    "⚠ No valid proxy — waiting for a free one…",
                    move || crate::proxy::pool().lock().unwrap().wake_count != start,
                ) {
                    return Err(());
                }
            }
        }
    }
}

/// Release current proxy and acquire a new one (5 s wait included).
/// Returns true if cancelled.
fn switch_proxy(handle: &WorkerHandle, proxy: &mut Option<String>) -> bool {
    if let Some(ref url) = *proxy {
        crate::proxy::report_error(url);
        crate::proxy::release(url);
        *proxy = None;
    }
    match acquire_proxy(handle) {
        Ok(p) => {
            *proxy = p;
            false
        }
        Err(()) => true,
    }
}

// ── HTTP fetch with rate-limit retry ─────────────────────────────────────────

/// Fetch URL using the worker's current proxy. On connection failure the proxy is
/// released and a new one acquired (5 s wait). Returns Err("cancelled") if stopped.
pub(crate) fn fetch_with_retry(
    url: &str,
    handle: &WorkerHandle,
    pause_on_rl: bool,
    proxy: &mut Option<String>,
) -> Result<String, String> {
    let mut delay_ms = 2_000u64;
    let mut attempt = 0u32;
    loop {
        match scraper::get_raw(url, proxy.as_deref()) {
            Ok(html) => {
                if let Some(ref u) = *proxy {
                    crate::proxy::report_success(u);
                }
                return Ok(html);
            }
            Err(e) if e == "CLOUDFLARE" => {
                if handle.self_pause("⛔ Cloudflare protection detected — paused. Try again later or from a different network.") {
                    return Err("cancelled".into());
                }
                delay_ms = 2_000;
                attempt = 0;
            }
            Err(e) if e == "RATELIMIT" => {
                if pause_on_rl {
                    // Switch to a different proxy IP — same IP stays rate-limited
                    handle.message("⚠ Rate limited — switching proxy…".to_string());
                    if switch_proxy(handle, proxy) {
                        return Err("cancelled".into());
                    }
                    delay_ms = 2_000;
                    attempt = 0;
                } else {
                    attempt += 1;
                    if attempt >= 4 {
                        return Err("Rate limited — giving up after 4 attempts".into());
                    }
                    handle.message(format!(
                        "⚠ Rate limited — waiting {}s ({attempt}/3)…",
                        delay_ms / 1000
                    ));
                    if sleep_interruptible(handle, delay_ms) {
                        return Err("cancelled".into());
                    }
                    delay_ms = (delay_ms * 2).min(60_000);
                }
            }
            Err(e)
                if e.contains("Dns Failed")
                    || e.contains("Name or service not known")
                    || e.contains("Connection refused")
                    || e.contains("Connection Failed")
                    || e.contains("Proxy failed")
                    || e.contains("timed out")
                    || e.contains("EOF")
                    || e.contains("reset")
                    || e.contains("broken pipe")
                    || e.contains("Header field")
                    || e.contains("Network Error")
                    || e.contains("Wrong number of tokens")
                    || e.contains("Bad Status")
                    || e.contains("error sending request") =>
            {
                handle.log(format!("⚠ Connection error: {e}"));
                handle.message("⚠ Connection failed — switching proxy…".to_string());
                if switch_proxy(handle, proxy) {
                    return Err("cancelled".into());
                }
                delay_ms = 2_000;
                attempt = 0;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Sleep for `ms` milliseconds in 100 ms chunks, checking for cancel/pause each chunk.
/// Returns true if the worker was cancelled.
fn sleep_interruptible(handle: &WorkerHandle, ms: u64) -> bool {
    let steps = (ms / 100).max(1);
    for _ in 0..steps {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if handle.poll() {
            return true;
        }
    }
    false
}

fn polite_delay(handle: &WorkerHandle, delay_ms: u64) -> bool {
    sleep_interruptible(handle, delay_ms)
}

/// Construct next-page URL by incrementing the `-pN` suffix.
fn url_next_page(url: &str) -> Option<String> {
    let base = url.strip_suffix(".php")?;
    if let Some((stem, n_str)) = base.rsplit_once("-p") {
        if let Ok(n) = n_str.parse::<u32>() {
            return Some(format!("{stem}-p{}.php", n + 1));
        }
    }
    Some(format!("{base}-p2.php"))
}

// ── Brand list ────────────────────────────────────────────────────────────────

fn ensure_brands(
    db: &PluginDb,
    handle: &WorkerHandle,
    pause_on_rl: bool,
    proxy: &mut Option<String>,
) -> Result<Vec<Brand>, String> {
    let ttl = brands_ttl(db);
    if !is_stale(db.brands_fetched_at(), ttl) && db.brand_count() > 0 {
        handle.log("Using cached brand list");
        return db.get_brands().map_err(|e| format!("DB: {e}"));
    }
    handle.message("Fetching brand list from GSMArena…");
    let html = fetch_with_retry(
        &format!("{}/makers.php3", scraper::BASE),
        handle,
        pause_on_rl,
        proxy,
    )?;
    let brands = scraper::parse_brands(&html)?;
    for b in &brands {
        db.upsert_brand(b).map_err(|e| format!("DB: {e}"))?;
    }
    handle.message(format!("Saved {} brands", brands.len()));
    Ok(brands)
}

// ── Phone listing for a brand ─────────────────────────────────────────────────

fn ensure_brand_phones(
    db: &PluginDb,
    brand: &Brand,
    handle: &WorkerHandle,
    proxy: &mut Option<String>,
) -> Result<usize, String> {
    let ttl = phones_ttl(db);
    if !is_stale(db.brand_phones_fetched_at(&brand.id), ttl)
        && db.phone_count_for_brand(&brand.id) > 0
    {
        handle.log(format!(
            "{}: using cached phone list ({} phones)",
            brand.name,
            db.phone_count_for_brand(&brand.id)
        ));
        return Ok(db.phone_count_for_brand(&brand.id) as usize);
    }

    handle.message(format!("Fetching phone list for {}…", brand.name));

    let pause_on_rl = db.get_setting("pause_on_ratelimit").as_deref() != Some("false");
    let delay_ms = download_delay_ms(db);
    let mut count = 0usize;
    let now = Utc::now();
    let mut next_url: Option<String> = Some(format!("{}/{}.php", scraper::BASE, brand.id));
    while let Some(url) = next_url {
        if handle.poll() {
            return Err("cancelled".into());
        }
        handle.log(format!("GET {url}"));
        let html = match fetch_with_retry(&url, handle, pause_on_rl, proxy) {
            Ok(h) => h,
            Err(e) if e == "HTTP 404" => break,
            Err(e) => return Err(e),
        };
        let (phones, next) = scraper::parse_phones_page(&html)?;
        if phones.is_empty() {
            break;
        }
        for p in &phones {
            db.upsert_phone(&Phone {
                id: p.id.clone(),
                brand_id: brand.id.clone(),
                name: p.name.clone(),
                url: Some(p.url.clone()),
                announced_year: p.announced_year,
                announced_month: p.announced_month,
                fetched_at: now,
                updated_at: now,
            })
            .map_err(|e| format!("DB: {e}"))?;
        }
        count += phones.len();
        let resolved = next
            .map(|h| {
                if h.starts_with("http") {
                    h
                } else {
                    format!("{}/{h}", scraper::BASE)
                }
            })
            .or_else(|| url_next_page(&url));
        next_url = resolved;
        if next_url.is_some() {
            handle.log(format!(
                "{}: {count} phones so far, fetching next page…",
                brand.name
            ));
            if sleep_interruptible(handle, delay_ms) {
                return Err("cancelled".into());
            }
        }
        if count >= 2000 {
            break;
        } // ponytail: guard against broken pagination loops
    }

    handle.log(format!("{}: cached {} phones", brand.name, count));
    Ok(count)
}

// ── Phone detail fetching ─────────────────────────────────────────────────────

/// Upsert variant phones from a stored variants_json (runs on cache hit so variants are
/// always registered even without re-fetching the HTML).
fn register_stored_variants(
    db: &PluginDb,
    row: &super::db::PhoneDetailRow,
    phone_id: &str,
    brand_id: &str,
) {
    let Some(ref vj) = row.variants_json else {
        return;
    };
    let Ok(variants) = serde_json::from_str::<Vec<(String, String, String)>>(vj) else {
        return;
    };
    let now = Utc::now();
    for (model_num, vname, _) in &variants {
        let composite_id = format!("{phone_id}--{model_num}");
        let _ = db.upsert_phone(&Phone {
            id: composite_id,
            brand_id: brand_id.to_string(),
            name: vname.clone(),
            url: None,
            announced_year: None,
            announced_month: None,
            fetched_at: now,
            updated_at: now,
        });
    }
}

fn ensure_phone_detail(
    db: &PluginDb,
    phone_id: &str,
    brand_id: &str,
    phone_name: &str,
    url: &str,
    handle: &WorkerHandle,
    pause_on_rl: bool,
    proxy: &mut Option<String>,
) -> Result<bool, String> {
    let ttl = details_ttl(db);
    let cached = db.get_phone_detail(phone_id);
    if !is_stale(cached.as_ref().map(|r| r.fetched_at), ttl) && cached.is_some() {
        // Cache hit: re-register variants so they appear as separate phones/events
        if let Some(ref row) = cached {
            register_stored_variants(db, row, phone_id, brand_id);
        }
        return Ok(false);
    }

    let html = fetch_with_retry(url, handle, pause_on_rl, proxy)?;
    let detail = scraper::parse_phone_detail(&html);
    if detail.specs.is_empty() {
        return Err("BLOCKED".into());
    }
    db.upsert_phone_detail(phone_id, &detail.specs, &detail.variants)
        .map_err(|e| format!("DB: {e}"))?;
    // Register per-variant phones (composite ID: {phone_id}--{model_num}) so each
    // becomes a separate event; they all inherit this page's specs.
    let now = Utc::now();
    for (model_num, vname, _) in &detail.variants {
        let _ = db.upsert_phone(&Phone {
            id: format!("{phone_id}--{model_num}"),
            brand_id: brand_id.to_string(),
            name: vname.clone(),
            url: None,
            announced_year: None,
            announced_month: None,
            fetched_at: now,
            updated_at: now,
        });
    }
    handle.log(format!(
        "  detail: {phone_name} — {} spec categories, {} variants",
        detail.specs.len(),
        detail.variants.len()
    ));
    Ok(true)
}

/// Fetch details for a slice of phones; returns count newly fetched. Err("cancelled") if stopped.
fn fetch_phone_details(
    db: &PluginDb,
    phones: &[Phone],
    handle: &WorkerHandle,
    pause_on_rl: bool,
    proxy: &mut Option<String>,
    delay_ms: u64,
) -> Result<usize, String> {
    let total = phones.len();
    let mut fetched = 0;
    for (i, phone) in phones.iter().enumerate() {
        if handle.poll() {
            return Err("cancelled".into());
        }
        let url = phone.url.as_deref().unwrap_or("");
        if url.is_empty() {
            continue;
        }
        loop {
            match ensure_phone_detail(
                db,
                &phone.id,
                &phone.brand_id,
                &phone.name,
                url,
                handle,
                pause_on_rl,
                proxy,
            ) {
                Ok(true) => {
                    fetched += 1;
                    if polite_delay(handle, delay_ms) {
                        return Err("cancelled".into());
                    }
                    break;
                }
                Ok(false) => break,
                Err(e) if e == "cancelled" => return Err("cancelled".into()),
                Err(e) if e == "BLOCKED" => {
                    handle.message("⛔ Empty page (block) — switching proxy…".to_string());
                    if switch_proxy(handle, proxy) {
                        return Err("cancelled".into());
                    }
                }
                Err(e) => {
                    handle.log(format!("  [{}/{}] {}: {e}", i + 1, total, phone.name));
                    break;
                }
            }
        }
    }
    Ok(fetched)
}

// ── Build ImportData from plugin DB ──────────────────────────────────────────

fn build_events_for_phones(
    db: &PluginDb,
    phones: &[Phone],
    brand_prefix: &str,
    brand_name: &str,
    brand_slug: &str,
    fetch_details: bool,
    smap: &spec_map::SpecMap,
    project_path: &std::path::Path,
) -> Vec<EventImport> {
    phones
        .iter()
        .map(|p| {
            let event_name = if p.name.to_lowercase().starts_with(brand_prefix) {
                p.name.clone()
            } else {
                format!("{} {}", brand_name, p.name)
            };
            let mut tags = vec![format!("gsmarena::{brand_slug}")];
            let mut description = String::new();

            // Variant phones (id contains "--") share their parent's detail page
            let detail_id = if let Some((parent, _)) = p.id.split_once("--") {
                parent
            } else {
                &p.id
            };
            let detail_specs: Option<HashMap<String, HashMap<String, String>>> = db
                .get_phone_detail(detail_id)
                .and_then(|d| serde_json::from_str(&d.specs_json).ok());

            let time = p
                .announced_year
                .map(|y| (y, p.announced_month.unwrap_or(1)))
                .or_else(|| {
                    let text = detail_specs
                        .as_ref()
                        .and_then(|s| s.get("Launch"))
                        .and_then(|l| l.get("Announced").or_else(|| l.get("Status")))
                        .map(|s| s.as_str())
                        .unwrap_or("");
                    let (y, m) = scraper::parse_announced_date(text);
                    y.map(|y| (y, m.unwrap_or(1)))
                })
                .and_then(|(y, m)| chrono::NaiveDate::from_ymd_opt(y, m, 1))
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|dt| dt.and_utc());

            if let Some(specs) = &detail_specs {
                if fetch_details {
                    tags.extend(spec_map::apply_rules(&smap.rules, specs));
                    description =
                        spec_map::specs_to_description(specs, p.url.as_deref().unwrap_or(""));
                    for mn in extract_model_numbers(specs) {
                        if let Some((code, alias)) = super::codename_map::lookup(project_path, &mn)
                        {
                            if !code.is_empty() {
                                tags.push(format!(
                                    "mobile_models::codename::{}",
                                    spec_map::sanitize(&code)
                                ));
                            }
                            if !alias.is_empty() && alias != code {
                                tags.push(format!(
                                    "mobile_models::codename::{}",
                                    spec_map::sanitize(&alias)
                                ));
                            }
                        }
                    }
                }
            }

            EventImport {
                name: event_name,
                time,
                tags,
                description,
            }
        })
        .collect()
}

fn build_import_data(
    db: &PluginDb,
    brand: &Brand,
    fetch_details: bool,
    smap: &spec_map::SpecMap,
    project_path: &std::path::Path,
) -> ImportData {
    let phones = db.get_phones_for_brand(&brand.id).unwrap_or_default();
    let events = build_events_for_phones(
        db,
        &phones,
        &brand.name.to_lowercase(),
        &brand.name,
        &brand.slug,
        fetch_details,
        smap,
        project_path,
    );
    ImportData {
        source_name: brand.name.clone(),
        source_id: format!("gsmarena::{}", brand.id),
        events,
        connections: vec![],
    }
}

// ── Workers ───────────────────────────────────────────────────────────────────

fn capitalize_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Import a single device (and its swiper variants) from a GSMArena device URL.
/// URL fragments like `#p855` are stripped before fetching.
pub fn run_url_import(
    url: String,
    project_path: PathBuf,
    import_queue: ImportQueue,
    handle: WorkerHandle,
) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d,
        Err(e) => {
            handle.error(format!("DB: {e}"));
            return;
        }
    };

    let pause_on_rl = db.get_setting("pause_on_ratelimit").as_deref() != Some("false");
    let fetch_details = db.get_setting("fetch_details").as_deref() != Some("false");

    // Strip fragment (#p855 etc.) and normalize
    let clean_url = url
        .split('#')
        .next()
        .unwrap_or(&url)
        .trim_end_matches('/')
        .to_string();
    let phone_id = clean_url
        .trim_end_matches(".php")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string();
    if phone_id.is_empty() || !phone_id.contains('-') {
        handle.error("Not a valid GSMArena device URL (expected .../device-name-id.php)");
        return;
    }

    let mut guard = ProxyGuard(match acquire_proxy(&handle) {
        Ok(p) => p,
        Err(()) => return,
    });
    let proxy = &mut guard.0;

    handle.message("Fetching device page…".to_string());
    let html = match fetch_with_retry(&clean_url, &handle, pause_on_rl, proxy) {
        Ok(h) => h,
        Err(e) => {
            handle.error(e);
            return;
        }
    };

    let detail = scraper::parse_phone_detail(&html);
    if detail.specs.is_empty() {
        handle.error("No specs found — page may be blocked or URL is not a device page");
        return;
    }

    let phone_name = scraper::parse_phone_name(&html).unwrap_or_else(|| phone_id.replace('_', " "));
    let (brand_id, brand_name) = scraper::parse_phone_brand_link(&html).unwrap_or_else(|| {
        let slug = phone_id.split('_').next().unwrap_or("unknown").to_string();
        (format!("{slug}-phones-0"), capitalize_first(&slug))
    });
    let brand_slug = brand_id
        .split("-phones-")
        .next()
        .unwrap_or("unknown")
        .to_string();

    let now = Utc::now();

    // Store the fetched phone + detail
    let _ = db.upsert_phone(&Phone {
        id: phone_id.clone(),
        brand_id: brand_id.clone(),
        name: phone_name.clone(),
        url: Some(clean_url.clone()),
        announced_year: None,
        announced_month: None,
        fetched_at: now,
        updated_at: now,
    });
    if let Err(e) = db.upsert_phone_detail(&phone_id, &detail.specs, &detail.variants) {
        handle.error(format!("DB: {e}"));
        return;
    }

    // Register variant phones (composite ID); they inherit this page's specs, no separate fetch
    for (model_num, vname, _) in &detail.variants {
        let _ = db.upsert_phone(&Phone {
            id: format!("{phone_id}--{model_num}"),
            brand_id: brand_id.clone(),
            name: vname.clone(),
            url: None,
            announced_year: None,
            announced_month: None,
            fetched_at: now,
            updated_at: now,
        });
    }

    // Build ImportData for this phone + its variants only (not all brand phones)
    let variant_composite_ids: std::collections::HashSet<_> = detail
        .variants
        .iter()
        .map(|(mn, _, _)| format!("{phone_id}--{mn}"))
        .collect();
    let phones_to_import: Vec<_> = db
        .get_phones_for_brand(&brand_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.id == phone_id || variant_composite_ids.contains(&p.id))
        .collect();

    let smap =
        spec_map::SpecMap::load(&project_path, "gsmarena_api", include_str!("spec_map.toml"));
    let events = build_events_for_phones(
        &db,
        &phones_to_import,
        &brand_name.to_lowercase(),
        &brand_name,
        &brand_slug,
        fetch_details,
        &smap,
        &project_path,
    );
    let ev_count = events.len();
    import_queue.lock().unwrap().push((
        "gsmarena_api".into(),
        ImportData {
            source_name: brand_name.clone(),
            source_id: format!("gsmarena::{brand_id}"),
            events,
            connections: vec![],
        },
    ));
    handle.message(format!(
        "{phone_name}: imported {ev_count} event(s) to timeline"
    ));
    handle.done();
}

pub fn run_brand_import(
    query: String,
    project_path: PathBuf,
    import_queue: ImportQueue,
    handle: WorkerHandle,
) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d,
        Err(e) => {
            handle.error(format!("DB: {e}"));
            return;
        }
    };

    let pause_on_rl = db.get_setting("pause_on_ratelimit").as_deref() != Some("false");

    if let Ok(n) = db.clear_empty_phone_details() {
        if n > 0 {
            handle.log(format!(
                "Cleared {n} empty detail record(s) for re-download"
            ));
        }
    }

    let mut guard = ProxyGuard(match acquire_proxy(&handle) {
        Ok(p) => p,
        Err(()) => return,
    });
    let proxy = &mut guard.0;

    let brands = match ensure_brands(&db, &handle, pause_on_rl, proxy) {
        Ok(b) => b,
        Err(e) => {
            handle.error(e);
            return;
        }
    };
    if handle.poll() {
        return;
    }

    let matches: Vec<_> = brands
        .iter()
        .filter(|b| {
            b.name.to_lowercase().contains(&query.to_lowercase())
                || b.slug.to_lowercase().contains(&query.to_lowercase())
        })
        .collect();

    if matches.is_empty() {
        handle.error(format!("No brands matched \"{query}\""));
        return;
    }
    handle.message(format!(
        "Found {} brand(s) matching \"{}\"",
        matches.len(),
        query
    ));

    let fetch_details = db.get_setting("fetch_details").as_deref() != Some("false");
    let delay_ms = download_delay_ms(&db);
    let smap =
        spec_map::SpecMap::load(&project_path, "gsmarena_api", include_str!("spec_map.toml"));

    for brand in &matches {
        if handle.poll() {
            return;
        }

        match ensure_brand_phones(&db, brand, &handle, proxy) {
            Ok(_) => {}
            Err(e) => {
                handle.error(format!("{}: {e}", brand.name));
                return;
            }
        }

        if fetch_details {
            let phones = db.get_phones_for_brand(&brand.id).unwrap_or_default();
            let total = phones.len();
            handle.message(format!(
                "Fetching details for {total} {} phones…",
                brand.name
            ));
            match fetch_phone_details(&db, &phones, &handle, pause_on_rl, proxy, delay_ms) {
                Ok(n) => handle.message(format!(
                    "{}: {n} new details, {} from cache",
                    brand.name,
                    total - n
                )),
                Err(_) => return,
            }
            // Second pass: pick up variant phones discovered via swiper during detail scraping
            let all_phones = db.get_phones_for_brand(&brand.id).unwrap_or_default();
            if all_phones.len() > total {
                let variants: Vec<_> = all_phones
                    .into_iter()
                    .filter(|p| !p.id.contains("--") && db.get_phone_detail(&p.id).is_none())
                    .collect();
                if !variants.is_empty() {
                    handle.message(format!(
                        "{}: fetching {} variant phone details…",
                        brand.name,
                        variants.len()
                    ));
                    if fetch_phone_details(&db, &variants, &handle, pause_on_rl, proxy, delay_ms)
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }

        if handle.poll() {
            return;
        }

        let data = build_import_data(&db, brand, fetch_details, &smap, &project_path);
        let ev_count = data.events.len();
        import_queue
            .lock()
            .unwrap()
            .push(("gsmarena_api".into(), data));
        handle.message(format!(
            "{}: imported {} events to timeline",
            brand.name, ev_count
        ));
    }

    handle.done();
}

pub fn run_import_from_cache(
    brand_id: String,
    brand_name: String,
    project_path: PathBuf,
    import_queue: ImportQueue,
    handle: WorkerHandle,
) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d,
        Err(e) => {
            handle.error(format!("DB: {e}"));
            return;
        }
    };

    let count = db.phone_count_for_brand(&brand_id);
    if count == 0 {
        handle.error(format!(
            "{brand_name}: no phones in cache — run Download first"
        ));
        return;
    }

    let fetch_details = db.get_setting("fetch_details").as_deref() != Some("false");
    let smap =
        spec_map::SpecMap::load(&project_path, "gsmarena_api", include_str!("spec_map.toml"));
    let brand = Brand {
        id: brand_id.clone(),
        name: brand_name.clone(),
        slug: brand_id
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches("-phones-")
            .to_string(),
        fetched_at: Utc::now(),
        updated_at: Utc::now(),
    };
    // Register variant phones from stored detail JSON before building import data
    for phone in db.get_phones_for_brand(&brand_id).unwrap_or_default() {
        if let Some(ref row) = db.get_phone_detail(&phone.id) {
            register_stored_variants(&db, row, &phone.id, &brand_id);
        }
    }
    let data = build_import_data(&db, &brand, fetch_details, &smap, &project_path);
    let ev_count = data.events.len();
    import_queue
        .lock()
        .unwrap()
        .push(("gsmarena_api".into(), data));
    handle.message(format!(
        "{brand_name}: imported {ev_count} events from cache"
    ));
    handle.done();
}

pub fn run_download_brand(
    brand_id: String,
    brand_name: String,
    project_path: PathBuf,
    handle: WorkerHandle,
) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d,
        Err(e) => {
            handle.error(format!("DB: {e}"));
            return;
        }
    };

    let pause_on_rl = db.get_setting("pause_on_ratelimit").as_deref() != Some("false");
    let fetch_details = db.get_setting("fetch_details").as_deref() != Some("false");
    let delay_ms = download_delay_ms(&db);

    let mut guard = ProxyGuard(match acquire_proxy(&handle) {
        Ok(p) => p,
        Err(()) => return,
    });
    let proxy = &mut guard.0;

    let brand = Brand {
        id: brand_id.clone(),
        name: brand_name.clone(),
        slug: brand_id
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches("-phones-")
            .to_string(),
        fetched_at: Utc::now(),
        updated_at: Utc::now(),
    };

    match ensure_brand_phones(&db, &brand, &handle, proxy) {
        Ok(n) => handle.log(format!("{brand_name}: {n} phones")),
        Err(e) => {
            handle.error(format!("{brand_name}: {e}"));
            return;
        }
    }

    if fetch_details {
        let phones = db.get_phones_for_brand(&brand_id).unwrap_or_default();
        let total = phones.len();
        handle.message(format!("Fetching details for {total} {brand_name} phones…"));
        match fetch_phone_details(&db, &phones, &handle, pause_on_rl, proxy, delay_ms) {
            Ok(n) => handle.message(format!(
                "{brand_name}: {n} new details, {} from cache",
                total - n
            )),
            Err(_) => return,
        }
        // Second pass: pick up variant phones discovered via swiper during detail scraping
        let all_phones = db.get_phones_for_brand(&brand_id).unwrap_or_default();
        if all_phones.len() > total {
            let variants: Vec<_> = all_phones
                .into_iter()
                .filter(|p| db.get_phone_detail(&p.id).is_none())
                .collect();
            if !variants.is_empty() {
                handle.message(format!(
                    "{brand_name}: fetching {} variant phone details…",
                    variants.len()
                ));
                if fetch_phone_details(&db, &variants, &handle, pause_on_rl, proxy, delay_ms)
                    .is_err()
                {
                    return;
                }
            }
        }
    }

    handle.done();
}

pub fn run_download_all(project_path: PathBuf, handle: WorkerHandle) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d,
        Err(e) => {
            handle.error(format!("DB: {e}"));
            return;
        }
    };

    let pause_on_rl = db.get_setting("pause_on_ratelimit").as_deref() != Some("false");

    let mut guard = ProxyGuard(match acquire_proxy(&handle) {
        Ok(p) => p,
        Err(()) => return,
    });
    let proxy = &mut guard.0;

    let brands = match ensure_brands(&db, &handle, pause_on_rl, proxy) {
        Ok(b) => b,
        Err(e) => {
            handle.error(e);
            return;
        }
    };

    let total = brands.len();
    let delay_ms = download_delay_ms(&db);
    let mut done = 0;
    let mut errors = 0;

    for (i, brand) in brands.iter().enumerate() {
        if handle.poll() {
            return;
        }
        handle.message(format!("[{}/{total}] {}…", i + 1, brand.name));
        match ensure_brand_phones(&db, brand, &handle, proxy) {
            Ok(_) => done += 1,
            Err(e) => {
                errors += 1;
                handle.log(format!("Error for {}: {e}", brand.name));
            }
        }
        if polite_delay(&handle, delay_ms) {
            return;
        }
    }

    if errors == 0 {
        handle.message(format!("Done: {done} brands downloaded"));
        handle.done();
    } else {
        handle.error(format!("Done with {errors} error(s) ({done} ok)"));
    }
}

pub fn run_update_codenames(
    project_path: PathBuf,
    import_queue: ImportQueue,
    handle: WorkerHandle,
) {
    let csv_dir = project_path.join("plugins/gsmarena_api/mobile_models_csv");
    if csv_dir.join(".git").exists() {
        handle.message("Updating MobileModels-csv…".to_string());
        let out = std::process::Command::new("git")
            .args(["-C", csv_dir.to_str().unwrap_or(""), "pull", "--ff-only"])
            .output();
        match out {
            Err(e) => {
                handle.error(format!("git pull: {e}"));
                return;
            }
            Ok(o) if !o.status.success() => {
                handle.error(String::from_utf8_lossy(&o.stderr).trim().to_string());
                return;
            }
            Ok(o) => {
                let msg = String::from_utf8_lossy(&o.stdout);
                handle.log(msg.trim().to_string());
            }
        }
    } else {
        handle.message("Cloning MobileModels-csv into project…".to_string());
        let out = std::process::Command::new("git")
            .args([
                "clone",
                "--depth=1",
                "https://github.com/KHwang9883/MobileModels-csv",
                csv_dir.to_str().unwrap_or(""),
            ])
            .output();
        match out {
            Err(e) => {
                handle.error(format!("git clone: {e}"));
                return;
            }
            Ok(o) if !o.status.success() => {
                handle.error(String::from_utf8_lossy(&o.stderr).trim().to_string());
                return;
            }
            Ok(_) => {}
        }
    }
    super::codename_map::invalidate();

    // Re-import all cached brands so existing timeline events get updated codename tags
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d,
        Err(e) => {
            handle.error(format!("DB: {e}"));
            return;
        }
    };
    let brands = db.get_brands().unwrap_or_default();
    if brands.is_empty() {
        handle.message("Codename list updated (no cached brands to re-import).".to_string());
        handle.done();
        return;
    }
    let fetch_details = db.get_setting("fetch_details").as_deref() != Some("false");
    let smap =
        spec_map::SpecMap::load(&project_path, "gsmarena_api", include_str!("spec_map.toml"));
    handle.message(format!(
        "Re-importing {} brand(s) from cache…",
        brands.len()
    ));
    for brand in &brands {
        if handle.poll() {
            return;
        }
        if db.phone_count_for_brand(&brand.id) == 0 {
            continue;
        }
        for phone in db.get_phones_for_brand(&brand.id).unwrap_or_default() {
            if let Some(ref row) = db.get_phone_detail(&phone.id) {
                register_stored_variants(&db, row, &phone.id, &brand.id);
            }
        }
        let data = build_import_data(&db, brand, fetch_details, &smap, &project_path);
        import_queue
            .lock()
            .unwrap()
            .push(("gsmarena_api".into(), data));
    }
    handle.message(format!(
        "Done — re-imported {} brand(s) with updated codenames.",
        brands.len()
    ));
    handle.done();
}

fn extract_model_numbers(specs: &HashMap<String, HashMap<String, String>>) -> Vec<String> {
    let text = specs
        .get("Misc")
        .and_then(|m| m.get("Models"))
        .or_else(|| specs.get("Launch").and_then(|m| m.get("Models")))
        .map(|s| s.as_str())
        .unwrap_or("");
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\b[A-Z]{1,4}[-_]?[A-Z0-9]{3,10}\b").unwrap());
    re.find_iter(text).map(|m| m.as_str().to_string()).collect()
}
