use scraper::{Html, Selector};
use std::collections::HashMap;
use super::db::Brand;
use chrono::Utc;

pub const BASE: &str = "https://www.gsmarena.com";
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:125.0) Gecko/20100101 Firefox/125.0";

/// Returns Err("RATELIMIT") on 429/503 so the worker can back off and retry.
pub(crate) fn get_raw(url: &str) -> Result<String, String> {
    match ureq::get(url)
        .set("User-Agent", UA)
        .set("Accept", "text/html,application/xhtml+xml")
        .set("Accept-Language", "en-US,en;q=0.9")
        .call()
    {
        Ok(resp) => {
            let html = resp.into_string().map_err(|e| e.to_string())?;
            // GSMArena sometimes returns 200 OK with a "Too Many Requests" body
            if html.len() < 1000 && html.contains("Too Many Requests") {
                return Err("RATELIMIT".into());
            }
            Ok(html)
        }
        Err(ureq::Error::Status(code, _)) if code == 429 || code == 503 => Err("RATELIMIT".into()),
        Err(ureq::Error::Status(code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

// ── Brands ────────────────────────────────────────────────────────────────────

pub fn parse_brands(html: &str) -> Result<Vec<Brand>, String> {
    let doc = Html::parse_document(html);
    let a_sel = Selector::parse("table td > a").unwrap();
    let now = Utc::now();
    let mut brands = Vec::new();

    for a in doc.select(&a_sel) {
        let href = a.value().attr("href").unwrap_or("").trim_end_matches(".php");
        let Some((slug, id)) = parse_brand_href(href) else { continue };
        // Name is the first text node in the <a> (before <br>)
        let name = a.text().next().unwrap_or("").trim().to_string();
        let name = if name.is_empty() { slug.clone() } else { name };
        brands.push(Brand { id: format!("{slug}-phones-{id}"), name, slug, fetched_at: now, updated_at: now });
    }

    if brands.is_empty() {
        return Err("no brands found — GSMArena HTML may have changed".into());
    }
    Ok(brands)
}

fn parse_brand_href(href: &str) -> Option<(String, String)> {
    let i = href.rfind("-phones-")?;
    let slug = href[..i].to_string();
    let id = href[i + "-phones-".len()..].to_string();
    if slug.is_empty() || id.is_empty() { return None; }
    Some((slug, id))
}

// ── Brand phone listing ───────────────────────────────────────────────────────

pub struct PhoneEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    pub announced_year: Option<i32>,
    pub announced_month: Option<u32>,
}

pub fn fetch_brand_phones(brand_id: &str) -> Result<Vec<PhoneEntry>, String> {
    let mut all = Vec::new();
    let mut next_url: Option<String> = Some(format!("{BASE}/{brand_id}.php"));
    while let Some(url) = next_url {
        let html = get_raw(&url)?;
        let (phones, next) = parse_phones_page(&html)?;
        all.extend(phones);
        next_url = next.map(|h| if h.starts_with("http") { h } else { format!("{BASE}/{h}") });
        // ponytail: cap at 2000 — avoids broken pagination loops
        if all.len() >= 2000 { break; }
    }
    Ok(all)
}

pub(crate) fn parse_phones_page(html: &str) -> Result<(Vec<PhoneEntry>, Option<String>), String> {
    let doc = Html::parse_document(html);
    let item_sel = Selector::parse("div.makers li > a").unwrap();
    let name_sel = Selector::parse("strong span").unwrap();
    let span_sel = Selector::parse("span").unwrap();
    let next_sel = Selector::parse("a.pages-next").unwrap();

    let mut phones = Vec::new();
    for a in doc.select(&item_sel) {
        let href = a.value().attr("href").unwrap_or("").trim_end_matches(".php");
        if href.is_empty() { continue; }
        let name = a.select(&name_sel).next()
            .map(|n| n.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        if name.is_empty() { continue; }
        let spans: Vec<_> = a.select(&span_sel).collect();
        let date_text = spans.get(1).map(|s| s.text().collect::<String>()).unwrap_or_default();
        let (year, month) = parse_announced_date(&date_text);
        phones.push(PhoneEntry {
            id: href.to_string(),
            name,
            url: format!("{BASE}/{href}.php"),
            announced_year: year,
            announced_month: month,
        });
    }

    let next = doc.select(&next_sel).next()
        .and_then(|a| a.value().attr("href"))
        .map(str::to_string);
    Ok((phones, next))
}

pub fn parse_announced_date(text: &str) -> (Option<i32>, Option<u32>) {
    const MONTHS: &[(&str, u32)] = &[
        ("January",1),("February",2),("March",3),("April",4),
        ("May",5),("June",6),("July",7),("August",8),
        ("September",9),("October",10),("November",11),("December",12),
        ("Jan",1),("Feb",2),("Mar",3),("Apr",4),
        ("Jun",6),("Jul",7),("Aug",8),("Sep",9),("Oct",10),("Nov",11),("Dec",12),
    ];
    let year = text.split_whitespace()
        .filter_map(|w| { let d: String = w.chars().filter(|c| c.is_ascii_digit()).collect(); d.parse::<i32>().ok() })
        .find(|&y| (1990..=2100).contains(&y));
    let month = MONTHS.iter().find_map(|&(name, n)| text.contains(name).then_some(n));
    (year, month)
}

// ── Phone detail page ─────────────────────────────────────────────────────────

/// Full spec data parsed from a phone's detail page.
pub struct PhoneDetail {
    /// category → (spec_name → value), e.g. "Battery" → {"Type" → "Li-Ion 5000 mAh"}
    pub specs: HashMap<String, HashMap<String, String>>,
}

pub fn parse_phone_detail(html: &str) -> PhoneDetail {
    let doc = Html::parse_document(html);

    // Real GSMArena structure: <div id="specs-list"> wraps <table> elements.
    // Category headers: tr.thead, spec rows have td.ttl (key) and td.nfo (value).
    let thead_sel = Selector::parse("tr.thead td, tr.thead th").unwrap();
    let ttl_sel   = Selector::parse("td.ttl").unwrap();
    let nfo_sel   = Selector::parse("td.nfo").unwrap();
    let row_sel   = Selector::parse("#specs-list tr").unwrap();

    let mut specs: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current_category = String::new();

    for row in doc.select(&row_sel) {
        if let Some(header) = row.select(&thead_sel).next() {
            current_category = header.text().collect::<String>().trim().to_string();
            continue;
        }
        if current_category.is_empty() { continue; }

        let key = row.select(&ttl_sel).next()
            .map(|td| td.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        let val = row.select(&nfo_sel).next()
            .map(|td| td.text().collect::<String>().replace('\u{00a0}', " ").trim().to_string())
            .unwrap_or_default();

        if key.is_empty() || val.is_empty() || val == "-" { continue; }
        specs.entry(current_category.clone()).or_default().insert(key, val);
    }

    PhoneDetail { specs }
}

/// Generate `gsmarena::category::value` tags from a parsed spec map.
pub fn specs_to_tags(specs: &HashMap<String, HashMap<String, String>>) -> Vec<String> {
    let mut tags = Vec::new();

    // Network technology: "GSM / HSPA / LTE / 5G"
    if let Some(net) = specs.get("Network") {
        if let Some(tech) = net.get("Technology") {
            for t in ["5G", "LTE", "HSPA+", "HSPA", "GSM", "CDMA", "NR"] {
                if tech.contains(t) {
                    tags.push(format!("gsmarena::network::{}", t.replace('+', "plus")));
                }
            }
        }
    }

    // Battery capacity
    if let Some(battery) = specs.get("Battery") {
        // Try "Type" key first, then any value in the category
        let candidate = battery.get("Type").or_else(|| battery.values().next()).map(String::as_str).unwrap_or("");
        if let Some(mah) = extract_mah(candidate) {
            tags.push(format!("gsmarena::battery::{mah}mAh"));
        }
    }

    // Platform
    if let Some(platform) = specs.get("Platform") {
        if let Some(os) = platform.get("OS") {
            let cleaned = extract_os_version(os).replace(' ', "_");
            if !cleaned.is_empty() { tags.push(format!("gsmarena::os::{cleaned}")); }
        }
        if let Some(chip) = platform.get("Chipset") {
            if let Some(c) = extract_chipset(chip) {
                tags.push(format!("gsmarena::chipset::{}", c.replace(' ', "_")));
            }
        }
    }

    // Memory
    if let Some(mem) = specs.get("Memory") {
        // "Internal" is typically "128GB 8GB RAM, 256GB 12GB RAM, ..."
        let internal = mem.get("Internal").or_else(|| mem.get("RAM")).map(String::as_str).unwrap_or("");
        // Take first variant only
        let first_variant = internal.split(',').next().unwrap_or(internal);
        if let Some(ram) = extract_gb_with_label(first_variant, "RAM") {
            tags.push(format!("gsmarena::ram::{ram}"));
        }
        if let Some(storage) = extract_leading_gb(first_variant) {
            tags.push(format!("gsmarena::storage::{storage}"));
        }
    }

    // Display size
    if let Some(display) = specs.get("Display") {
        if let Some(size) = display.get("Size") {
            if let Some(inches) = extract_inches(size) {
                tags.push(format!("gsmarena::display::{inches}"));
            }
        }
    }

    // NFC
    if let Some(comms) = specs.get("Comms") {
        if let Some(nfc) = comms.get("NFC") {
            if nfc.to_lowercase().contains("yes") {
                tags.push("gsmarena::nfc::yes".into());
            }
        }
    }

    // Main camera resolution (first/main sensor MP)
    for camera_key in ["Main Camera", "Camera"] {
        if let Some(cam) = specs.get(camera_key) {
            let text = cam.get("Single").or_else(|| cam.get("Triple")).or_else(|| cam.get("Dual"))
                .or_else(|| cam.values().next())
                .map(String::as_str).unwrap_or("");
            if let Some(mp) = extract_first_mp(text) {
                tags.push(format!("gsmarena::camera::{mp}MP"));
                break;
            }
        }
    }

    tags
}

// ── Spec value extractors ─────────────────────────────────────────────────────

fn extract_mah(text: &str) -> Option<String> {
    let re = regex::Regex::new(r"(\d[\d,]+)\s*mAh").ok()?;
    let cap = re.captures(text)?;
    Some(cap[1].replace(',', ""))
}

fn extract_os_version(os: &str) -> String {
    // "Android 14, One UI 6.1" → "Android_14"; "iOS 17.0" → "iOS_17"
    let part = os.split(',').next().unwrap_or(os);
    let part = part.split('(').next().unwrap_or(part).trim();
    // Keep only first two words (e.g. "Android 14")
    let words: Vec<&str> = part.split_whitespace().take(2).collect();
    words.join("_")
}

fn extract_chipset(chip: &str) -> Option<String> {
    for keyword in ["Snapdragon", "Dimensity", "Exynos", "Apple", "Kirin", "Helio", "Tensor", "Unisoc"] {
        if let Some(pos) = chip.find(keyword) {
            let part = &chip[pos..];
            // Stop at " (" (variant info) or end of string
            let end = part.find(" (").unwrap_or(part.len());
            return Some(part[..end].trim().to_string());
        }
    }
    None
}

/// Extract "12GB" from "128GB 12GB RAM"
fn extract_gb_with_label(text: &str, label: &str) -> Option<String> {
    let re = regex::Regex::new(&format!(r"(\d+)\s*GB\s*{label}")).ok()?;
    let cap = re.captures(text)?;
    Some(format!("{}GB", &cap[1]))
}

/// Extract leading storage like "128GB" from "128GB 8GB RAM"
fn extract_leading_gb(text: &str) -> Option<String> {
    let re = regex::Regex::new(r"^(\d+)\s*GB").ok()?;
    let cap = re.captures(text.trim())?;
    // Don't confuse storage with RAM if it's followed immediately by "GB RAM"
    if text.contains("GB RAM") && !text.trim().starts_with(&format!("{}GB RAM", &cap[1])) {
        return Some(format!("{}GB", &cap[1]));
    }
    // If the only GB value is RAM, skip
    if !text.contains("GB RAM") { return Some(format!("{}GB", &cap[1])); }
    None
}

fn extract_inches(text: &str) -> Option<String> {
    // "6.7 inches, 107.4 cm2..." → "6.7\""
    let re = regex::Regex::new(r"(\d+\.?\d*)\s*inches").ok()?;
    let cap = re.captures(text)?;
    Some(format!("{}\"", &cap[1]))
}

fn extract_first_mp(text: &str) -> Option<String> {
    let re = regex::Regex::new(r"(\d+)\s*MP").ok()?;
    let cap = re.captures(text)?;
    Some(cap[1].to_string())
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
pub mod test_html {
    pub const MAKERS_HTML: &str = r#"
        <html><body>
        <table>
        <tr>
        <td><a href=samsung-phones-9.php>Samsung<br><span>1000 devices</span></a></td>
        <td><a href=apple-phones-48.php>Apple<br><span>200 devices</span></a></td>
        <td><a href=nokia-phones-1.php>Nokia<br><span>800 devices</span></a></td>
        </tr>
        </table>
        </body></html>
    "#;

    pub const BRAND_HTML: &str = r#"
        <html><body>
        <div class="makers">
        <ul>
        <li><a href="samsung_galaxy_s24-12345.php">
            <img/><p><strong><span>Samsung Galaxy S24</span></strong><span>Jan 2024</span></p>
        </a></li>
        <li><a href="samsung_galaxy_s23-11111.php">
            <img/><p><strong><span>Samsung Galaxy S23</span></strong><span>February 2023</span></p>
        </a></li>
        <li><a href="samsung_galaxy_a35-99999.php">
            <img/><p><strong><span>Samsung Galaxy A35</span></strong><span>2024</span></p>
        </a></li>
        </ul>
        </div>
        </body></html>
    "#;

    pub const DETAIL_HTML: &str = r#"
        <html><body>
        <div id="specs-list">
        <table>
        <tbody>
        <tr class="thead"><td colspan="2" id="network"><strong>Network</strong></td></tr>
        <tr><td class="ttl"><a>Technology</a></td><td class="nfo">GSM / HSPA / LTE / 5G</td></tr>
        <tr class="thead"><td colspan="2" id="launch"><strong>Launch</strong></td></tr>
        <tr><td class="ttl"><a>Announced</a></td><td class="nfo">2024, January 17</td></tr>
        <tr class="thead"><td colspan="2" id="platform"><strong>Platform</strong></td></tr>
        <tr><td class="ttl"><a>OS</a></td><td class="nfo">Android 14, One UI 6.1</td></tr>
        <tr><td class="ttl"><a>Chipset</a></td><td class="nfo">Qualcomm SM8650-AC Snapdragon 8 Gen 3 for Galaxy (3 nm)</td></tr>
        <tr class="thead"><td colspan="2" id="memory"><strong>Memory</strong></td></tr>
        <tr><td class="ttl"><a>Internal</a></td><td class="nfo">128GB 12GB RAM, 256GB 12GB RAM</td></tr>
        <tr class="thead"><td colspan="2" id="battery"><strong>Battery</strong></td></tr>
        <tr><td class="ttl"><a>Type</a></td><td class="nfo">Li-Ion 4000 mAh, non-removable</td></tr>
        <tr class="thead"><td colspan="2" id="comms"><strong>Comms</strong></td></tr>
        <tr><td class="ttl"><a>NFC</a></td><td class="nfo">Yes</td></tr>
        <tr class="thead"><td colspan="2" id="display"><strong>Display</strong></td></tr>
        <tr><td class="ttl"><a>Size</a></td><td class="nfo">6.2 inches, 94.0 cm2</td></tr>
        <tr class="thead"><td colspan="2" id="main-camera"><strong>Main Camera</strong></td></tr>
        <tr><td class="ttl"><a>Triple</a></td><td class="nfo">50 MP, f/1.8, 24mm (wide)</td></tr>
        </tbody>
        </table>
        </div>
        </body></html>
    "#;
}
