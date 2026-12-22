# Architecture

Timeline is a desktop GUI application built with **eframe/egui 0.29** and an embedded
**BonsaiDB 0.5** database. The crate is a library (`src/lib.rs`) shared by the native
binary (`src/main.rs`), the `timeline-export` snapshot exporter, and the WASM web
build (see [web-export.md](web-export.md)). Optional import plugins are compiled into
the native binary from `plugins/`.

## Entry point and crate modules

`src/main.rs` delegates to `web_entry::run()`, which starts `eframe::run_native` with
`app::App::new`. The default window is 1280×720 and titled `Timeline` (the title is
updated every frame with the current project path). The web build uses `src/web.rs`
(`#[wasm_bindgen(start)]`) and a generated `target/index.html` via Trunk. Native-only modules are gated
with `cfg(not(target_arch = "wasm32"))`.

```
src/
├── lib.rs             library crate modules + cfg-gated re-exports
├── main.rs            native binary entry point -> web_entry::run()
├── web_entry.rs       native eframe::run_native setup
├── web.rs             WASM entry: fetch data.json + WebRunner + App::from_snapshot
├── bin/export.rs      timeline-export CLI: BonsaiDB project -> ProjectSnapshot JSON
├── snapshot.rs        portable ProjectSnapshot JSON format
├── store.rs           Store trait, native BonsaiStore, web/test MemoryStore
├── model.rs           document types, InfoPart, FilterState (Collection derive native-only)
├── db.rs              TimelineSchema + open_at(path) (native-only)
├── sort.rs            Kahn topological sort over before/after edges
├── filter.rs          event_visible / connection_visible + regex matching
├── keybinds.rs        Keybind / KeybindsConfig + egui key mapping
├── profiler.rs        rolling per-section frame profiler + JSON dump (no-op dump on wasm)
├── plugins/           (native-only)
│   ├── mod.rs         plugin registration (include via #[path] from plugins/)
│   ├── plugin.rs      SourcePlugin trait, PluginCtx, ImportData/EventImport/ConnectionImport
│   ├── workers.rs     background worker registry + commands/logs
│   ├── proxy.rs       global proxy pool, SQLite persistence, proxy list fetching
│   └── spec_map.rs    GSMArena spec → tag rule engine
└── app/
    ├── mod.rs         App struct, persistence, CRUD/undo actions, update loop, profiler window
    ├── canvas.rs      timeline canvas rendering + timeline cache rebuild
    ├── graph_layout.rs compact git-tree style lane/column assignment
    ├── navbar.rs      left sidebar: filters, sources, events, connections
    ├── right_panel.rs add/edit forms, multi-select/views, markdown preview
    ├── top_bar.rs     project chooser, tab bar, Views toggle, settings button
    ├── tags.rs        tag management tab
    ├── connections.rs connection-type management tab
    ├── sources_panel.rs sources management tab
    ├── plugins_panel.rs Plugins + Proxy tabs
    ├── workers_panel.rs worker status/logs tab
    ├── settings.rs    keybind editor + startup-worker option
    └── tests/         headless integration tests, scenarios, right-panel tests
```

## `App` state (`src/app/mod.rs`)

`App` owns a `Box<dyn Store>` (native `BonsaiStore` around BonsaiDB, web/test
`MemoryStore` around `ProjectSnapshot`) plus in-memory mirrors of every collection
(`events`, `connections`, `tags`, `sources`, `conn_types`, `saved_views`) that are
reloaded from the store by `reload()`. Cross-references are UUIDs stored inside documents.

Key state groups:

- **Project data**: `store`, `project_path`, `local_source_id`.
- **Derived ordering**: `ordered_ids`, `conflict_ids` from `sort_events(&events)` on
  reload. (The canvas currently uses its own chronological sort and only consumes
  `conflict_ids`; see [ui.md](ui.md#timeline-canvas).)
- **Filtering/views**: `filter: FilterState`, `prev_filter`, `active_view_id`,
  `tag_query_draft` / `desc_query_draft` with debounce timestamps, `view_save_dirty_since`.
- **Selection**: `selected: Option<Selected>`, `extra_selected: HashSet<Selected>`,
  `last_selected`, plus `PanelSel` for Tags/Connection Types panels.
- **Editing buffers**: `edit_name`, `edit_desc`, date/time fields, search strings and
  suggestion cursors for event/connection pickers, tag/source/connection-type edit
  fields, add-event/add-connection/add-source drafts.
- **Persistence/config**: `keybinds`, `app_settings`, `plugin_settings`,
  `proxy_*` caches, `proxies`/workers.
- **UI state**: `active_tab`, `show_views`, `show_settings`, `show_profiler`,
  `show_test_panel`, `right_panel_width`, description search state, `scroll_to_event`.
- **Caches**: `timeline_cache_*`, `navbar_cache_*`, `tags_cache_*`, each keyed by a
  version (`data_version` incremented by `reload`) and/or the `FilterState` snapshot.
- **Undo/redo**: `undo_stack`, `redo_stack` (max `MAX_UNDO = 100`).
- **Background work**: `workers: WorkerRegistry`, `import_queue: ImportQueue`
  (`Arc<Mutex<Vec<(String, ImportData)>>>`).

### Startup and project opening

`App::open(path)`:

1. Creates the project directory and opens BonsaiDB via `db::open_at`.
2. Ensures a `SourceDoc` named `"Local"` exists (`ensure_local_source`).
3. Seeds three connection types (`relates to`, `causes`, `concurrent with`) only if
   the connection-types collection is empty (`ensure_default_conn_type`).
4. Loads `proxy.sqlite` (`proxy::load`), `keybinds.json`, `plugin_settings.json`,
   `app_settings.json`.
5. Creates a `Profiler` writing to `$TIMELINE_DEBUG_DIR/profiler/profile_latest.json`
   or `<project>/ai_dev/debug/profiler/profile_latest.json`.
6. Calls `reload()`.
7. If `app_settings.restart_workers_on_startup` is true, restores workers from
   `active_workers.json` via each plugin's `try_respawn` with `start_paused(true)`.

`App::from_snapshot(snapshot)` (web/tests) builds a `MemoryStore`, ensures a `"Local"`
source and default connection types, and reloads. Edits are in-memory only.

`App::new` opens `default_project_path()`: `/data/default` if that directory can be
created, otherwise `$HOME/timeline_data`, otherwise `./timeline_data`.
`TIMELINE_TEST_PANEL` and `TIMELINE_TEST_SCENARIOS` can open the app directly into
the in-app scenario runner (see [testing.md](testing.md)).

`open_project(path)` switches the active DB/project, resets editing/selection state,
reloads plugin/app settings and proxy data, and reloads collections.

### Frame loop (`eframe::App::update`)

Each frame:

1. Profiler starts a frame.
2. `workers.poll()` drains worker status/log updates.
3. Proxy auto-fetch check runs (`proxy::check_auto_fetch`; `save_if_dirty` is a no-op
   because proxy writes go through a background channel).
4. Drains `import_queue`; each `(plugin_id, ImportData)` runs
   `import_from_plugin(...)`, then `reload()` once if anything arrived.
5. Requests repaint every 200 ms while any worker is running or 2 s if only paused.
6. Handles global shortcuts: undo/redo from keybinds, Ctrl+A select all visible
   (when no text field focused), Delete multi-selection, test panel shortcut, F12
   profiler window.
7. Updates viewport title, commits debounced tag/description queries after 400 ms, auto-saves the
   active saved view after 1 s of filter inactivity.
8. Draws top bar, optional windows (test panel, settings, profiler), then the active
   tab panel(s) with timing recorded into the profiler.
9. Ends frame; profiler dumps JSON at most every 5 seconds.

On exit (`on_exit`), if `restart_workers_on_startup` is enabled, active workers are
serialized to `active_workers.json`; otherwise that file is removed.

## Caching strategy

- **Timeline cache** (`app/canvas.rs`): rebuilt only when `data_version` or `filter`
  changes. Stores visible events sorted newest-first, event indices/rows, visible
  compact lane columns, source/connection row lists, primary lane and source columns
  per event, cached source/connection colors, event→source map, and DAG edge
  geometry. Rendering is row/slot-virtualized against the scroll clip rect.
- **Navbar cache** (`app/navbar.rs`): rebuilt on data/filter change. Stores sorted
  visible events (with unplaced/conflict/tag-color info) and visible connections
  (including `partial_conn_match`).
- **Tags cache** (`app/tags.rs`): rebuilt on data change. Stores full tag names,
  colors, event/connection usage counts, and a tag-id index. A second view cache is
  rebuilt only when data, search query, tree/list mode, or collapsed nodes change;
  it stores filtered tree rows, visible list IDs, and navigation order.

`data_version` is incremented by `reload()`. Collection reloads are full-table scans
(intended for personal-scale data).

## Project files on disk

A project directory contains:

| Path | Owner | Purpose |
|------|-------|---------|
| BonsaiDB storage files | `db.rs` | Events, connections, tags, sources, connection types, saved views |
| `proxy.sqlite` | `plugins/proxy.rs` | Proxy pool config, entries, source stats, list sources |
| `gsmarena.db` | `plugins/gsmarena_api/db.rs` | GSMArena cache (brands/phones/details/settings) |
| `keybinds.json` | `app/mod.rs` | Keybind overrides |
| `plugin_settings.json` | `app/mod.rs` | Per-project plugin input/settings strings |
| `app_settings.json` | `app/mod.rs` | App settings (e.g. restart workers) |
| `active_workers.json` | `app/mod.rs` | Saved active worker descriptors when restart is enabled |
| `gsmarena_api_spec_map.toml` (optional) | `spec_map.rs` | Project override for embedded GSMArena tag rules |
| `ai_dev/debug/profiler/profile_latest.json` | `profiler.rs` | Latest profiler dump (unless `TIMELINE_DEBUG_DIR` is set) |

BonsaiDB primary keys are internal `u64` values from the collection header; app-level
identifiers are UUIDs embedded in each document. `EventDoc.bonsai_key` is populated on
reload (`#[serde(skip)]`) so update/delete operations can use the BonsaiDB key.

## Profiler

`Profiler` stores rolling samples (300 max per section/frame) and exposes average/max
durations. `F12` toggles the Profiler window, which lists each timed section sorted by
average duration and highlights averages above 5 ms. A JSON snapshot is written to the
configured path every 5 seconds.

## Environment variables

- `TIMELINE_DEBUG_DIR` — override the debug/profiler output base directory.
- `TIMELINE_TEST_PANEL` — if set, enable the in-app test scenario panel on launch.
- `TIMELINE_TEST_SCENARIOS` — comma-separated scenario indexes visible in the panel.

## Static web build

See [web-export.md](web-export.md) for `make github_page DATA=<project_dir>`, the
`ProjectSnapshot` format, `Store`/`MemoryStore`, wasm-bindgen/index.html, cfg gating, and
deployment/limitations.
