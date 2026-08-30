use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::path::Path;
pub use egui;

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
    fn import(&self, _path: &Path) -> Result<ImportData, String> {
        Err("file import not supported".into())
    }
    /// Draw the plugin's URL-mode input UI. Called every frame.
    /// Returns `(query, save_settings)`: query is Some when the user triggers import.
    /// `state` is a persistent HashMap shared with the app (keyed by plugin-owned strings).
    fn render_url_ui(&self, ui: &mut egui::Ui, state: &mut HashMap<String, String>) -> (Option<String>, bool) {
        let input = state.entry(format!("{}::_url", self.plugin_id())).or_default();
        ui.label("URL:");
        ui.text_edit_singleline(input);
        let trigger = ui.button("Import").clicked();
        (trigger.then(|| input.clone()), false)
    }
    /// Returns one ImportData per source (e.g. one per YouTube channel).
    fn import_url(&self, _url: &str, _settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        Err("url import not supported".into())
    }
}
