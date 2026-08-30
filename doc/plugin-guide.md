# Plugin Guide

Plugins import data from external sources into the timeline.

## How plugins work

Each plugin implements `SourcePlugin` (defined in `src/plugin.rs`). The app calls `plugins::all()` (`src/plugins/mod.rs`) to get the list of active plugins. Plugin source lives in `plugins/<name>/mod.rs` and is included via `#[path]` in `src/plugins/mod.rs`.

Import produces `ImportData`: a source name/id + a list of events + optional connections. The app upserts them into BonsaiDB.

## Adding a plugin

**1. Create the plugin directory and file:**

```
plugins/my_plugin/mod.rs
plugins/my_plugin/README.md   ← shown in the Sources panel UI
```

**2. Implement `SourcePlugin` in `mod.rs`:**

```rust
use crate::plugin::*;
use std::collections::HashMap;

pub struct MyPlugin;

impl SourcePlugin for MyPlugin {
    fn name(&self) -> &str { "My Plugin" }
    fn plugin_id(&self) -> &str { "my_plugin" }        // unique, stable
    fn description(&self) -> &str { "One-line description" }
    fn readme(&self) -> &str { include_str!("README.md") }
    fn import_kind(&self) -> ImportKind { ImportKind::Url } // or File

    // --- For File plugins ---
    fn file_extensions(&self) -> &[&str] { &["json"] }
    fn import(&self, path: &std::path::Path) -> Result<ImportData, String> {
        // parse file, return ImportData
        todo!()
    }

    // --- For Url plugins ---
    // Draw your own input UI. Called every egui frame.
    // Return Some(query) when the user clicks Import, None otherwise.
    // Use `state` (keyed by your own strings) to persist input values across frames.
    fn render_url_ui(&self, ui: &mut egui::Ui, state: &mut HashMap<String, String>) -> (Option<String>, bool) {
        let input = state.entry("my_plugin::_query".to_string()).or_default();
        ui.label("Query:");
        ui.text_edit_singleline(input);
        // second bool = true when plugin settings should be persisted (e.g. API key lost focus)
        let trigger = ui.button("Import").clicked();
        (trigger.then(|| input.clone()), false)
    }

    fn import_url(&self, query: &str, settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        // fetch data for `query`, return one ImportData per logical source
        todo!()
    }
}
```

**3. Register in `src/plugins/mod.rs`:**

```rust
#[path = "../../plugins/my_plugin/mod.rs"]
pub mod my_plugin;

pub fn all() -> Vec<Box<dyn SourcePlugin>> {
    vec![
        // existing plugins ...
        Box::new(my_plugin::MyPlugin),
    ]
}
```

That's it. The Sources panel picks it up automatically.

## ImportData reference

```rust
pub struct ImportData {
    pub source_name: String,       // human-readable name shown in the UI
    pub source_id: String,         // stable external ID (e.g. "yt_author::UC123")
    pub events: Vec<EventImport>,
    pub connections: Vec<ConnectionImport>,
}

pub struct EventImport {
    pub name: String,
    pub time: Option<DateTime<Utc>>,
    pub tags: Vec<String>,         // tag paths, e.g. "youtube::video_id"
}

pub struct ConnectionImport {
    pub name: String,
    pub tags: Vec<String>,
    pub event_names: Vec<String>,  // matched against EventImport::name after import
}
```

Events and connections are upserted by `(source_id, name)` — re-importing updates existing records rather than duplicating them.
