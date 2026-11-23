# Architecture

Desktop GUI app: **eframe/egui** frontend, **BonsaiDB** embedded database.

## Module layout

```
src/
├── main.rs            — entry point, runs eframe
├── plugin.rs          — SourcePlugin trait + import data types
├── model.rs           — document types (EventDoc, ConnectionDoc, TagDoc, SourceDoc, …)
├── db.rs              — BonsaiDB schema, open()
├── sort.rs            — Kahn topological sort over before/after DAG
├── filter.rs          — tag_matches(), event_visible(), connection_visible()
├── keybinds.rs        — keybind config + matching
└── app/
    ├── mod.rs         — App struct, action methods (create/delete/undo/redo), App::open()
    ├── canvas.rs      — timeline canvas (custom egui Painter)
    ├── navbar.rs      — left panel: unplaced events + conflicts
    ├── right_panel.rs — right panel: markdown editor for selected item
    ├── top_bar.rs     — filter bar + view controls
    ├── sources_panel.rs — sources list + plugin import UI
    ├── tags.rs        — tag management
    ├── connections.rs — connection type management
    ├── settings.rs    — settings dialog
    ├── scenarios.rs   — scenario/test data helpers
    ├── test_panel.rs  — in-app test runner panel
    └── tests.rs       — integration tests (logic layer)

plugins/               — plugin source lives here, included via src/plugins/mod.rs
├── txt_source/mod.rs
├── yt_comments/mod.rs
└── gsmarena_api/mod.rs
```

## Data model

`InfoPart` (embedded, not a collection) holds `id: Uuid`, `name`, `tags: HashSet<Uuid>`, `description` (markdown). Both `EventDoc` and `ConnectionDoc` embed it.

**Time ordering** — `EventDoc.before` = IDs of events this must precede; `EventDoc.after` = IDs that must precede this. `sort.rs` builds a DAG and runs Kahn's algorithm. Cycles → `conflict_ids` (shown in navbar, not canvas). Events with no edges are also unplaced.

**Tag query syntax** — `"colors::red"` = exact path; `"colors::"` = any tag prefixed with `colors`; `"colors::(red|blue)"` = scoped alternatives; `"red|blue"` = match last segment against alternatives.

**Connection types** — stored as `ConnectionTypeDoc` documents. Three defaults seeded on first run: "relates to", "causes", "concurrent with".

**Sources** — `SourceDoc` stores `last_synced` and `default_folder`. A "Local" source is created automatically on first run. Additional sources come from plugins.

## BonsaiDB notes

All collections use default `u64` primary keys. Cross-references use `Uuid` stored as document fields — no secondary index, lookups scan in memory (fine for personal use). `all().query()` returns `Vec<CollectionDocument<T>>`; access data via `.contents`.

## UI layout

```
[Top bar: Tag / Name / Desc filters | Events☑ Connections☑ | Views… | + Event | + Connection]
┌──────────────┬────────────────────────────┬──────────────────┐
│ Left navbar  │  Timeline canvas           │ Description panel│
│ (unplaced +  │  (custom egui Painter,     │ (markdown via    │
│  conflicts)  │   git-tree style)          │  egui_commonmark)│
└──────────────┴────────────────────────────┴──────────────────┘
```

Click a node in the canvas or navbar → `app.selected` → right panel renders markdown.
