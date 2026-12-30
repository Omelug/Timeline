use super::client;
use super::db::{Listing, ListingDb};
use crate::plugin::{EventImport, ImportData};
use crate::workers::WorkerHandle;
use chrono::{Duration, Utc};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub type ImportQueue = Arc<Mutex<Vec<(String, ImportData)>>>;

const PLUGIN_ID: &str = "aukro_phones";
const SOURCE_ID: &str = "aukro_phones::phones";
const SOURCE_NAME: &str = "Aukro – Mobilní telefony";
// 1 req/s max per Aukro guidelines
const REQUEST_DELAY_MS: u64 = 1_100;

// ── Hourly incremental scan ───────────────────────────────────────────────────

pub fn run_hourly_scan(
    path: PathBuf,
    queue: ImportQueue,
    category_url: String,
    handle: WorkerHandle,
) {
    loop {
        handle.message("Aukro: starting hourly scan…");
        match run_scan_once(&path, &queue, &category_url, &handle, false) {
            Ok(n) => handle.log(format!("Hourly scan done: {n} new listings")),
            Err(e) => {
                handle.log(format!("Hourly scan error: {e}"));
                handle.message(format!("⚠ {e}"));
            }
        }
        // Sleep until next hour, wake-able by cancel
        let wake_at = Utc::now() + Duration::hours(1);
        handle.log("Sleeping until next hourly scan…");
        if handle.self_pause_with_wakeup("Waiting for next hourly scan…", move || {
            Utc::now() >= wake_at
        }) {
            return; // cancelled
        }
    }
}

// ── Daily full rescan ─────────────────────────────────────────────────────────

pub fn run_full_rescan(
    path: PathBuf,
    queue: ImportQueue,
    category_url: String,
    handle: WorkerHandle,
) {
    handle.message("Aukro: starting full rescan of active listings…");
    match run_full_rescan_impl(&path, &queue, &category_url, &handle) {
        Ok(n) => {
            handle.log(format!("Full rescan done: {n} listings updated"));
            handle.done();
        }
        Err(e) => handle.error(e),
    }
}

// ── Manual one-shot scan (from UI "Scan now") ─────────────────────────────────

pub fn run_scan_now(path: PathBuf, queue: ImportQueue, category_url: String, handle: WorkerHandle) {
    handle.message("Aukro: scanning for new listings…");
    match run_scan_once(&path, &queue, &category_url, &handle, false) {
        Ok(n) => {
            handle.log(format!("Scan done: {n} new listings"));
            handle.done();
        }
        Err(e) => handle.error(e),
    }
}

// ── Core scan logic ───────────────────────────────────────────────────────────

pub fn run_scan_once(
    path: &PathBuf,
    queue: &ImportQueue,
    category_url: &str,
    handle: &WorkerHandle,
    _full: bool,
) -> Result<usize, String> {
    let db = ListingDb::open(path).map_err(|e| format!("DB open: {e}"))?;

    let last_seen_id = db.get_setting("last_seen_id");
    let mut new_listings: Vec<Listing> = Vec::new();
    let mut newest_id: Option<String> = None;
    let mut page = 0u32;

    'pages: loop {
        if handle.poll() {
            return Err("cancelled".into());
        }
        handle.message(format!("Fetching page {page}…"));

        let result = client::search_phones(page, category_url)
            .map_err(|e| format!("search page {page}: {e}"))?;

        if result.items.is_empty() {
            break;
        }

        for item in &result.items {
            if newest_id.is_none() && page == 0 {
                newest_id = Some(item.id.clone());
            }
            if let Some(ref lid) = last_seen_id {
                if &item.id == lid {
                    break 'pages;
                }
            }
            let listing = listing_from_offer(item, false);
            db.upsert_listing(&listing)
                .map_err(|e| format!("DB upsert: {e}"))?;
            new_listings.push(listing);
        }

        if !result.has_more {
            break;
        }
        page += 1;

        // Rate limit
        sleep_interruptible(handle, REQUEST_DELAY_MS);
    }

    if let Some(ref id) = newest_id {
        db.set_setting("last_seen_id", id).ok();
    }

    let count = new_listings.len();
    if !new_listings.is_empty() {
        let data = build_import_data(new_listings);
        queue.lock().unwrap().push((PLUGIN_ID.into(), data));
    }
    Ok(count)
}

fn run_full_rescan_impl(
    path: &PathBuf,
    queue: &ImportQueue,
    category_url: &str,
    handle: &WorkerHandle,
) -> Result<usize, String> {
    // Scan all pages until has_more == false — Aukro listing pages show only active auctions,
    // so exhausting all pages = all currently active listings.
    // Items in DB that don't appear get marked finished.
    let db = ListingDb::open(path).map_err(|e| format!("DB open: {e}"))?;
    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut updated: Vec<crate::plugins::aukro_phones::db::Listing> = Vec::new();

    let mut page = 0u32;
    loop {
        if handle.poll() {
            return Err("cancelled".into());
        }
        handle.message(format!("Full rescan page {}…", page + 1));

        let result =
            client::search_phones(page, category_url).map_err(|e| format!("page {page}: {e}"))?;
        for item in &result.items {
            seen_ids.insert(item.id.clone());
            let listing = listing_from_offer(item, false);
            db.upsert_listing(&listing)
                .map_err(|e| format!("DB upsert: {e}"))?;
            updated.push(listing);
        }
        if !result.has_more {
            break;
        }
        page += 1;
        sleep_interruptible(handle, REQUEST_DELAY_MS);
    }

    // Mark active DB listings not seen in this scan as finished
    let active = db
        .get_active_listings()
        .map_err(|e| format!("DB list: {e}"))?;
    let mut newly_finished: Vec<Listing> = Vec::new();
    for l in &active {
        if !seen_ids.contains(&l.id) {
            db.update_price_and_status(&l.id, l.price_czk, true).ok();
            let mut finished = l.clone();
            finished.finished = true;
            newly_finished.push(finished);
        }
    }
    // Re-import finished listings so they get the aukro::finished tag
    if !newly_finished.is_empty() {
        let data = build_import_data(newly_finished);
        queue.lock().unwrap().push((PLUGIN_ID.into(), data));
    }

    db.set_setting("last_full_scan_ts", &Utc::now().timestamp().to_string())
        .ok();

    let count = updated.len();
    if !updated.is_empty() {
        let data = build_import_data(updated);
        queue.lock().unwrap().push((PLUGIN_ID.into(), data));
    }
    Ok(count)
}

// ── Import data construction ──────────────────────────────────────────────────

pub fn build_import_data(listings: Vec<Listing>) -> ImportData {
    let now = Utc::now();
    let events = listings
        .into_iter()
        .map(|l| EventImport {
            name: l.title.clone(),
            time: l.end_time,
            tags: listing_tags(&l, now),
            description: listing_description(&l),
        })
        .collect();

    ImportData {
        source_name: SOURCE_NAME.into(),
        source_id: SOURCE_ID.into(),
        events,
        connections: vec![],
    }
}

fn listing_tags(l: &Listing, now: chrono::DateTime<Utc>) -> Vec<String> {
    let mut tags = vec!["aukro::auction".into(), "category::phones".into()];
    if let Some(ref brand) = l.brand {
        tags.push(format!("brand::{brand}"));
    }
    if let Some(ref cond) = l.condition {
        tags.push(format!("condition::{cond}"));
    }
    if let Some(w) = l.watchers {
        tags.push(format!("aukro::watchers::{w}"));
    }
    if let Some(b) = l.bidders {
        tags.push(format!("aukro::bids::{b}"));
    }
    if l.finished {
        tags.push("aukro::finished".into());
    } else if let Some(end) = l.end_time {
        let hours_left = (end - now).num_hours();
        if hours_left < 24 {
            tags.push("auction::ending_today".into());
        } else if hours_left < 168 {
            tags.push("auction::ending_this_week".into());
        }
    }
    tags
}

fn listing_description(l: &Listing) -> String {
    let mut md = String::new();
    if let Some(price) = l.price_czk {
        md.push_str(&format!("**Aktuální cena:** {} Kč\n\n", price));
    }
    if let Some(ref seller) = l.seller {
        md.push_str(&format!("**Prodejce:** {seller}\n\n"));
    }
    if let Some(ref end) = l.end_time {
        md.push_str(&format!(
            "**Konec aukce:** {}\n\n",
            end.format("%d. %m. %Y %H:%M UTC")
        ));
    }
    if !l.shipping.is_empty() {
        md.push_str("**Doprava** (od nejlevnější):\n");
        for (name, price) in &l.shipping {
            md.push_str(&format!("- {name}: {price} Kč\n"));
        }
        md.push('\n');
    }
    if let Some(w) = l.watchers {
        md.push_str(&format!("**Sledující:** {w}\n\n"));
    }
    if let Some(b) = l.bidders {
        md.push_str(&format!("**Příhozy:** {b}\n\n"));
    }
    if let Some(hb) = l.highest_bid {
        md.push_str(&format!("**Nejvyšší nabídka:** {} Kč\n\n", hb));
    }
    if let Some(ref url) = l.url {
        md.push_str(&format!("[Přejít na aukci]({url})\n\n"));
    }
    md.push_str(&format!(
        "*Aktualizováno: {}*",
        Utc::now().format("%d. %m. %Y %H:%M UTC")
    ));
    md
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn listing_from_offer(item: &client::OfferSummary, finished: bool) -> Listing {
    Listing {
        id: item.id.clone(),
        title: item.title.clone(),
        end_time: item.end_time,
        price_czk: item.price_czk,
        seller: item.seller.clone(),
        url: item.url.clone(),
        brand: item.brand.clone(),
        condition: item.condition.clone(),
        fetched_at: Utc::now(),
        finished,
        shipping: item.shipping.clone(),
        watchers: item.watchers,
        bidders: item.bidders,
        highest_bid: item.highest_bid,
    }
}

// ── Utilities ─────────────────────────────────────────────────────────────────

pub fn sleep_interruptible(handle: &WorkerHandle, ms: u64) -> bool {
    let steps = (ms / 100).max(1);
    for _ in 0..steps {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if handle.poll() {
            return true;
        }
    }
    false
}
