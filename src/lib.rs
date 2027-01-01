pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod db;
pub mod filter;
pub mod keybinds;
pub mod model;
pub mod profiler;
pub mod snapshot;
pub mod sort;
pub mod store;

#[cfg(not(target_arch = "wasm32"))]
pub mod plugins;
#[cfg(target_arch = "wasm32")]
pub mod github;
#[cfg(not(target_arch = "wasm32"))]
pub mod github_native;
#[cfg(not(target_arch = "wasm32"))]
pub use github_native as github;
#[cfg(target_arch = "wasm32")]
pub mod web;
#[cfg(not(target_arch = "wasm32"))]
pub mod web_entry;

// Re-exported from src/plugins/ — keeps all existing crate::plugin / crate::proxy / crate::workers paths working.
#[cfg(not(target_arch = "wasm32"))]
pub use plugins::plugin;
#[cfg(not(target_arch = "wasm32"))]
pub use plugins::proxy;
#[cfg(not(target_arch = "wasm32"))]
pub use plugins::workers;

// ponytail: wasm32 stubs so canvas.rs compiles; real impl lives in plugins::plugin (non-wasm only)
#[cfg(target_arch = "wasm32")]
pub mod plugin {
    pub struct NodeStyle {
        pub fill: Option<egui::Color32>,
        pub radius_scale: f32,
    }
    pub enum ViewAction {
        ToggleTag { event_id: uuid::Uuid, tag_path: String },
        RemoveTag { event_id: uuid::Uuid, tag_path: String },
    }
    pub struct ViewDrawCtx<'a> {
        pub ev: &'a crate::model::EventDoc,
        pub tags: &'a [crate::model::TagDoc],
        pub node_pos: egui::Pos2,
        pub node_r: f32,
        pub axis_x: f32,
        pub axis_w: f32,
        pub click: Option<egui::Pos2>,
    }
    pub trait ViewPlugin: Send + Sync {
        fn name(&self) -> &str;
        fn axis_width(&self, _filter: &crate::model::FilterState) -> f32 {
            0.0
        }
        fn draw_row(&self, painter: &egui::Painter, ctx: ViewDrawCtx) -> Option<ViewAction>;
    }
    pub trait SourcePlugin: Send + Sync {}
}

#[cfg(target_arch = "wasm32")]
pub mod plugins {
    pub fn all_view_plugins() -> Vec<Box<dyn super::plugin::ViewPlugin>> {
        vec![]
    }
}
