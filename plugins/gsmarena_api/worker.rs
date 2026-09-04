use std::path::PathBuf;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use chrono::Utc;
use crate::workers::WorkerHandle;
use crate::plugin::{ImportData, EventImport};
use super::db::{PluginDb, Brand, Phone};
use super::scraper::{self, fetch_brand_phones};
use super::spec_map;

pub type ImportQueue = Arc<Mutex<Vec<(String, ImportData)>>>;

// ── Staleness helpers ─────────────────────────────────────────────────────────

fn phones_ttl(db: &PluginDb) -> i64 {
    db.get_setting("phones_ttl_days").and_then(|s| s.parse().ok()).unwrap_or(0)
}
fn brands_ttl(db: &PluginDb) -> i64 {
    db.get_setting("brands_ttl_days").and_then(|s| s.parse().ok()).unwrap_or(7)
}
fn details_ttl(db: &PluginDb) -> i64 {
    db.get_setting("details_ttl_days").and_then(|s| s.parse().ok()).unwrap_or(0)
}
fn download_delay_ms(db: &PluginDb) -> u64 {
    db.get_setting("download_delay_secs").and_then(|s| s.parse::<u64>().ok()).unwrap_or(3) * 1000
}
fn is_stale(fetched_at: Option<chrono::DateTime<Utc>>, ttl_days: i64) -> bool {
    if ttl_days == 0 { return false; }
    match fetched_at {
        None => true,
        Some(t) => (Utc::now() - t).num_days() >= ttl_days,
    }
}

// ── HTTP fetch with rate-limit retry ─────────────────────────────────────────

/// Fetch URL with rate-limit handling. If pause_on_rl=true, self-pauses and retries on resume;
/// otherwise falls back to exponential backoff (max 4 attempts).
pub(crate) fn fetch_with_retry(url: &str, handle: &WorkerHandle, pause_on_rl: bool) -> Result<String, String> {
    let mut delay_ms = 2_000u64;
    let mut attempt = 0u32;
    loop {
        match scraper::get_raw(url) {
            Ok(html) => return Ok(html),
            Err(e) if e == "RATELIMIT" => {
                if pause_on_rl {
                    if handle.self_pause("⚠ Rate limited — paused. Resume when ready.") {
                        return Err("cancelled".into());
                    }
                    delay_ms = 2_000; // reset after user-triggered resume
                    attempt = 0;
                } else {
                    attempt += 1;
                    if attempt >= 4 {
                        return Err("Rate limited — giving up after 4 attempts".into());
                    }
                    handle.message(format!("⚠ Rate limited — waiting {}s ({attempt}/3)…", delay_ms / 1000));
                    if sleep_interruptible(handle, delay_ms) { return Err("cancelled".into()); }
                    delay_ms = (delay_ms * 2).min(60_000);
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Sleep for `ms` milliseconds in 100ms chunks, checking for cancel/pause each chunk.
/// Returns true if the worker was cancelled.
fn sleep_interruptible(handle: &WorkerHandle, ms: u64) -> bool {
    let steps = (ms / 100).max(1);
    for _ in 0..steps {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if handle.poll() { return true; }
    }
    false
}

fn polite_delay(handle: &WorkerHandle, delay_ms: u64) -> bool {
    sleep_interruptible(handle, delay_ms)
}

// ── Brand list ────────────────────────────────────────────────────────────────

fn ensure_brands(db: &PluginDb, handle: &WorkerHandle, pause_on_rl: bool) -> Result<Vec<Brand>, String> {
    let ttl = brands_ttl(db);
    if !is_stale(db.brands_fetched_at(), ttl) && db.brand_count() > 0 {
        handle.log("Using cached brand list");
        return db.get_brands().map_err(|e| format!("DB: {e}"));
    }
    handle.message("Fetching brand list from GSMArena…");
    let html = fetch_with_retry(&format!("{}/makers.php3", scraper::BASE), handle, pause_on_rl)?;
    let brands = scraper::parse_brands(&html)?;
    for b in &brands {
        db.upsert_brand(b).map_err(|e| format!("DB: {e}"))?;
    }
    handle.message(format!("Saved {} brands", brands.len()));
    Ok(brands)
}

// ── Phone listing for a brand ─────────────────────────────────────────────────

fn ensure_brand_phones(db: &PluginDb, brand: &Brand, handle: &WorkerHandle) -> Result<usize, String> {
    let ttl = phones_ttl(db);
    if !is_stale(db.brand_phones_fetched_at(&brand.id), ttl) && db.phone_count_for_brand(&brand.id) > 0 {
        handle.log(format!("{}: using cached phone list ({} phones)", brand.name, db.phone_count_for_brand(&brand.id)));
        return Ok(db.phone_count_for_brand(&brand.id) as usize);
    }

    handle.message(format!("Fetching phone list for {}…", brand.name));
    let phones = fetch_brand_phones(&brand.id)?;
    let now = Utc::now();
    for p in &phones {
        db.upsert_phone(&Phone {
            id: p.id.clone(), brand_id: brand.id.clone(), name: p.name.clone(),
            url: Some(p.url.clone()), announced_year: p.announced_year,
            announced_month: p.announced_month, fetched_at: now, updated_at: now,
        }).map_err(|e| format!("DB: {e}"))?;
    }
    handle.log(format!("{}: cached {} phones", brand.name, phones.len()));
    Ok(phones.len())
}

// ── Phone detail fetching ─────────────────────────────────────────────────────

fn ensure_phone_detail(
    db: &PluginDb,
    phone_id: &str,
    phone_name: &str,
    url: &str,
    handle: &WorkerHandle,
    pause_on_rl: bool,
) -> Result<bool, String> { // returns true if newly fetched (false = from cache)
    let ttl = details_ttl(db);
    if !is_stale(db.detail_fetched_at(phone_id), ttl) && db.get_phone_detail(phone_id).is_some() {
        return Ok(false);
    }

    let html = fetch_with_retry(url, handle, pause_on_rl)?;
    let detail = scraper::parse_phone_detail(&html);
    db.upsert_phone_detail(phone_id, &detail.specs)
        .map_err(|e| format!("DB: {e}"))?;
    handle.log(format!("  detail: {phone_name} — {} spec categories", detail.specs.len()));
    Ok(true)
}

// ── Build ImportData from plugin DB ──────────────────────────────────────────

fn build_import_data(db: &PluginDb, brand: &Brand, fetch_details: bool, smap: &spec_map::SpecMap) -> ImportData {
    let phones = db.get_phones_for_brand(&brand.id).unwrap_or_default();
    let events: Vec<EventImport> = phones.iter().map(|p| {
        let time = p.announced_year.and_then(|y| {
            let m = p.announced_month.unwrap_or(1);
            chrono::NaiveDate::from_ymd_opt(y, m, 1)
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map(|dt| dt.and_utc())
        });

        let mut tags = vec![format!("gsmarena::{}", brand.slug)];
        let mut description = String::new();

        if fetch_details {
            if let Some(detail) = db.get_phone_detail(&p.id) {
                let specs: HashMap<String, HashMap<String, String>> =
                    serde_json::from_str(&detail.specs_json).unwrap_or_default();
                tags.extend(spec_map::apply_rules(&smap.rules, &specs));
                description = spec_map::specs_to_description(&specs, p.url.as_deref().unwrap_or(""));
            }
        }

        EventImport { name: p.name.clone(), time, tags, description }
    }).collect();

    ImportData {
        source_name: brand.name.clone(),
        source_id: format!("gsmarena::{}", brand.id),
        events,
        connections: vec![],
    }
}

// ── Workers ───────────────────────────────────────────────────────────────────

/// Import worker: find brands matching `query`, download phones + details, push to import queue.
pub fn run_brand_import(
    query: String,
    project_path: PathBuf,
    import_queue: ImportQueue,
    handle: WorkerHandle,
) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d, Err(e) => { handle.error(format!("DB: {e}")); return; }
    };

    let pause_on_rl = db.get_setting("pause_on_ratelimit").as_deref() != Some("false");
    let brands = match ensure_brands(&db, &handle, pause_on_rl) {
        Ok(b) => b, Err(e) => { handle.error(e); return; }
    };
    if handle.poll() { return; }

    let matches: Vec<_> = brands.iter()
        .filter(|b| b.name.to_lowercase().contains(&query.to_lowercase())
               || b.slug.to_lowercase().contains(&query.to_lowercase()))
        .collect();

    if matches.is_empty() {
        handle.error(format!("No brands matched \"{query}\""));
        return;
    }
    handle.message(format!("Found {} brand(s) matching \"{}\"", matches.len(), query));

    let fetch_details = db.get_setting("fetch_details").as_deref() != Some("false");
    let delay_ms = download_delay_ms(&db);
    let smap = spec_map::SpecMap::load(&project_path);

    for brand in &matches {
        if handle.poll() { return; }

        // Ensure phone list
        match ensure_brand_phones(&db, brand, &handle) {
            Ok(_) => {}
            Err(e) => { handle.error(format!("{}: {e}", brand.name)); return; }
        }

        // Fetch per-phone details if enabled
        if fetch_details {
            let phones = db.get_phones_for_brand(&brand.id).unwrap_or_default();
            let total = phones.len();
            handle.message(format!("Fetching details for {} {} phones…", total, brand.name));
            let mut detail_fetched = 0;
            for (i, phone) in phones.iter().enumerate() {
                if handle.poll() { return; }
                let url = phone.url.as_deref().unwrap_or("");
                if url.is_empty() { continue; }
                match ensure_phone_detail(&db, &phone.id, &phone.name, url, &handle, pause_on_rl) {
                    Ok(true) => {
                        detail_fetched += 1;
                        if polite_delay(&handle, delay_ms) { return; }
                    }
                    Ok(false) => {} // from cache, no delay needed
                    Err(e) => handle.log(format!("  [{}/{}] detail error for {}: {e}", i+1, total, phone.name)),
                }
            }
            handle.message(format!("{}: {detail_fetched} details fetched ({} from cache)", brand.name, total - detail_fetched));
        }

        if handle.poll() { return; }

        // Push ImportData to main DB via queue
        let data = build_import_data(&db, brand, fetch_details, &smap);
        let ev_count = data.events.len();
        import_queue.lock().unwrap().push(("gsmarena_api".into(), data));
        handle.message(format!("{}: imported {} events to timeline", brand.name, ev_count));
    }

    handle.done();
}

/// Import from cache: use already-downloaded data without re-fetching.
pub fn run_import_from_cache(
    brand_id: String,
    brand_name: String,
    project_path: PathBuf,
    import_queue: ImportQueue,
    handle: WorkerHandle,
) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d, Err(e) => { handle.error(format!("DB: {e}")); return; }
    };

    let count = db.phone_count_for_brand(&brand_id);
    if count == 0 {
        handle.error(format!("{brand_name}: no phones in cache — run Download first"));
        return;
    }

    let fetch_details = db.get_setting("fetch_details").as_deref() != Some("false");
    let smap = spec_map::SpecMap::load(&project_path);
    let brand = Brand {
        id: brand_id.clone(),
        name: brand_name.clone(),
        slug: brand_id.trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches("-phones-").to_string(),
        fetched_at: Utc::now(), updated_at: Utc::now(),
    };
    let data = build_import_data(&db, &brand, fetch_details, &smap);
    let ev_count = data.events.len();
    import_queue.lock().unwrap().push(("gsmarena_api".into(), data));
    handle.message(format!("{brand_name}: imported {ev_count} events from cache"));
    handle.done();
}

/// Download-all worker: fills plugin DB for all brands, no timeline import.
pub fn run_download_all(project_path: PathBuf, handle: WorkerHandle) {
    let db = match PluginDb::open(&project_path) {
        Ok(d) => d, Err(e) => { handle.error(format!("DB: {e}")); return; }
    };

    let pause_on_rl = db.get_setting("pause_on_ratelimit").as_deref() != Some("false");
    let brands = match ensure_brands(&db, &handle, pause_on_rl) {
        Ok(b) => b, Err(e) => { handle.error(e); return; }
    };

    let total = brands.len();
    let delay_ms = download_delay_ms(&db);
    let mut done = 0;
    let mut errors = 0;

    for (i, brand) in brands.iter().enumerate() {
        if handle.poll() { return; }
        handle.message(format!("[{}/{total}] {}…", i+1, brand.name));
        match ensure_brand_phones(&db, brand, &handle) {
            Ok(_) => done += 1,
            Err(e) => { errors += 1; handle.log(format!("Error for {}: {e}", brand.name)); }
        }
        if polite_delay(&handle, delay_ms) { return; }
    }

    if errors == 0 {
        handle.message(format!("Done: {done} brands downloaded"));
        handle.done();
    } else {
        handle.error(format!("Done with {errors} error(s) ({done} ok)"));
    }
}
