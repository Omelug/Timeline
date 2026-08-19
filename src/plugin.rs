use chrono::{DateTime, Utc};
use std::path::Path;

pub struct EventImport {
    pub name: String,
    pub time: Option<DateTime<Utc>>,
    pub tags: Vec<String>,
}

pub struct ConnectionImport {
    pub name: String,
    pub tags: Vec<String>,
}

pub struct ImportData {
    pub source_name: String,
    pub source_id: String,
    pub events: Vec<EventImport>,
    pub connections: Vec<ConnectionImport>,
}

pub trait SourcePlugin: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str { "" }
    fn readme(&self) -> &str { "" }
    fn file_extensions(&self) -> &[&str];
    fn import(&self, path: &Path) -> Result<ImportData, String>;
}
