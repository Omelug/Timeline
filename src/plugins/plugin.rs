use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
pub use egui;

use super::workers::WorkerRegistry;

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
    pub event_names: Vec<String>,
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
    fn render_url_ui(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        _ctx: &PluginCtx,
    ) -> (Option<String>, bool) {
        let key = [self.plugin_id(), "::_url"].concat();
        if !state.contains_key(&key) { state.insert(key.clone(), String::new()); }
        let input = state.get_mut(&key).unwrap();
        ui.label("URL:");
        ui.text_edit_singleline(input);
        let trigger = ui.button("Import").clicked();
        (trigger.then(|| input.clone()), false)
    }

    fn import_url(&self, _url: &str, _settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        Err("url import not supported".into())
    }

    fn try_respawn(&self, _name: &str, _args: &str, _ctx: &PluginCtx) -> bool { false }

    /// Canvas decoration for events that belong to this plugin's source.
    /// Called per visible event row; return value is applied by the canvas.
    fn event_decorations(
        &self,
        _ev: &crate::model::EventDoc,
        _tags: &[crate::model::TagDoc],
        _now: DateTime<Utc>,
    ) -> Vec<EventDecoration> { vec![] }
}

// ── Canvas decoration types ───────────────────────────────────────────────────

/// Decoration applied to an event's circle node in the canvas.
#[derive(Clone)]
pub enum EventDecoration {
    /// Draw a horizontal strikethrough line through the event circle.
    Strikethrough { color: egui::Color32 },
}

// ── View plugin (canvas UI injection) ────────────────────────────────────────

/// Context passed to ViewPlugin::draw_row for each visible event row.
pub struct ViewDrawCtx<'a> {
    pub ev: &'a crate::model::EventDoc,
    pub tags: &'a [crate::model::TagDoc],
    pub node_pos: egui::Pos2,
    pub node_r: f32,
    /// Left edge of this plugin's reserved axis column.
    pub axis_x: f32,
    pub click: Option<egui::Pos2>,
}

/// Action returned from a ViewPlugin so the canvas can apply it.
pub enum ViewAction {
    /// Find or create tag at `tag_path` and toggle it on `event_id`.
    ToggleTag { event_id: uuid::Uuid, tag_path: String },
    /// Remove tag at `tag_path` from `event_id` if present.
    RemoveTag { event_id: uuid::Uuid, tag_path: String },
}

/// A plugin that injects UI elements into the timeline canvas per event row.
/// Separate from SourcePlugin — does not import data.
pub trait ViewPlugin: Send + Sync {
    fn name(&self) -> &str;
    /// Width of axis column needed in the left margin. 0 if this plugin adds no axis.
    fn axis_width(&self, _filter: &crate::model::FilterState) -> f32 { 0.0 }
    /// Draw per-event-row UI elements. Return an action to apply, or None.
    fn draw_row(&self, painter: &egui::Painter, ctx: ViewDrawCtx) -> Option<ViewAction>;
}
