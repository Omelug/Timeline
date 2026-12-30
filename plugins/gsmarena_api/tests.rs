use super::db::PluginDb;
use super::scraper::{
    parse_announced_date, parse_brands, parse_phone_detail, parse_phones_page, test_html,
};
use super::spec_map::{SpecMap, apply_rules};
use std::collections::HashMap;

fn specs_to_tags(specs: &HashMap<String, HashMap<String, String>>) -> Vec<String> {
    let smap: SpecMap = toml::from_str(include_str!("spec_map.toml")).unwrap();
    apply_rules(&smap.rules, specs)
}

// ── Scraper unit tests ────────────────────────────────────────────────────────

#[test]
fn test_parse_brands() {
    let brands = parse_brands(test_html::MAKERS_HTML).unwrap();
    assert_eq!(brands.len(), 3);
    let samsung = brands.iter().find(|b| b.name == "Samsung").unwrap();
    assert_eq!(samsung.id, "samsung-phones-9");
    assert_eq!(samsung.slug, "samsung");
    let apple = brands.iter().find(|b| b.name == "Apple").unwrap();
    assert_eq!(apple.id, "apple-phones-48");
}

#[test]
fn test_parse_phones_page() {
    let (phones, next) = parse_phones_page(test_html::BRAND_HTML).unwrap();
    assert_eq!(phones.len(), 3);
    assert!(next.is_none());
    let s24 = phones.iter().find(|p| p.name.contains("S24")).unwrap();
    assert_eq!(s24.announced_year, Some(2024));
    assert_eq!(s24.announced_month, Some(1));
    let s23 = phones.iter().find(|p| p.name.contains("S23")).unwrap();
    assert_eq!(s23.announced_year, Some(2023));
    assert_eq!(s23.announced_month, Some(2));
    let a35 = phones.iter().find(|p| p.name.contains("A35")).unwrap();
    assert_eq!(a35.announced_year, Some(2024));
    assert_eq!(a35.announced_month, None);
}

#[test]
fn test_parse_announced_date() {
    assert_eq!(parse_announced_date("Jan 2024"), (Some(2024), Some(1)));
    assert_eq!(
        parse_announced_date("Released December 2019"),
        (Some(2019), Some(12))
    );
    assert_eq!(parse_announced_date("2022"), (Some(2022), None));
    assert_eq!(parse_announced_date("N/A"), (None, None));
}

#[test]
fn test_parse_phone_detail_variants() {
    let detail = parse_phone_detail(test_html::DETAIL_VARIANTS_HTML);
    assert_eq!(detail.variants.len(), 3);
    let wifi = detail
        .variants
        .iter()
        .find(|(id, _, _)| id == "t580")
        .unwrap();
    assert_eq!(wifi.0, "t580");
    assert_eq!(wifi.1, "Samsung Galaxy Tab A 10.1 Wi-Fi");
    assert_eq!(wifi.2, "");
    let lte = detail
        .variants
        .iter()
        .find(|(id, _, _)| id == "t585")
        .unwrap();
    assert_eq!(lte.1, "Samsung Galaxy Tab A 10.1 LTE");
    // No SPEC_VERSIONS on DETAIL_HTML → variants empty
    let no_variants = parse_phone_detail(test_html::DETAIL_HTML);
    assert!(no_variants.variants.is_empty());
}

#[test]
fn test_parse_phone_detail() {
    let detail = parse_phone_detail(test_html::DETAIL_HTML);

    let net = detail.specs.get("Network").expect("Network section");
    assert_eq!(
        net.get("Technology").map(String::as_str),
        Some("GSM / HSPA / LTE / 5G")
    );

    let battery = detail.specs.get("Battery").expect("Battery section");
    assert!(battery.get("Type").unwrap().contains("4000 mAh"));

    let platform = detail.specs.get("Platform").expect("Platform section");
    assert!(platform.get("OS").unwrap().contains("Android 14"));
    assert!(platform.get("Chipset").unwrap().contains("Snapdragon"));
}

#[test]
fn test_specs_to_tags() {
    let detail = parse_phone_detail(test_html::DETAIL_HTML);
    let tags = specs_to_tags(&detail.specs);

    assert!(
        tags.iter().any(|t| t == "gsmarena::network::5G"),
        "missing 5G tag; tags: {tags:?}"
    );
    assert!(
        tags.iter().any(|t| t == "gsmarena::network::LTE"),
        "missing LTE tag; tags: {tags:?}"
    );
    assert!(
        tags.iter().any(|t| t.contains("battery::4000mAh")),
        "missing battery tag; tags: {tags:?}"
    );
    assert!(
        tags.iter().any(|t| t.starts_with("gsmarena::os::Android")),
        "missing OS tag; tags: {tags:?}"
    );
    assert!(
        tags.iter().any(|t| t.contains("Snapdragon")),
        "missing chipset tag; tags: {tags:?}"
    );
    assert!(
        tags.iter().any(|t| t.contains("gsmarena::nfc::yes")),
        "missing NFC tag; tags: {tags:?}"
    );
    assert!(
        tags.iter().any(|t| t.contains("gsmarena::display::6.2")),
        "missing display tag; tags: {tags:?}"
    );
    assert!(
        tags.iter().any(|t| t.contains("gsmarena::camera::50MP")),
        "missing camera tag; tags: {tags:?}"
    );
}

// ── DB unit tests ─────────────────────────────────────────────────────────────

#[test]
fn test_db_brands() {
    let db = PluginDb::open_in_memory().unwrap();
    assert_eq!(db.brand_count(), 0);

    let brand = make_brand("samsung-phones-9", "Samsung", "samsung");
    db.upsert_brand(&brand).unwrap();
    assert_eq!(db.brand_count(), 1);
    db.upsert_brand(&brand).unwrap(); // idempotent
    assert_eq!(db.brand_count(), 1);

    let brands = db.get_brands().unwrap();
    assert_eq!(brands[0].name, "Samsung");
}

#[test]
fn test_db_phones() {
    let db = PluginDb::open_in_memory().unwrap();
    assert_eq!(db.phone_count_for_brand("samsung-phones-9"), 0);

    let phone = make_phone(
        "samsung_galaxy_s24-12345",
        "samsung-phones-9",
        "Samsung Galaxy S24",
    );
    db.upsert_phone(&phone).unwrap();
    assert_eq!(db.phone_count_for_brand("samsung-phones-9"), 1);
    db.upsert_phone(&phone).unwrap(); // idempotent
    assert_eq!(db.phone_count_for_brand("samsung-phones-9"), 1);

    let phones = db.get_phones_for_brand("samsung-phones-9").unwrap();
    assert_eq!(phones[0].name, "Samsung Galaxy S24");
}

#[test]
fn test_db_phone_details() {
    let db = PluginDb::open_in_memory().unwrap();
    assert!(db.get_phone_detail("samsung_galaxy_s24-12345").is_none());

    let mut specs: HashMap<String, HashMap<String, String>> = HashMap::new();
    specs
        .entry("Battery".into())
        .or_default()
        .insert("Type".into(), "Li-Ion 4000 mAh".into());
    db.upsert_phone_detail("samsung_galaxy_s24-12345", &specs, &[])
        .unwrap();

    let detail = db.get_phone_detail("samsung_galaxy_s24-12345").unwrap();
    assert!(detail.specs_json.contains("4000 mAh"));

    // Idempotent
    db.upsert_phone_detail("samsung_galaxy_s24-12345", &specs, &[])
        .unwrap();
    assert!(db.get_phone_detail("samsung_galaxy_s24-12345").is_some());
}

#[test]
fn test_db_settings() {
    let db = PluginDb::open_in_memory().unwrap();
    assert_eq!(db.get_setting("brands_ttl_days"), None);
    db.set_setting("brands_ttl_days", "7").unwrap();
    assert_eq!(db.get_setting("brands_ttl_days").as_deref(), Some("7"));
}

#[test]
fn test_staleness() {
    assert!(!is_stale(Some(Utc::now() - chrono::Duration::days(365)), 0)); // 0 = never
    assert!(is_stale(None, 7)); // no fetch = stale
    assert!(!is_stale(Some(Utc::now() - chrono::Duration::days(3)), 7)); // fresh
    assert!(is_stale(Some(Utc::now() - chrono::Duration::days(10)), 7)); // expired
}

// ── Helpers ───────────────────────────────────────────────────────────────────

use chrono::Utc;

fn is_stale(fetched_at: Option<chrono::DateTime<Utc>>, ttl_days: i64) -> bool {
    if ttl_days == 0 {
        return false;
    }
    match fetched_at {
        None => true,
        Some(t) => (Utc::now() - t).num_days() >= ttl_days,
    }
}

fn make_brand(id: &str, name: &str, slug: &str) -> super::db::Brand {
    super::db::Brand {
        id: id.into(),
        name: name.into(),
        slug: slug.into(),
        fetched_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

fn make_phone(id: &str, brand_id: &str, name: &str) -> super::db::Phone {
    super::db::Phone {
        id: id.into(),
        brand_id: brand_id.into(),
        name: name.into(),
        url: Some(format!("https://www.gsmarena.com/{id}.php")),
        announced_year: Some(2024),
        announced_month: Some(1),
        fetched_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

// ── Network tests (run with: cargo test -- --ignored) ─────────────────────────

#[test]
#[ignore]
fn test_fetch_real_brands() {
    let html =
        super::scraper::get_raw(&format!("{}/makers.php3", super::scraper::BASE), None).unwrap();
    let brands = parse_brands(&html).unwrap();
    assert!(!brands.is_empty());
    assert!(
        brands
            .iter()
            .any(|b| b.name.to_lowercase().contains("samsung"))
    );
    println!(
        "Fetched {} brands. First 5: {:?}",
        brands.len(),
        brands.iter().take(5).map(|b| &b.name).collect::<Vec<_>>()
    );
}

#[test]
#[ignore]
fn test_pagination_debug() {
    std::thread::sleep(std::time::Duration::from_secs(30));
    let html = match super::scraper::get_raw("https://www.gsmarena.com/samsung-phones-9.php", None)
    {
        Ok(h) => h,
        Err(e) => {
            println!("Fetch failed: {e}");
            return;
        }
    };
    let (phones, next) = parse_phones_page(&html).unwrap_or_default();
    println!("Phones on page 1: {}", phones.len());
    println!("Next URL: {:?}", next);
    // Print all <a> tags that look like pagination
    for needle in &[
        "pages-next",
        "pages-prev",
        "pages",
        "pagination",
        "page-next",
        "nav-pages",
        "nextpg",
    ] {
        if let Some(pos) = html.find(needle) {
            println!(
                "Found '{}': {}",
                needle,
                &html[pos.saturating_sub(30)..html.len().min(pos + 200)]
            );
        }
    }
}

#[test]
#[ignore]
fn test_fetch_real_phone_detail() {
    let html = match super::scraper::get_raw("https://www.gsmarena.com/oneplus_12-12195.php", None)
    {
        Ok(h) => h,
        Err(e) if e == "RATELIMIT" => {
            println!("Rate limited — skip");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let detail = parse_phone_detail(&html);
    println!("Categories: {:?}", detail.specs.keys().collect::<Vec<_>>());
    let tags = specs_to_tags(&detail.specs);
    println!("Tags: {tags:?}");
    assert!(!tags.is_empty());
}
