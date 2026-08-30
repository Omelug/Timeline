use crate::plugin::*;
use std::collections::HashMap;

pub struct GsmarenaPlugin;

const NODE_SCRIPT: &str = r#"
const g = require('.');
async function run() {
    const q = process.env.GSMA_QUERY.toLowerCase();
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

const REPO_URL: &str = "https://github.com/nordmarin/gsmarena-api";

fn ensure_tool() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let ex_tools = exe.parent().ok_or("no exe parent")?.join("ex_tools");
    let tool = ex_tools.join("gsmarena-api");

    if !tool.is_dir() {
        std::fs::create_dir_all(&ex_tools).map_err(|e| format!("mkdir ex_tools: {e}"))?;
        let status = std::process::Command::new("git")
            .args(["clone", "--depth=1", REPO_URL])
            .current_dir(&ex_tools)
            .status()
            .map_err(|e| format!("git not found: {e}"))?;
        if !status.success() {
            return Err(format!("git clone failed — check network or clone manually:\n  git clone {REPO_URL} {:?}", tool));
        }
    }

    if !tool.join("node_modules").is_dir() {
        let status = std::process::Command::new("npm")
            .arg("install")
            .current_dir(&tool)
            .status()
            .map_err(|e| format!("npm not found: {e}"))?;
        if !status.success() {
            return Err("npm install failed".into());
        }
    }

    Ok(tool)
}

impl SourcePlugin for GsmarenaPlugin {
    fn name(&self) -> &str { "GSMArena" }
    fn plugin_id(&self) -> &str { "gsmarena_api" }
    fn description(&self) -> &str { "Import phone models from GSMArena by brand name" }
    fn readme(&self) -> &str { include_str!("README.md") }
    fn import_kind(&self) -> ImportKind { ImportKind::Url }

    fn render_url_ui(&self, ui: &mut egui::Ui, state: &mut HashMap<String, String>) -> (Option<String>, bool) {
        let input = state.entry("gsmarena_api::_brand".to_string()).or_default();
        ui.label("Brand name (e.g. Apple, Samsung):");
        ui.text_edit_singleline(input);
        let trigger = ui.button("Import").clicked();
        (trigger.then(|| input.clone()), false)
    }

    fn import_url(&self, brand_query: &str, _settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        let brand_query = brand_query.trim();
        if brand_query.is_empty() {
            return Err("Enter a brand name (e.g. \"Apple\", \"Samsung\")".into());
        }

        let tool = ensure_tool()?;

        let out = std::process::Command::new("node")
            .arg("-e").arg(NODE_SCRIPT)
            .env("GSMA_QUERY", brand_query)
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

const MONTHS: &[(&str, u32)] = &[
    ("Jan",1),("Feb",2),("Mar",3),("Apr",4),("May",5),("Jun",6),
    ("Jul",7),("Aug",8),("Sep",9),("Oct",10),("Nov",11),("Dec",12),
];

fn parse_announced(desc: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let pos = desc.find("Announced").or_else(|| desc.find("announced"))?;
    let after = &desc[pos + "Announced".len()..];
    let window = &after[..after.len().min(40)];

    // Find earliest month abbreviation in the window, use it as month
    let (month, year_search) = MONTHS.iter()
        .filter_map(|&(name, n)| window.find(name).map(|p| (p, n)))
        .min_by_key(|&(p, _)| p)
        .map(|(p, n)| (n, &after[p..]))
        .unwrap_or((1, after));

    let year_str: String = year_search.chars().filter(|c| c.is_ascii_digit()).take(4).collect();
    let year: i32 = year_str.parse().ok()?;

    chrono::NaiveDate::from_ymd_opt(year, month, 1)?
        .and_hms_opt(0, 0, 0)?
        .and_local_timezone(chrono::Utc).single()
}
