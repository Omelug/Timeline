use crate::plugin::*;
use std::path::Path;

pub struct TxtPlugin;

impl SourcePlugin for TxtPlugin {
    fn name(&self) -> &str {
        "Text timestamps"
    }
    fn plugin_id(&self) -> &str {
        "txt_source"
    }
    fn description(&self) -> &str {
        "Import events and connections from a text file with timestamps"
    }
    fn readme(&self) -> &str {
        include_str!("README.md")
    }
    fn file_extensions(&self) -> &[&str] {
        &["txt"]
    }

    fn import(&self, path: &Path) -> Result<ImportData, String> {
        let content = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut lines = content.lines();

        let header = lines.next().ok_or("file is empty")?;
        let header = header.trim();
        if !header.starts_with("Source:") {
            return Err("first line must be: Source: <name>, <id>".into());
        }
        let rest = header["Source:".len()..].trim();
        let (source_name, source_id) = rest
            .split_once(',')
            .map(|(n, i)| (n.trim().to_string(), i.trim().to_string()))
            .ok_or("Source line must be: Source: <name>, <id>")?;

        let mut events = Vec::new();
        let mut connections = Vec::new();

        for line in lines {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("Event:") {
                let parts: Vec<&str> = rest.splitn(3, '\t').collect();
                let name = parts.first().copied().unwrap_or("").trim().to_string();
                if name.is_empty() {
                    continue;
                }
                let time = parts.get(1).and_then(|t| parse_time(t.trim()));
                let tags = parse_tags(parts.get(2).copied().unwrap_or(""));
                events.push(EventImport {
                    name,
                    time,
                    tags,
                    description: String::new(),
                });
            } else if let Some(rest) = line.strip_prefix("Conn:") {
                let parts: Vec<&str> = rest.splitn(3, '\t').collect();
                let name = parts.first().copied().unwrap_or("").trim().to_string();
                if name.is_empty() {
                    continue;
                }
                let tags = parse_tags(parts.get(2).copied().unwrap_or(""));
                connections.push(ConnectionImport {
                    name,
                    tags,
                    event_names: vec![],
                });
            }
        }

        Ok(ImportData {
            source_name,
            source_id,
            events,
            connections,
        })
    }
}

fn parse_time(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    if s.is_empty() {
        return None;
    }
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
        .ok()
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .ok()
                .and_then(|d| d.and_hms_opt(0, 0, 0))
        })
        .map(|ndt| ndt.and_utc())
}

fn parse_tags(s: &str) -> Vec<String> {
    s.split(',')
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}
