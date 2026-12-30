use super::db::Brand;
use chrono::Utc;
use scraper::{Html, Selector};
use std::collections::HashMap;
use std::sync::OnceLock;

pub const BASE: &str = "https://www.gsmarena.com";
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:125.0) Gecko/20100101 Firefox/125.0";

/// Returns Err("RATELIMIT") on 429/503, Err("CLOUDFLARE") on CF challenge.
/// For `auto://ip:port` proxies, tries socks5/socks4/http in parallel and caches the winner.
pub(crate) fn get_raw(url: &str, proxy: Option<&str>) -> Result<String, String> {
    if let Some(p) = proxy {
        // auto://ip:port — try socks5, socks4, http in parallel; cache winner
        if let Some(addr) = p.strip_prefix("auto://") {
            return try_proxy_candidates(
                url,
                p,
                &[
                    format!("socks5://{addr}"),
                    format!("socks4://{addr}"),
                    format!("{}{addr}", concat!("http", "://")),
                ],
            );
        }
        // https://ip:port — handled natively by reqwest in get_raw_with_proxy
        if p.starts_with("https://") {
            return get_raw_with_proxy(url, Some(p));
        }
        // http://ip:443 — likely SOCKS mislabeled; try socks5/socks4 first
        if let Some(addr) = p.strip_prefix(concat!("http", "://")) {
            if addr.ends_with(":443") {
                return try_proxy_candidates(
                    url,
                    p,
                    &[
                        format!("socks5://{addr}"),
                        format!("socks4://{addr}"),
                        p.to_string(),
                    ],
                );
            }
        }
    }
    get_raw_with_proxy(url, proxy)
}

fn try_proxy_candidates(
    url: &str,
    pool_key: &str,
    candidates: &[String],
) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    for candidate in candidates {
        let tx = tx.clone();
        let url = url.to_string();
        let candidate = candidate.clone();
        std::thread::spawn(move || {
            let _ = tx.send((
                candidate.clone(),
                get_raw_with_proxy(&url, Some(&candidate)),
            ));
        });
    }
    drop(tx);
    let mut last_err = String::new();
    for (candidate, result) in rx {
        match result {
            Ok(html) => {
                crate::proxy::pool()
                    .lock()
                    .unwrap()
                    .resolve_auto(pool_key, &candidate);
                return Ok(html);
            }
            Err(e) if matches!(e.as_str(), "RATELIMIT" | "CLOUDFLARE") => return Err(e),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn get_raw_with_proxy(url: &str, proxy: Option<&str>) -> Result<String, String> {
    // ureq doesn't support https:// proxy scheme; use reqwest for those
    if let Some(p) = proxy {
        if p.starts_with("https://") {
            return get_raw_reqwest(url, p);
        }
    }

    let t = std::time::Duration::from_secs(8);
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(t)
        .timeout_read(t)
        .timeout(t);
    if let Some(p) = proxy {
        match ureq::Proxy::new(p) {
            Ok(px) => {
                builder = builder.proxy(px);
            }
            Err(e) => eprintln!("proxy parse error {p}: {e}"),
        }
    }
    let agent = builder.build();
    match agent
        .get(url)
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
            if html.contains("Just a moment")
                || html.contains("_cf_chl_")
                || html.contains("cf-browser-verification")
            {
                return Err("CLOUDFLARE".into());
            }
            if html.len() < 4000
                && (html.contains("Bad Request")
                    || html.contains("403 Forbidden")
                    || html.contains("Access Denied"))
            {
                return Err("CLOUDFLARE".into());
            }
            Ok(html)
        }
        Err(ureq::Error::Status(code, _)) if code == 429 || code == 503 || code == 403 => {
            Err("RATELIMIT".into())
        }
        Err(ureq::Error::Status(code, _)) => Err(format!("HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

fn get_raw_reqwest(url: &str, proxy_url: &str) -> Result<String, String> {
    let proxy = reqwest::Proxy::all(proxy_url).map_err(|e| e.to_string())?;
    let client = reqwest::blocking::Client::builder()
        .proxy(proxy)
        .timeout(std::time::Duration::from_secs(8))
        .user_agent(UA)
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(url)
        .header("Accept", "text/html,application/xhtml+xml")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .map_err(|e| e.to_string())?;
    let code = resp.status().as_u16();
    if code == 429 || code == 503 || code == 403 {
        return Err("RATELIMIT".into());
    }
    if !resp.status().is_success() {
        return Err(format!("HTTP {code}"));
    }
    let html = resp.text().map_err(|e| e.to_string())?;
    if html.len() < 1000 && html.contains("Too Many Requests") {
        return Err("RATELIMIT".into());
    }
    if html.contains("Just a moment")
        || html.contains("_cf_chl_")
        || html.contains("cf-browser-verification")
    {
        return Err("CLOUDFLARE".into());
    }
    if html.len() < 4000
        && (html.contains("Bad Request")
            || html.contains("403 Forbidden")
            || html.contains("Access Denied"))
    {
        return Err("CLOUDFLARE".into());
    }
    Ok(html)
}

// ── Brands ────────────────────────────────────────────────────────────────────

pub fn parse_brands(html: &str) -> Result<Vec<Brand>, String> {
    let doc = Html::parse_document(html);
    let a_sel = Selector::parse("table td > a").unwrap();
    let now = Utc::now();
    let mut brands = Vec::new();

    for a in doc.select(&a_sel) {
        let href = a
            .value()
            .attr("href")
            .unwrap_or("")
            .trim_end_matches(".php");
        let Some((slug, id)) = parse_brand_href(href) else {
            continue;
        };
        // Name is the first text node in the <a> (before <br>)
        let name = a.text().next().unwrap_or("").trim().to_string();
        let name = if name.is_empty() { slug.clone() } else { name };
        brands.push(Brand {
            id: format!("{slug}-phones-{id}"),
            name,
            slug,
            fetched_at: now,
            updated_at: now,
        });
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
    if slug.is_empty() || id.is_empty() {
        return None;
    }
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

pub(crate) fn parse_phones_page(html: &str) -> Result<(Vec<PhoneEntry>, Option<String>), String> {
    let doc = Html::parse_document(html);
    let item_sel = Selector::parse("div.makers li > a").unwrap();
    let name_sel = Selector::parse("strong span").unwrap();
    let span_sel = Selector::parse("span").unwrap();
    let next_sel = Selector::parse("a.pages-next").unwrap();

    let mut phones = Vec::new();
    for a in doc.select(&item_sel) {
        let href = a
            .value()
            .attr("href")
            .unwrap_or("")
            .trim_end_matches(".php");
        if href.is_empty() {
            continue;
        }
        let name = a
            .select(&name_sel)
            .next()
            .map(|n| n.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let spans: Vec<_> = a.select(&span_sel).collect();
        let date_text = spans
            .get(1)
            .map(|s| s.text().collect::<String>())
            .unwrap_or_default();
        let (year, month) = parse_announced_date(&date_text);
        phones.push(PhoneEntry {
            id: href.to_string(),
            name,
            url: format!("{BASE}/{href}.php"),
            announced_year: year,
            announced_month: month,
        });
    }

    // GSMArena nav-pages: next button is <a class="prevnextbutton" title="Next page">.
    // Disabled (last page) is <a class="prevnextbuttondis"> — no href to follow.
    let next_href = doc
        .select(&next_sel)
        .next()
        .or_else(|| {
            for sel_str in &[
                r#"a.prevnextbutton[title="Next page"]"#,
                "a.nextpg",
                "a[rel=next]",
                "li.pages-next > a",
            ] {
                if let Ok(s) = Selector::parse(sel_str) {
                    if let Some(a) = doc.select(&s).next() {
                        return Some(a);
                    }
                }
            }
            None
        })
        .and_then(|a| a.value().attr("href"))
        .filter(|h| !h.is_empty() && *h != "#")
        .map(str::to_string);
    Ok((phones, next_href))
}

pub fn parse_announced_date(text: &str) -> (Option<i32>, Option<u32>) {
    const MONTHS: &[(&str, u32)] = &[
        ("January", 1),
        ("February", 2),
        ("March", 3),
        ("April", 4),
        ("May", 5),
        ("June", 6),
        ("July", 7),
        ("August", 8),
        ("September", 9),
        ("October", 10),
        ("November", 11),
        ("December", 12),
        ("Jan", 1),
        ("Feb", 2),
        ("Mar", 3),
        ("Apr", 4),
        ("Jun", 6),
        ("Jul", 7),
        ("Aug", 8),
        ("Sep", 9),
        ("Oct", 10),
        ("Nov", 11),
        ("Dec", 12),
    ];
    let year = text
        .split_whitespace()
        .filter_map(|w| {
            let d: String = w.chars().filter(|c| c.is_ascii_digit()).collect();
            d.parse::<i32>().ok()
        })
        .find(|&y| (1990..=2100).contains(&y));
    let month = MONTHS
        .iter()
        .find_map(|&(name, n)| text.contains(name).then_some(n));
    (year, month)
}

// ── Phone detail page ─────────────────────────────────────────────────────────

/// Full spec data parsed from a phone's detail page.
pub struct PhoneDetail {
    /// category → (spec_name → value), e.g. "Battery" → {"Type" → "Li-Ion 5000 mAh"}
    pub specs: HashMap<String, HashMap<String, String>>,
    /// sibling model variants from the swiper: (id, name, url)
    pub variants: Vec<(String, String, String)>,
}

pub fn parse_phone_detail(html: &str) -> PhoneDetail {
    let doc = Html::parse_document(html);

    // GSMArena structure: <div id="specs-list"> with <table> rows.
    // Category label: <th scope="row" rowspan="N">Category</th> in the first row of each group.
    // Spec rows have td.ttl (key) and td.nfo (value).
    let th_sel = Selector::parse("th[scope=row]").unwrap();
    let ttl_sel = Selector::parse("td.ttl").unwrap();
    let nfo_sel = Selector::parse("td.nfo").unwrap();
    let row_sel = Selector::parse("#specs-list tr").unwrap();

    let mut specs: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut current_category = String::new();

    for row in doc.select(&row_sel) {
        if let Some(th) = row.select(&th_sel).next() {
            current_category = th.text().collect::<String>().trim().to_string();
        }
        if current_category.is_empty() {
            continue;
        }

        let key = row
            .select(&ttl_sel)
            .next()
            .map(|td| td.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        let val = row
            .select(&nfo_sel)
            .next()
            .map(|td| {
                td.text()
                    .collect::<String>()
                    .replace('\u{00a0}', " ")
                    .trim()
                    .to_string()
            })
            .unwrap_or_default();

        if key.is_empty() || val.is_empty() || val == "-" {
            continue;
        }
        specs
            .entry(current_category.clone())
            .or_default()
            .insert(key, val);
    }

    let variants = parse_spec_versions(html);
    PhoneDetail { specs, variants }
}

/// Parse variant model names from the `var SPEC_VERSIONS` JS block.
/// Returns (model_num, display_name, "") — no separate URLs; all variants share one page.
pub fn parse_spec_versions(html: &str) -> Vec<(String, String, String)> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r#"\["([a-z0-9]+)",\s*\{[^}]{0,300}"modelname":\s*"([^"]+)""#).unwrap()
    });
    let start = match html.find("SPEC_VERSIONS") {
        Some(i) => i,
        None => return vec![],
    };
    let end = html[start..]
        .find("</script>")
        .map(|j| start + j)
        .unwrap_or(html.len());
    re.captures_iter(&html[start..end])
        .map(|c| (c[1].to_string(), c[2].to_string(), String::new()))
        .collect()
}

/// Extract device name from a detail page (h1.specs-phone-name-title or title element).
pub fn parse_phone_name(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    if let Ok(sel) = Selector::parse("h1.specs-phone-name-title") {
        if let Some(el) = doc.select(&sel).next() {
            let name = el.text().collect::<String>().trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    if let Ok(sel) = Selector::parse("title") {
        if let Some(el) = doc.select(&sel).next() {
            let title = el.text().collect::<String>();
            let name = title.split(" - ").next().unwrap_or("").trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

/// Extract brand (id, name) from the breadcrumb link on a detail page.
pub fn parse_phone_brand_link(html: &str) -> Option<(String, String)> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("a[href]").ok()?;
    for a in doc.select(&sel) {
        let href = a.value().attr("href").unwrap_or("");
        if href.contains("-phones-") && !href.starts_with("http") {
            let id = href.trim_end_matches(".php").to_string();
            if id.is_empty() {
                continue;
            }
            let name = a.text().collect::<String>().trim().to_string();
            if !name.is_empty() {
                return Some((id, name));
            }
        }
    }
    None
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

    pub const DETAIL_VARIANTS_HTML: &str = r#"
        <html><head><script>
        var SPEC_VERSIONS = [[
        ["t580", {
        "modelname": "Samsung Galaxy Tab A 10.1 Wi-Fi",
        "nettech": "No cellular connectivity",
        }],
        ["p850", {
        "modelname": "Samsung Galaxy Tab A 10.1 S Pen Wi-Fi",
        }],
        ["t585", {
        "modelname": "Samsung Galaxy Tab A 10.1 LTE",
        }],
        ]];
        </script></head><body>
        <div class="swiper-wrapper">
          <h2 class="tab active" data-version="*">ALL VERSIONS</h2>
          <h2 class="tab" data-version="t580">T580</h2>
          <h2 class="tab" data-version="p850">P580</h2>
          <h2 class="tab" data-version="t585">T585</h2>
        </div>
        <div id="specs-list"><table><tbody>
        <tr><th rowspan="1" scope="row">Network</th><td class="ttl"><a>Technology</a></td><td class="nfo">Wi-Fi 802.11 a/b/g/n/ac</td></tr>
        </tbody></table></div>
        </body></html>
    "#;

    pub const DETAIL_HTML: &str = r#"
        <html><body>
        <div id="specs-list">
        <table cellspacing="0">
        <tbody>
        <tr class="tr-hover"><th rowspan="1" scope="row">Network</th><td class="ttl"><a>Technology</a></td><td class="nfo">GSM / HSPA / LTE / 5G</td></tr>
        <tr class="tr-hover"><th rowspan="1" scope="row">Launch</th><td class="ttl"><a>Announced</a></td><td class="nfo">2024, January 17</td></tr>
        <tr class="tr-hover"><th rowspan="2" scope="row">Platform</th><td class="ttl"><a>OS</a></td><td class="nfo">Android 14, One UI 6.1</td></tr>
        <tr class="tr-hover"><td class="ttl"><a>Chipset</a></td><td class="nfo">Qualcomm SM8650-AC Snapdragon 8 Gen 3 for Galaxy (3 nm)</td></tr>
        <tr class="tr-hover"><th rowspan="1" scope="row">Memory</th><td class="ttl"><a>Internal</a></td><td class="nfo">128GB 12GB RAM, 256GB 12GB RAM</td></tr>
        <tr class="tr-hover"><th rowspan="1" scope="row">Battery</th><td class="ttl"><a>Type</a></td><td class="nfo">Li-Ion 4000 mAh, non-removable</td></tr>
        <tr class="tr-hover"><th rowspan="1" scope="row">Comms</th><td class="ttl"><a>NFC</a></td><td class="nfo">Yes</td></tr>
        <tr class="tr-hover"><th rowspan="1" scope="row">Display</th><td class="ttl"><a>Size</a></td><td class="nfo">6.2 inches, 94.0 cm2</td></tr>
        <tr class="tr-hover"><th rowspan="1" scope="row">Main Camera</th><td class="ttl"><a>Triple</a></td><td class="nfo">50 MP, f/1.8, 24mm (wide)</td></tr>
        </tbody>
        </table>
        </div>
        </body></html>
    "#;
}
