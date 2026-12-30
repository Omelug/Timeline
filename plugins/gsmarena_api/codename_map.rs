use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static MAP: Mutex<Option<(PathBuf, HashMap<String, (String, String)>)>> = Mutex::new(None);

/// Returns (code, code_alias) for a device model number within a project.
/// Loads `{project_path}/plugins/gsmarena_api/mobile_models_csv/models.csv` on first call; returns None if missing.
pub fn lookup(project_path: &Path, model: &str) -> Option<(String, String)> {
    let mut guard = MAP.lock().unwrap();
    if guard
        .as_ref()
        .map(|(p, _)| p != project_path)
        .unwrap_or(true)
    {
        let csv = project_path.join("plugins/gsmarena_api/mobile_models_csv/models.csv");
        *guard = Some((project_path.to_path_buf(), load_map(&csv)));
    }
    guard
        .as_ref()
        .unwrap()
        .1
        .get(&model.to_ascii_uppercase())
        .cloned()
}

pub fn invalidate() {
    *MAP.lock().unwrap() = None;
}

fn load_map(csv: &Path) -> HashMap<String, (String, String)> {
    let data = match std::fs::read_to_string(csv) {
        Ok(s) => s,
        Err(_) => return HashMap::new(),
    };
    let mut map = HashMap::new();
    for line in data.lines().skip(1) {
        let cols = split_csv_row(line);
        if cols.len() < 6 {
            continue;
        }
        let model = cols[0].trim().to_ascii_uppercase();
        if model.is_empty() {
            continue;
        }
        let code = cols[4].trim().trim_matches('"').to_string();
        let alias = cols[5].trim().trim_matches('"').to_string();
        map.insert(model, (code, alias));
    }
    map
}

// ponytail: minimal CSV parser — handles quoted fields like "iPhone1,1"
fn split_csv_row(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_quote = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            ',' if !in_quote => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}
