use chrono::{DateTime, FixedOffset, Utc};

const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0.0.0 Safari/537.36";
pub const DEFAULT_CATEGORY_URL: &str = "https://aukro.cz/mobilni-telefony";
const PAGE_SIZE: usize = 60; // observed items per SSR page

#[derive(Debug, Clone)]
pub struct OfferSummary {
    pub id: String,
    pub title: String,
    pub end_time: Option<DateTime<Utc>>,
    pub price_czk: Option<i64>,
    pub seller: Option<String>,
    pub url: Option<String>,
    pub brand: Option<String>,
    pub condition: Option<String>,
    /// Shipping options: (method name, price in CZK), sorted cheapest first at parse time.
    pub shipping: Vec<(String, i64)>,
    pub watchers: Option<i64>,
    pub bidders: Option<i64>,
    /// Current highest bid (biddingPrice), distinct from starting price.
    pub highest_bid: Option<i64>,
}

pub struct SearchPage {
    pub items: Vec<OfferSummary>,
    pub has_more: bool,
}

// ── HTML scraping ─────────────────────────────────────────────────────────────

pub fn search_phones(page: u32, category_url: &str) -> Result<SearchPage, String> {
    let url = if page == 0 {
        category_url.to_string()
    } else {
        format!("{category_url}?page={}", page + 1) // aukro pages are 1-based
    };

    let html = fetch_html(&url)?;
    let items = parse_items_json(&html);
    let has_more = items.len() >= PAGE_SIZE;
    Ok(SearchPage { items, has_more })
}

fn fetch_html(url: &str) -> Result<String, String> {
    ureq::get(url)
        .set("User-Agent", BROWSER_UA)
        .set("Accept", "text/html,application/xhtml+xml")
        .set("Accept-Language", "cs-CZ,cs;q=0.9")
        .call()
        .map_err(|e| format!("fetch {url}: {e}"))?
        .into_string()
        .map_err(|e| e.to_string())
}

// aukro SSR page embeds a [{"itemId":...}] array in the HTML with full item data
fn parse_items_json(html: &str) -> Vec<OfferSummary> {
    let start = match html.find("[{\"itemId\":") {
        Some(i) => i,
        None => return vec![],
    };

    // Walk brackets to find the array end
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

    let arr: Vec<serde_json::Value> = match serde_json::from_str(&html[start..end]) {
        Ok(v) => v,
        Err(_) => return vec![],
    };

    arr.into_iter().filter_map(|v| item_from_json(&v)).collect()
}

fn item_from_json(v: &serde_json::Value) -> Option<OfferSummary> {
    let id = v["itemId"].as_u64()?.to_string();
    let title = v["itemName"].as_str().unwrap_or("").to_string();

    let seo_url = v["seoUrl"].as_str().unwrap_or("");
    let url = Some(format!("https://aukro.cz/{seo_url}-{id}"));

    let price_czk = v["price"]["amount"]
        .as_f64()
        .map(|f| f as i64)
        .filter(|&p| p > 0);

    let seller = v["sellerLogin"].as_str().map(str::to_string);

    let end_time = v["endingTime"].as_str().and_then(parse_aukro_time);

    // condition: attributeId 48 = "Stav zboží"
    let condition = v["attributes"].as_array().and_then(|attrs| {
        attrs
            .iter()
            .find(|a| a["attributeId"].as_u64() == Some(48))
            .and_then(|a| a["attributeValue"].as_str())
            .map(normalise_condition)
    });

    // brand from last categoryPath segment, then title
    let brand = v["categoryPath"]
        .as_array()
        .and_then(|path| path.last())
        .and_then(|last| last["name"].as_str())
        .and_then(extract_brand_from_category_name)
        .or_else(|| extract_brand_from_title(&title));

    let shipping = parse_shipping(v);

    let watchers = v["watchersCount"].as_i64();
    let bidders = v["buyersCountRelative"].as_i64();
    let highest_bid = v["biddingPrice"]["amount"]
        .as_f64()
        .map(|f| f as i64)
        .filter(|&p| p > 0);

    Some(OfferSummary {
        id,
        title,
        end_time,
        price_czk,
        seller,
        url,
        brand,
        condition,
        shipping,
        watchers,
        bidders,
        highest_bid,
    })
}

/// Parse delivery/shipping options from the SSR JSON item object.
/// Tries multiple candidate keys; returns sorted cheapest-first.
fn parse_shipping(v: &serde_json::Value) -> Vec<(String, i64)> {
    // Aukro SSR JSON may have delivery info under these keys.
    let candidates = [
        v.get("deliveryMethods"),
        v.get("postageOptions"),
        v.get("deliveries"),
        v.get("shipping"),
        v.get("postage"),
    ];
    for arr_opt in candidates.into_iter().flatten() {
        let Some(arr) = arr_opt.as_array() else {
            continue;
        };
        let mut options: Vec<(String, i64)> = arr
            .iter()
            .filter_map(|item| {
                let name = item
                    .get("name")
                    .or_else(|| item.get("title"))
                    .or_else(|| item.get("methodName"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Doprava")
                    .to_string();
                let price = item
                    .get("price")
                    .and_then(|p| p.get("amount").or(Some(p)))
                    .and_then(|p| p.as_f64())
                    .map(|f| f as i64)?;
                Some((name, price))
            })
            .collect();
        if !options.is_empty() {
            options.sort_unstable_by_key(|(_, p)| *p);
            return options;
        }
    }
    vec![]
}

fn parse_aukro_time(s: &str) -> Option<DateTime<Utc>> {
    DateTime::<FixedOffset>::parse_from_rfc3339(s)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn normalise_condition(raw: &str) -> String {
    match raw {
        "Nové" | "Nový" => "new".into(),
        "Použité" | "Použitý" => "used".into(),
        "Poškozeno" | "Poškozený" => "damaged".into(),
        other => other.to_lowercase(),
    }
}

fn extract_brand_from_category_name(name: &str) -> Option<String> {
    // "Mobilní telefony Jiné" / "Mobilní telefony" are too generic
    if name.starts_with("Mobilní telefony") {
        return None;
    }
    Some(normalise_brand(name))
}

fn extract_brand_from_title(title: &str) -> Option<String> {
    const KNOWN: &[&str] = &[
        "iPhone",
        "Apple",
        "Samsung",
        "Galaxy",
        "Xiaomi",
        "Redmi",
        "POCO",
        "Huawei",
        "Honor",
        "Google Pixel",
        "OnePlus",
        "Motorola",
        "Moto ",
        "Nokia",
        "Sony",
        "Xperia",
        "OPPO",
        "Realme",
        "Nothing",
        "Fairphone",
    ];
    let lower = title.to_lowercase();
    for brand in KNOWN {
        if lower.contains(&brand.to_lowercase()) {
            return Some(normalise_brand(brand.trim()));
        }
    }
    None
}

fn normalise_brand(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("apple") || lower.contains("iphone") {
        return "Apple".into();
    }
    if lower.contains("samsung") {
        return "Samsung".into();
    }
    if lower.contains("xiaomi") || lower.contains("redmi") || lower.contains("poco") {
        return "Xiaomi".into();
    }
    if lower.contains("huawei") || lower.contains("honor") {
        return "Huawei".into();
    }
    if lower.contains("google") || lower.contains("pixel") {
        return "Google".into();
    }
    if lower.contains("oneplus") {
        return "OnePlus".into();
    }
    if lower.contains("motorola") || lower.contains("moto") {
        return "Motorola".into();
    }
    if lower.contains("nokia") {
        return "Nokia".into();
    }
    if lower.contains("sony") || lower.contains("xperia") {
        return "Sony".into();
    }
    if lower.contains("oppo") {
        return "OPPO".into();
    }
    let mut chars = raw.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

// ── Test helpers ──────────────────────────────────────────────────────────────

#[cfg(test)]
pub fn normalise_condition_for_test(s: &str) -> String {
    normalise_condition(s)
}

#[cfg(test)]
pub fn extract_brand_for_test(v: &serde_json::Value) -> Option<String> {
    let title = v["name"].as_str().unwrap_or("");
    v["categoryPath"]
        .as_array()
        .and_then(|p| p.last())
        .and_then(|l| l["name"].as_str())
        .and_then(extract_brand_from_category_name)
        .or_else(|| extract_brand_from_title(title))
}

#[cfg(test)]
pub fn parse_items_for_test(html: &str) -> Vec<OfferSummary> {
    parse_items_json(html)
}
