use super::client;
use super::db::*;
use chrono::Utc;

// ── DB tests ──────────────────────────────────────────────────────────────────

#[test]
fn db_upsert_and_query() {
    let db = ListingDb::open_in_memory().unwrap();
    let listing = Listing {
        id: "123".into(),
        title: "iPhone 15 Pro 256GB".into(),
        end_time: Some(Utc::now()),
        price_czk: Some(15000),
        seller: Some("seller1".into()),
        url: Some("https://aukro.cz/item/123".into()),
        brand: Some("Apple".into()),
        condition: Some("used".into()),
        fetched_at: Utc::now(),
        finished: false,
        shipping: vec![],
        watchers: None,
        bidders: None,
        highest_bid: None,
    };
    db.upsert_listing(&listing).unwrap();
    assert_eq!(db.listing_count(), 1);
    assert_eq!(db.active_listing_count(), 1);

    db.update_price_and_status("123", Some(14000), true)
        .unwrap();
    assert_eq!(db.active_listing_count(), 0);

    let active = db.get_active_listings().unwrap();
    assert!(active.is_empty());
}

#[test]
fn db_upsert_updates_price() {
    let db = ListingDb::open_in_memory().unwrap();
    let listing = Listing {
        id: "456".into(),
        title: "Samsung Galaxy S24".into(),
        end_time: None,
        price_czk: Some(10000),
        seller: None,
        url: None,
        brand: Some("Samsung".into()),
        condition: None,
        fetched_at: Utc::now(),
        finished: false,
        shipping: vec![],
        watchers: None,
        bidders: None,
        highest_bid: None,
    };
    db.upsert_listing(&listing).unwrap();
    db.update_price_and_status("456", Some(9500), false)
        .unwrap();
    let all = db.get_active_listings().unwrap();
    assert_eq!(all[0].price_czk, Some(9500));
}

#[test]
fn db_settings_roundtrip() {
    let db = ListingDb::open_in_memory().unwrap();
    assert!(db.get_setting("last_seen_id").is_none());
    db.set_setting("last_seen_id", "abc123").unwrap();
    assert_eq!(db.get_setting("last_seen_id").unwrap(), "abc123");
    // overwrite
    db.set_setting("last_seen_id", "def456").unwrap();
    assert_eq!(db.get_setting("last_seen_id").unwrap(), "def456");
}

// ── Brand extraction tests ────────────────────────────────────────────────────

#[test]
fn brand_from_title() {
    let cases = [
        ("iPhone 15 Pro 256GB Blue", Some("Apple")),
        ("Samsung Galaxy S24 Ultra", Some("Samsung")),
        ("Xiaomi Redmi Note 13", Some("Xiaomi")),
        ("POCO X6 Pro 5G", Some("Xiaomi")),
        ("Google Pixel 8 Pro", Some("Google")),
        ("Motorola Edge 50 Pro", Some("Motorola")),
        ("Blender set kitchen", None),
    ];
    for (title, expected_brand) in cases {
        let v = serde_json::json!({ "name": title });
        let result = client::extract_brand_for_test(&v);
        assert_eq!(result.as_deref(), expected_brand, "title: {title}");
    }
}

#[test]
fn brand_from_category() {
    let v = serde_json::json!({
        "name": "Telefon 128GB černý",
        "categoryPath": [
            {"id": 100837, "name": "Mobily a chytrá elektronika"},
            {"id": 100838, "name": "Mobilní telefony"},
            {"id": 107152, "name": "iPhone"}
        ]
    });
    assert_eq!(client::extract_brand_for_test(&v).as_deref(), Some("Apple"));
}

#[test]
fn condition_normalisation() {
    assert_eq!(client::normalise_condition_for_test("Nový"), "new");
    assert_eq!(client::normalise_condition_for_test("Použité"), "used");
    assert_eq!(client::normalise_condition_for_test("Poškozeno"), "damaged");
}

// ── Import data tests ─────────────────────────────────────────────────────────

#[test]
fn build_import_data_produces_events() {
    use super::worker;
    use chrono::Duration;

    let listings = vec![
        Listing {
            id: "1".into(),
            title: "iPhone 15 Pro".into(),
            end_time: Some(Utc::now() + Duration::hours(5)),
            price_czk: Some(20000),
            seller: Some("seller".into()),
            url: Some("https://aukro.cz/item/1".into()),
            brand: Some("Apple".into()),
            condition: Some("used".into()),
            fetched_at: Utc::now(),
            finished: false,
            shipping: vec![],
            watchers: None,
            bidders: None,
            highest_bid: None,
        },
        Listing {
            id: "2".into(),
            title: "Samsung Galaxy S24".into(),
            end_time: Some(Utc::now() + Duration::days(3)),
            price_czk: Some(12000),
            seller: None,
            url: None,
            brand: Some("Samsung".into()),
            condition: None,
            fetched_at: Utc::now(),
            finished: false,
            shipping: vec![],
            watchers: None,
            bidders: None,
            highest_bid: None,
        },
    ];

    let data = worker::build_import_data(listings);
    assert_eq!(data.events.len(), 2);
    assert_eq!(data.source_id, "aukro_phones::phones");

    let iphone = &data.events[0];
    assert!(iphone.tags.contains(&"brand::Apple".to_string()));
    assert!(iphone.tags.contains(&"condition::used".to_string()));
    assert!(iphone.tags.contains(&"aukro::auction".to_string()));
    assert!(iphone.tags.contains(&"auction::ending_today".to_string()));
    assert!(iphone.description.contains("20000 Kč"));

    let samsung = &data.events[1];
    assert!(
        samsung
            .tags
            .contains(&"auction::ending_this_week".to_string())
    );
    assert!(!samsung.tags.contains(&"auction::ending_today".to_string()));
}

// Network tests — excluded from default test run
#[test]
#[ignore]
fn network_search_phones() {
    let page = client::search_phones(0, client::DEFAULT_CATEGORY_URL).unwrap();
    assert!(
        !page.items.is_empty(),
        "expected phone listings from SSR HTML"
    );
    println!("Items: {}, has_more: {}", page.items.len(), page.has_more);
    println!(
        "First item: id={} title={:?} price={:?} watchers={:?} bidders={:?}",
        page.items[0].id,
        page.items[0].title,
        page.items[0].price_czk,
        page.items[0].watchers,
        page.items[0].bidders
    );
}

#[test]
#[ignore]
fn probe_first_ssr_item_keys() {
    // Prints the raw SSR JSON for the first item so field names can be verified.
    let ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Safari/537.36";
    let html = ureq::get("https://aukro.cz/mobilni-telefony")
        .set("User-Agent", ua)
        .set("Accept", "text/html,application/xhtml+xml")
        .set("Accept-Language", "cs-CZ,cs;q=0.9")
        .call()
        .expect("fetch failed")
        .into_string()
        .expect("body failed");

    let start = html
        .find("[{\"itemId\":")
        .expect("SSR item array not found in HTML");
    let mut depth = 0usize;
    let mut end = start;
    for (j, c) in html[start..].char_indices() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    end = start + j + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    let arr: Vec<serde_json::Value> =
        serde_json::from_str(&html[start..end]).expect("parse failed");
    let first = arr.into_iter().next().expect("empty array");
    println!(
        "First SSR item keys: {:?}",
        first.as_object().map(|m| m.keys().collect::<Vec<_>>())
    );
    println!(
        "Full first item:\n{}",
        serde_json::to_string_pretty(&first).unwrap()
    );
    panic!("done — check output above");
}

#[test]
#[ignore]
fn probe_ssr_html() {
    let ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Safari/537.36";
    let resp = ureq::get("https://aukro.cz/mobilni-telefony")
        .set("User-Agent", ua)
        .set("Accept", "text/html,application/xhtml+xml")
        .set("Accept-Language", "cs-CZ,cs;q=0.9")
        .call()
        .expect("request failed");
    let html = resp.into_string().expect("body failed");
    // Print first full Product JSON-LD object
    if let Some(p) = html.find("\"@type\":\"Product\"") {
        // Walk back to find opening { of this object
        let brace = html[..p].rfind('{').unwrap_or(0);
        // Walk forward to find closing } by counting braces
        let mut depth = 0;
        let mut end = brace;
        for (i, c) in html[brace..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = brace + i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        println!("First Product JSON-LD:\n{}", &html[brace..end]);
    }
    panic!("done — check output");
}

// ponytail: throwaway probe, keeping for future re-runs if API changes again
#[test]
#[ignore]
fn probe_endpoints() {
    let base = "https://aukro.cz/api/v2";
    let browser_ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Safari/537.36";

    fn get(url: &str, ua: &str, extra: &[(&str, &str)]) -> (u16, String) {
        let mut req = ureq::get(url)
            .set("User-Agent", ua)
            .set("Accept", "application/json")
            .set("Accept-Language", "cs-CZ,cs;q=0.9");
        for (k, v) in extra {
            req = req.set(k, v);
        }
        match req.call() {
            Ok(r) => {
                let s = r.into_string().unwrap_or_default();
                (200, s[..s.len().min(300)].to_string())
            }
            Err(ureq::Error::Status(c, r)) => (
                c,
                r.into_string().unwrap_or_default()[..]
                    .chars()
                    .take(300)
                    .collect(),
            ),
            Err(e) => (0, e.to_string()),
        }
    }

    fn post(url: &str, ua: &str, body: &str) -> (u16, String) {
        match ureq::post(url)
            .set("User-Agent", ua)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .set("Accept-Language", "cs-CZ,cs;q=0.9")
            .send_string(body)
        {
            Ok(r) => {
                let s = r.into_string().unwrap_or_default();
                (200, s[..s.len().min(300)].to_string())
            }
            Err(ureq::Error::Status(c, r)) => (
                c,
                r.into_string().unwrap_or_default()[..]
                    .chars()
                    .take(300)
                    .collect(),
            ),
            Err(e) => (0, e.to_string()),
        }
    }

    // First: get full error from search to learn the header name
    let (_, full_err) = post(
        &format!("{base}/offers/searchItemsCommon?size=1"),
        browser_ua,
        r#"{"categorySeoUrl":"mobilni-telefony"}"#,
    );
    println!("Full search 400 body:\n{full_err}\n");

    // Try to find API key embedded in aukro.cz homepage HTML
    let (hcode, html) = get("https://aukro.cz/mobilni-telefony", browser_ua, &[]);
    println!("Homepage status: {hcode}");
    // Look for apiKey / api_key patterns in HTML
    for pattern in &[
        "apiKey",
        "api_key",
        "x-api-key",
        "X-API-Key",
        "\"key\":",
        "clientKey",
        "publicKey",
    ] {
        if let Some(pos) = html.find(pattern) {
            let snippet: String = html[pos..].chars().take(80).collect();
            println!("  found '{pattern}' at {pos}: {snippet}");
        }
    }
    println!();

    // Extract JS bundle URLs from homepage and search for API key
    let _js_urls: Vec<String> = {
        let mut urls = Vec::new();
        let mut pos = 0;
        while let Some(i) = html[pos..].find("src=\"") {
            let start = pos + i + 5;
            if let Some(end) = html[start..].find('"') {
                let src = &html[start..start + end];
                if src.contains(".js") {
                    let full = if src.starts_with("http") {
                        src.to_string()
                    } else if src.starts_with('/') {
                        format!("https://aukro.cz{src}")
                    } else {
                        format!("https://aukro.cz/{src}")
                    };
                    urls.push(full);
                }
            }
            pos = start;
        }
        urls
    };
    // Search HTML itself for embedded config / SSR data
    for pattern in &[
        "__NEXT_DATA__",
        "window.__",
        "X-Aukro-Api-Key",
        "aukroApiKey",
        "apiKey",
        "AUKRO_API",
    ] {
        if let Some(p) = html.find(pattern) {
            let snippet: String = html[p..].chars().take(200).collect();
            println!("HTML hit '{pattern}': …{snippet}…");
        }
    }
    // All cdn.aukro.cz URLs in HTML
    {
        let mut pos = 0;
        let mut cdn_count = 0;
        while let Some(i) = html[pos..].find("cdn.aukro.cz") {
            let start = pos + i;
            // walk back to find quote
            let url_start = html[..start].rfind('"').map(|p| p + 1).unwrap_or(start);
            let url_end = html[start..]
                .find('"')
                .map(|e| start + e)
                .unwrap_or(html.len());
            let url = &html[url_start..url_end];
            if cdn_count < 5 {
                println!("cdn.aukro.cz url: {url}");
            }
            cdn_count += 1;
            pos = start + 1;
        }
        println!("Total cdn.aukro.cz refs: {cdn_count}");
    }

    // Extract all JS URLs: href/src containing .js from any domain
    let js_urls: Vec<String> = {
        let mut urls = Vec::new();
        for marker in &["href=\"https://", "src=\"https://", "href=\"//", "src=\"//"] {
            let mut pos = 0;
            while let Some(i) = html[pos..].find(marker) {
                let start = pos + i + marker.len() - 2; // keep from https or //
                if let Some(end) = html[start..].find('"') {
                    let url = html[start..start + end].to_string();
                    let full = if url.starts_with("//") {
                        format!("https:{url}")
                    } else {
                        url
                    };
                    if full.contains(".js") && !urls.contains(&full) {
                        urls.push(full);
                    }
                }
                pos = pos + i + 1;
                if pos >= html.len() {
                    break;
                }
            }
        }
        urls
    };
    println!(
        "Found {} JS URLs, scanning for api key pattern…",
        js_urls.len()
    );
    for js_url in &js_urls {
        let (jscode, js_body) = get(js_url, browser_ua, &[]);
        if jscode != 200 {
            continue;
        }
        for pattern in &[
            "X-Aukro-Api-Key",
            "aukroApiKey",
            "AUKRO_API_KEY",
            "aukro-api-key",
            "AukroApiKey",
        ] {
            if let Some(p) = js_body.find(pattern) {
                // grab surrounding context: 60 chars before and after
                let ctx_start = p.saturating_sub(60);
                let ctx_end = (p + 150).min(js_body.len());
                let snippet: String = js_body[ctx_start..ctx_end].chars().collect();
                println!("  HIT in {js_url}\n  pattern '{pattern}': …{snippet}…");
            }
        }
    }
    println!();

    // Try common API key header names on search
    let search_url = format!("{base}/offers/searchItemsCommon?size=1");
    let body = r#"{"categorySeoUrl":"mobilni-telefony"}"#;
    for header in &[
        "X-API-Key",
        "Api-Key",
        "apiKey",
        "x-api-key",
        "Authorization",
        "X-Client-Key",
        "X-App-Key",
        "X-Access-Key",
    ] {
        let (code, resp) = post(&search_url, browser_ua, body); // baseline already done above
        // try with dummy value to see if error message changes
        let (code2, resp2) = match ureq::post(&search_url)
            .set("User-Agent", browser_ua)
            .set("Content-Type", "application/json")
            .set(header, "test-key-123")
            .send_string(body)
        {
            Ok(r) => {
                let s = r.into_string().unwrap_or_default();
                (200u16, s[..s.len().min(200)].to_string())
            }
            Err(ureq::Error::Status(c, r)) => (
                c,
                r.into_string().unwrap_or_default()[..]
                    .chars()
                    .take(200)
                    .collect(),
            ),
            Err(e) => (0, e.to_string()),
        };
        if code2 != code || resp2 != resp {
            println!("Header '{header}' changes response: {code2} {resp2}");
        } else {
            println!("Header '{header}': no change ({code2})");
        }
    }
    println!();

    println!(
        "HTML total length: {} bytes\nFull HTML:\n{html}\n",
        html.len()
    );

    // Config / well-known endpoints that might return a public API key
    println!("\n--- Config endpoint probe ---");
    for path in &[
        "/api/v2/app-config",
        "/api/v2/config",
        "/api/v2/client-config",
        "/api/v2/public-config",
        "/api/v2/settings",
        "/api/v2/init",
        "/api/v2/application",
        "/api/v2/frontend-config",
    ] {
        let (code, body) = get(&format!("https://aukro.cz{path}"), browser_ua, &[]);
        let preview: String = body.chars().take(150).collect();
        println!("{path:40} {code:4}  {preview}");
    }
    println!();

    let cases: &[(&str, Box<dyn Fn() -> (u16, String)>)] = &[
        (
            "GET /token/generate (timeline UA)",
            Box::new(|| {
                get(
                    &format!("{base}/token/generate?userAgent=timeline-aukro/1.0"),
                    "timeline-aukro/1.0",
                    &[],
                )
            }),
        ),
        (
            "GET /token/generate (browser UA)",
            Box::new(|| {
                get(
                    &format!("{base}/token/generate?userAgent=timeline-aukro/1.0"),
                    browser_ua,
                    &[],
                )
            }),
        ),
        (
            "GET /token/generate no userAgent",
            Box::new(|| get(&format!("{base}/token/generate"), browser_ua, &[])),
        ),
        (
            "POST /token/generate empty body",
            Box::new(|| post(&format!("{base}/token/generate"), browser_ua, "{}")),
        ),
        (
            "GET /token (browser UA)",
            Box::new(|| get(&format!("{base}/token"), browser_ua, &[])),
        ),
        (
            "POST /token empty body",
            Box::new(|| post(&format!("{base}/token"), browser_ua, "{}")),
        ),
        (
            "GET /token/anonymous",
            Box::new(|| get(&format!("{base}/token/anonymous"), browser_ua, &[])),
        ),
        (
            "GET /auth/token",
            Box::new(|| get(&format!("{base}/auth/token"), browser_ua, &[])),
        ),
        (
            "GET /offers no token",
            Box::new(|| get(&format!("{base}/offers?size=1"), browser_ua, &[])),
        ),
        (
            "POST /offers/searchItemsCommon no tok",
            Box::new(|| {
                post(
                    &format!("{base}/offers/searchItemsCommon?size=1"),
                    browser_ua,
                    r#"{"categorySeoUrl":"mobilni-telefony"}"#,
                )
            }),
        ),
        (
            "GET /token/generate + Origin header",
            Box::new(|| {
                get(
                    &format!("{base}/token/generate?userAgent=web"),
                    browser_ua,
                    &[
                        ("Origin", "https://aukro.cz"),
                        ("Referer", "https://aukro.cz/"),
                    ],
                )
            }),
        ),
        (
            "GET /v1/token/generate",
            Box::new(|| get("https://aukro.cz/api/v1/token/generate", browser_ua, &[])),
        ),
        (
            "GET /v3/token/generate",
            Box::new(|| get("https://aukro.cz/api/v3/token/generate", browser_ua, &[])),
        ),
    ];

    println!("\n{:<45} {:>4}  body", "endpoint", "HTTP");
    println!("{}", "-".repeat(80));
    for (label, f) in cases {
        let (code, body) = f();
        let preview: String = body.chars().take(120).collect();
        println!("{:<45} {:>4}  {}", label, code, preview);
    }
    panic!("probe done — check output above"); // force output visible even without --nocapture
}
