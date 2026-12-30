use chrono::{DateTime, Utc};
pub use egui;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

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

pub enum ImportKind {
    File,
    Url,
}

pub trait SourcePlugin: Send + Sync {
    fn name(&self) -> &str;
    fn plugin_id(&self) -> &str;
    fn description(&self) -> &str {
        ""
    }
    fn readme(&self) -> &str {
        ""
    }
    fn import_kind(&self) -> ImportKind {
        ImportKind::File
    }
    fn file_extensions(&self) -> &[&str] {
        &[]
    }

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
        if !state.contains_key(&key) {
            state.insert(key.clone(), String::new());
        }
        let input = state.get_mut(&key).unwrap();
        ui.label("URL:");
        ui.text_edit_singleline(input);
        let trigger = ui.button("Import").clicked();
        (trigger.then(|| input.clone()), false)
    }

    fn import_url(
        &self,
        _url: &str,
        _settings: &HashMap<String, String>,
    ) -> Result<Vec<ImportData>, String> {
        Err("url import not supported".into())
    }

    fn try_respawn(&self, _name: &str, _args: &str, _ctx: &PluginCtx) -> bool {
        false
    }

    /// Canvas decoration for events that belong to this plugin's source.
    /// Called per visible event row; return value is applied by the canvas.
    fn event_decorations(
        &self,
        _ev: &crate::model::EventDoc,
        _tags: &[crate::model::TagDoc],
        _now: DateTime<Utc>,
    ) -> Vec<EventDecoration> {
        vec![]
    }

    /// Optional override for how this event's circle looks.
    fn node_style(
        &self,
        _ev: &crate::model::EventDoc,
        _tags: &[crate::model::TagDoc],
        _now: chrono::DateTime<chrono::Utc>,
    ) -> Option<NodeStyle> {
        None
    }

    /// If true, `event_decorations`, `node_style`, and `event_thumbnail_url` are
    /// called for ALL visible events, not just events owned by this plugin's source.
    fn decorate_global(&self) -> bool {
        false
    }

    /// Return a thumbnail image URL for `ev` if this plugin has one, else None.
    /// `all_tags` is the full tag list; filter by `ev.info.tags` to find matches.
    /// Only called when `decorate_global()` returns true.
    fn event_thumbnail_url(
        &self,
        _ev: &crate::model::EventDoc,
        _all_tags: &[crate::model::TagDoc],
    ) -> Option<String> {
        None
    }
}

// ── Canvas decoration types ───────────────────────────────────────────────────

/// Decoration applied to an event's circle node in the canvas.
#[derive(Clone)]
pub enum EventDecoration {
    /// Draw a horizontal strikethrough line through the event circle.
    Strikethrough { color: egui::Color32 },
    /// Draw a ring (border) around the event circle.
    Ring { width: f32, color: egui::Color32 },
    /// Draw a small text/emoji overlay above the event circle.
    Icon {
        glyph: &'static str,
        color: egui::Color32,
    },
}

/// Override for the event circle's visual appearance.
#[derive(Clone)]
pub struct NodeStyle {
    /// Override fill color. None = use source color.
    pub fill: Option<egui::Color32>,
    /// Radius multiplier. 1.0 = default.
    pub radius_scale: f32,
}

impl Default for NodeStyle {
    fn default() -> Self {
        Self {
            fill: None,
            radius_scale: 1.0,
        }
    }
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
    /// Width of this plugin's reserved axis column.
    pub axis_w: f32,
    pub click: Option<egui::Pos2>,
}

/// Action returned from a ViewPlugin so the canvas can apply it.
pub enum ViewAction {
    /// Find or create tag at `tag_path` and toggle it on `event_id`.
    ToggleTag {
        event_id: uuid::Uuid,
        tag_path: String,
    },
    /// Remove tag at `tag_path` from `event_id` if present.
    RemoveTag {
        event_id: uuid::Uuid,
        tag_path: String,
    },
}

/// A plugin that injects UI elements into the timeline canvas per event row.
/// Separate from SourcePlugin — does not import data.
pub trait ViewPlugin: Send + Sync {
    fn name(&self) -> &str;
    /// Width of axis column needed in the left margin. 0 if this plugin adds no axis.
    fn axis_width(&self, _filter: &crate::model::FilterState) -> f32 {
        0.0
    }
    /// Draw per-event-row UI elements. Return an action to apply, or None.
    fn draw_row(&self, painter: &egui::Painter, ctx: ViewDrawCtx) -> Option<ViewAction>;
}
