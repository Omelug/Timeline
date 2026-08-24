use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::path::Path;

pub struct EventImport {
    pub name: String,
    pub time: Option<DateTime<Utc>>,
    pub tags: Vec<String>,
}

pub struct ConnectionImport {
    pub name: String,
    pub tags: Vec<String>,
    pub event_names: Vec<String>, // names of events to link (matched after import)
}

pub struct ImportData {
    pub source_name: String,
    pub source_id: String,
    pub events: Vec<EventImport>,
    pub connections: Vec<ConnectionImport>,
}

pub enum ImportKind { File, Url }

pub trait SourcePlugin: Send + Sync {
    fn name(&self) -> &str;
    fn plugin_id(&self) -> &str;
    fn description(&self) -> &str { "" }
    fn readme(&self) -> &str { "" }
    fn import_kind(&self) -> ImportKind { ImportKind::File }
    fn file_extensions(&self) -> &[&str] { &[] }
    // (settings_key, display_label) pairs shown as inputs in the sources panel
    fn url_config_keys(&self) -> &[(&str, &str)] { &[] }
    fn url_input_label(&self) -> &str { "URL" }
    fn import(&self, _path: &Path) -> Result<ImportData, String> {
        Err("file import not supported".into())
    }
    // Returns one ImportData per source (e.g. one per YouTube channel)
    fn import_url(&self, _url: &str, _settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        Err("url import not supported".into())
    }
}
