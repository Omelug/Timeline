use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
pub use egui;

use crate::workers::WorkerRegistry;

pub type ImportQueue = Arc<Mutex<Vec<(String, ImportData)>>>;

pub struct PluginCtx<'a> {
    pub workers: &'a WorkerRegistry,
    pub project_path: &'a Path,
    pub import_queue: &'a ImportQueue,
}

pub struct EventImport {
    pub name: String,
    pub time: Option<DateTime<Utc>>,
    pub tags: Vec<String>,
    pub description: String,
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

    /// Draw the plugin's URL-mode input UI. Called every egui frame.
    /// Use `ctx.workers.spawn(...)` to start background work.
    /// Use `ctx.import_queue` to enqueue ImportData for processing on the main thread.
    /// Returns `(Option<query>, save_settings)`:
    ///   - `Some(query)` triggers a blocking `import_url` call (for simple plugins)
    ///   - `save_settings = true` persists plugin_settings to disk
    fn render_url_ui(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        _ctx: &PluginCtx,
    ) -> (Option<String>, bool) {
        let input = state.entry(format!("{}::_url", self.plugin_id())).or_default();
        ui.label("URL:");
        ui.text_edit_singleline(input);
        let trigger = ui.button("Import").clicked();
        (trigger.then(|| input.clone()), false)
    }

    /// Returns one ImportData per source. Called when render_url_ui returns Some(query).
    fn import_url(&self, _url: &str, _settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        Err("url import not supported".into())
    }

    /// Re-spawn a worker from persisted args (called on startup if restart_workers_on_startup is set).
    fn try_respawn(&self, _name: &str, _args: &str, _ctx: &PluginCtx) -> bool { false }
}
