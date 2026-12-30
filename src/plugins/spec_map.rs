use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Deserialize, Clone, Debug)]
pub struct SpecRule {
    pub category: String,
    pub key: Option<String>,
    #[serde(default)]
    pub try_keys: Vec<String>,
    pub tag_prefix: String,
    pub mode: String,
    // contains_any
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub replace: Vec<Vec<String>>,
    // regex
    #[serde(default)]
    pub pattern: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub strip_chars: String,
    #[serde(default)]
    pub first_variant: bool,
    // first_words / keyword_split / keyword_prefix
    #[serde(default = "two")]
    pub n: usize,
    #[serde(default = "underscore")]
    pub sep: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    pub stop_at: Option<String>,
}

fn two() -> usize {
    2
}
fn underscore() -> String {
    "_".into()
}

#[derive(Deserialize, Debug, Default)]
pub struct SpecMap {
    #[serde(default)]
    pub rules: Vec<SpecRule>,
}

impl SpecMap {
    /// Load plugin-specific override from `{project}/{plugin_id}_spec_map.toml`, falling back to
    /// `default_toml` (typically `include_str!("spec_map.toml")` from the plugin directory).
    pub fn load(project_path: &Path, plugin_id: &str, default_toml: &str) -> Self {
        let path = project_path.join(format!("{plugin_id}_spec_map.toml"));
        if let Ok(s) = std::fs::read_to_string(&path) {
            if let Ok(m) = toml::from_str(&s) {
                return m;
            }
        }
        toml::from_str(default_toml).expect("embedded spec_map.toml is invalid")
    }
}

pub fn apply_rules(
    rules: &[SpecRule],
    specs: &HashMap<String, HashMap<String, String>>,
) -> Vec<String> {
    let mut tags = Vec::new();
    for rule in rules {
        let Some(cat) = specs.get(&rule.category) else {
            continue;
        };

        if rule.mode == "block" {
            for (k, v) in cat {
                let k_s = sanitize(k);
                let v_s = sanitize(v);
                if !k_s.is_empty() && !v_s.is_empty() {
                    tags.push(format!("{}::{}::{}", rule.tag_prefix, k_s, v_s));
                }
            }
            continue;
        }

        let value: &str = if !rule.try_keys.is_empty() {
            match rule
                .try_keys
                .iter()
                .find_map(|k| cat.get(k.as_str()))
                .map(String::as_str)
            {
                Some(v) => v,
                None => continue,
            }
        } else if let Some(key) = &rule.key {
            match cat.get(key.as_str()).map(String::as_str) {
                Some(v) => v,
                None => continue,
            }
        } else {
            match cat.values().next().map(String::as_str) {
                Some(v) => v,
                None => continue,
            }
        };

        if value.is_empty() {
            continue;
        }
        apply_extract(rule, value, &mut tags);
    }
    tags
}

fn apply_extract(rule: &SpecRule, value: &str, tags: &mut Vec<String>) {
    let prefix = &rule.tag_prefix;
    match rule.mode.as_str() {
        "contains_any" => {
            for v in &rule.values {
                if value.contains(v.as_str()) {
                    let mut token = v.clone();
                    for rep in &rule.replace {
                        if rep.len() >= 2 {
                            token = token.replace(&rep[0], &rep[1]);
                        }
                    }
                    tags.push(format!("{prefix}::{token}"));
                }
            }
        }
        "regex" => {
            let text = if rule.first_variant {
                value.split(',').next().unwrap_or(value)
            } else {
                value
            };
            if let Ok(re) = regex::Regex::new(&rule.pattern) {
                if let Some(cap) = re.captures(text) {
                    let mut m = cap[1].to_string();
                    for c in rule.strip_chars.chars() {
                        m = m.replace(c, "");
                    }
                    tags.push(format!("{prefix}::{m}{}", rule.suffix));
                }
            }
        }
        "first_words" => {
            let text = value
                .split(',')
                .next()
                .unwrap_or(value)
                .split('(')
                .next()
                .unwrap_or(value)
                .trim();
            let words: Vec<&str> = text.split_whitespace().take(rule.n).collect();
            let result = words.join(&rule.sep);
            if !result.is_empty() {
                tags.push(format!("{prefix}::{result}"));
            }
        }
        "keyword_prefix" => {
            for kw in &rule.keywords {
                if let Some(pos) = value.find(kw.as_str()) {
                    let part = &value[pos..];
                    let end = rule
                        .stop_at
                        .as_ref()
                        .and_then(|s| part.find(s.as_str()))
                        .unwrap_or(part.len());
                    let result = part[..end].trim().replace(' ', &rule.sep);
                    if !result.is_empty() {
                        tags.push(format!("{prefix}::{result}"));
                    }
                    break;
                }
            }
        }
        // Like keyword_prefix but splits brand and model: "Snapdragon 8 Gen 3" → prefix::Snapdragon::8_Gen_3
        "keyword_split" => {
            for kw in &rule.keywords {
                if let Some(pos) = value.find(kw.as_str()) {
                    let part = &value[pos..];
                    let end = rule
                        .stop_at
                        .as_ref()
                        .and_then(|s| part.find(s.as_str()))
                        .unwrap_or(part.len());
                    let full = part[..end].trim();
                    let mut split = full.splitn(2, ' ');
                    let brand = split.next().unwrap_or(full).trim();
                    let model = split.next().unwrap_or("").trim().replace(' ', &rule.sep);
                    if !brand.is_empty() {
                        if model.is_empty() {
                            tags.push(format!("{prefix}::{brand}"));
                        } else {
                            tags.push(format!("{prefix}::{brand}::{model}"));
                        }
                    }
                    break;
                }
            }
        }
        "bool_yes" => {
            if value.to_lowercase().contains("yes") {
                tags.push(format!("{prefix}::yes"));
            }
        }
        "leading_gb" => {
            let text = value.split(',').next().unwrap_or(value).trim();
            if let Ok(re) = regex::Regex::new(r"^(\d+)\s*GB") {
                if let Some(cap) = re.captures(text) {
                    let n = &cap[1];
                    let is_ram = text.starts_with(&format!("{n}GB RAM"))
                        || text.starts_with(&format!("{n} GB RAM"));
                    if !is_ram {
                        tags.push(format!("{prefix}::{n}GB"));
                    }
                }
            }
        }
        _ => {}
    }
}

pub fn sanitize(s: &str) -> String {
    let mut prev = '_';
    s.trim()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .filter(|&c| {
            let keep = c != '_' || prev != '_';
            prev = c;
            keep
        })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

const CATEGORY_ORDER: &[&str] = &[
    "Network",
    "Launch",
    "Body",
    "Display",
    "Platform",
    "Memory",
    "Main Camera",
    "Selfie camera",
    "Sound",
    "Comms",
    "Features",
    "Battery",
    "Misc",
];

pub fn specs_to_description(specs: &HashMap<String, HashMap<String, String>>, url: &str) -> String {
    use std::fmt::Write;
    let mut md = String::new();
    let mut done = std::collections::HashSet::new();
    for &cat in CATEGORY_ORDER {
        if let Some(kvs) = specs.get(cat) {
            write_cat(&mut md, cat, kvs);
            done.insert(cat);
        }
    }
    let mut rest: Vec<_> = specs
        .keys()
        .filter(|k| !done.contains(k.as_str()))
        .collect();
    rest.sort();
    for cat in rest {
        write_cat(&mut md, cat, &specs[cat]);
    }
    if !url.is_empty() {
        writeln!(md, "---\n[Info from GSMArena]({url})").ok();
    }
    md
}

fn write_cat(md: &mut String, cat: &str, kvs: &HashMap<String, String>) {
    use std::fmt::Write;
    writeln!(md, "### {cat}").ok();
    writeln!(md, "| Spec | Value |").ok();
    writeln!(md, "|------|-------|").ok();
    let mut keys: Vec<_> = kvs.keys().collect();
    keys.sort();
    for k in keys {
        writeln!(md, "| {} | {} |", k, kvs[k]).ok();
    }
    writeln!(md).ok();
}
