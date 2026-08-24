use crate::plugin::*;
use std::collections::HashMap;

pub struct GsmarenaPlugin;

const NODE_SCRIPT: &str = r#"
const g = require('.');
async function run() {
    const q = process.argv[2].toLowerCase();
    const brands = await g.catalog.getBrands();
    const matches = brands.filter(b => b.name.toLowerCase().includes(q) || b.id.toLowerCase().includes(q));
    if (matches.length === 0) { console.log(JSON.stringify([])); return; }
    const results = [];
    for (const b of matches) {
        const devices = await g.catalog.getBrand(b.id);
        results.push({ brand: b, devices: devices || [] });
    }
    console.log(JSON.stringify(results));
}
run().catch(e => { process.stderr.write(e.message + '\n'); process.exit(1); });
"#;

fn tool_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let tool = dir.join("ex_tools/gsmarena-api");
    if tool.is_dir() { Some(tool) } else { None }
}

impl SourcePlugin for GsmarenaPlugin {
    fn name(&self) -> &str { "GSMArena" }
    fn plugin_id(&self) -> &str { "gsmarena_api" }
    fn description(&self) -> &str { "Import phone models from GSMArena by brand name" }
    fn readme(&self) -> &str { include_str!("../../plugins/gsmarena_api/README.md") }
    fn import_kind(&self) -> ImportKind { ImportKind::Url }
    fn url_input_label(&self) -> &str { "Brand name" }

    fn import_url(&self, brand_query: &str, _settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        let brand_query = brand_query.trim();
        if brand_query.is_empty() {
            return Err("Enter a brand name (e.g. \"Apple\", \"Samsung\")".into());
        }

        let tool = tool_dir().ok_or_else(|| {
            "gsmarena-api not found — clone https://github.com/nordmarin/gsmarena-api \
             into ex_tools/gsmarena-api/ next to the Timeline binary, then run `npm install` there".to_string()
        })?;

        let out = std::process::Command::new("node")
            .arg("-e").arg(NODE_SCRIPT)
            .arg("--").arg(brand_query)
            .current_dir(&tool)
            .output()
            .map_err(|e| format!("node not found: {e}"))?;

        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr);
            return Err(format!("gsmarena-api error: {msg}"));
        }

        let json: serde_json::Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| format!("JSON parse error: {e}"))?;

        let results = json.as_array().ok_or("unexpected response")?;
        if results.is_empty() {
            return Err(format!("No brands matched \"{brand_query}\""));
        }

        Ok(results.iter().filter_map(|entry| {
            let brand_name = entry["brand"]["name"].as_str()?.to_string();
            let brand_id   = entry["brand"]["id"].as_str()?.to_string();
            let devices    = entry["devices"].as_array()?;

            let events = devices.iter().filter_map(|d| {
                let name = d["name"].as_str()?.to_string();
                let desc = d["description"].as_str().unwrap_or("").to_string();
                // ponytail: announced date is buried in detailSpec; skipping per-device fetch
                let time = parse_announced(&desc);
                Some(EventImport {
                    name: format!("{brand_name} {name}"),
                    time,
                    tags: vec![format!("gsmarena::{}", brand_id)],
                })
            }).collect();

            Some(ImportData {
                source_name: brand_name,
                source_id: format!("gsmarena::{brand_id}"),
                events,
                connections: vec![],
            })
        }).collect())
    }
}

// GSMArena description snippets sometimes contain "Announced YYYY" or "Sep 2021"
fn parse_announced(desc: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    // look for 4-digit year
    let year_pos = desc.find("Announced").or_else(|| desc.find("announced"))?;
    let after = &desc[year_pos..];
    let year_str: String = after.chars().filter(|c| c.is_ascii_digit()).take(4).collect();
    let year: i32 = year_str.parse().ok()?;
    chrono::NaiveDate::from_ymd_opt(year, 1, 1)?
        .and_hms_opt(0, 0, 0)?
        .and_local_timezone(chrono::Utc).single()
}
