# AI / coding-agent guide

Start here when working on this repository. This is the quick context entry point;
detailed technical documentation lives in [`ai_dev/docs/`](docs/README.md), and
working conventions live in [`ai_dev/docs/CODE_CULTURE.md`](docs/CODE_CULTURE.md).

**Read [`CODE_CULTURE.md`](docs/CODE_CULTURE.md) first** — it defines the "pokračuj v
práci" workflow, commit rules, file-size/no-magic-number rules, and the
`doc/TODO.txt` / `doc/TODO_DONE.txt` + RustRover MCP workflow.

## Commands

```sh
nix develop          # dev shell (Wayland/X11 libs, rustup, wasm-bindgen)
cargo build          # compile
cargo run            # run (needs a Wayland/X11 display)
cargo test
cargo clippy
cargo fmt
```

## Documentation

- [`docs/CODE_CULTURE.md`](docs/CODE_CULTURE.md) — working rules for agents
- [`docs/README.md`](docs/README.md) — full documentation index
- [`docs/architecture.md`](docs/architecture.md) — module map, `App` state, update loop, caches, project files, profiler
- [`docs/data-model.md`](docs/data-model.md) — BonsaiDB schema/documents, tags, DAG sorting, filtering, undo/redo, import pipeline
- [`docs/ui.md`](docs/ui.md) — panels/tabs, canvas layout, editors, markdown links, keybinds, selection
- [`docs/plugins/README.md`](docs/plugins/README.md) — `SourcePlugin` API, workers, proxy pool, plugin checklist
  - [TXT source](docs/plugins/txt-source.md)
  - [YouTube comments](docs/plugins/yt-comments.md)
  - [GSMArena](docs/plugins/gsmarena-api.md)
- [`docs/testing.md`](docs/testing.md) — test layout, scenarios, in-app test panel, ignored network tests, CI
- [`docs/web-export.md`](docs/web-export.md) — WASM/GitHub Pages export, `ProjectSnapshot`, `Store`/`MemoryStore`, `make github_page`

Working files:

- `doc/TODO.txt` — open tasks/bugs (implement these on "pokračuj v práci")
- `doc/TODO_DONE.txt` — resolved tasks (move items here before committing)
- `ai_dev/debug/ROADMAP.md` — working roadmap and bug/tech-debt notes
- `ai_dev/debug/profiler/` — runtime profiler output (gitignored)
- `plugins/*/README.md` — user documentation embedded into the UI

## Architecture

Desktop GUI app — eframe/egui 0.29 frontend, BonsaiDB 0.5 embedded database in a
project directory (`/data/default` if available, else `~/timeline_data`).

### Module layout

| File | Responsibility |
|------|---------------|
| `src/model.rs` | All document types (`EventDoc`, `ConnectionDoc`, `TagDoc`, `SourceDoc`, `ConnectionTypeDoc`, `SavedViewDoc`) + embedded `InfoPart` + `FilterState` |
| `src/db.rs` | `TimelineSchema` (BonsaiDB schema) + `open_at(path)` |
| `src/sort.rs` | Kahn's topological sort over the before/after DAG → `(ordered_ids, conflict_ids)` |
| `src/filter.rs` | `event_visible()`, `connection_visible()` (case-insensitive regex queries; tag text is space-joined full `::` paths) |
| `src/keybinds.rs` | `Keybind` / `KeybindsConfig` + egui key mapping |
| `src/profiler.rs` | Rolling per-section frame profiler + JSON dump |
| `src/plugins/` | `SourcePlugin` trait + import data (`plugin.rs`), worker registry (`workers.rs`), global proxy pool/SQLite (`proxy.rs`), GSMArena spec→tag rules (`spec_map.rs`), plugin registration (`mod.rs`) |
| `src/app/mod.rs` | `App` struct, persistence (`keybinds.json`, `plugin_settings.json`, `app_settings.json`), CRUD/undo, frame update loop, profiler window |
| `src/app/canvas.rs` | Timeline canvas painting + timeline cache; `graph_layout.rs` holds compact lane/column assignment |
| `src/app/navbar.rs` | Left sidebar: filters, sources, events/connections lists, arrow navigation |
| `src/app/right_panel.rs` | Add-event/add-connection forms, saved views, multi-select summary, event/connection editors, markdown preview with `event://`/`tag://` links |
| `src/app/top_bar.rs` | Project chooser, tab bar, Views toggle, Settings button |
| `src/app/tags.rs`, `connections.rs`, `sources_panel.rs`, `plugins_panel.rs`, `workers_panel.rs`, `settings.rs` | Management tabs/windows |
| `src/app/tests/` | Headless integration tests, scenarios, right-panel UI regression tests |
| `plugins/txt_source`, `plugins/yt_comments`, `plugins/gsmarena_api` | Built-in import plugins, included via `#[path]` in `src/plugins/mod.rs` |

See [`docs/architecture.md`](docs/architecture.md) for the complete module list
(including WASM/export modules and store abstraction).

### Data model

`InfoPart` (embedded, not a collection) holds `id: Uuid`, `name`, `tags: HashSet<Uuid>`, `description` (markdown). Both `EventDoc` and `ConnectionDoc` embed it.

**Time ordering**: `EventDoc.before` = IDs of events this must come before; `EventDoc.after` = IDs of events that must precede this. `sort.rs` builds a DAG and runs Kahn's algorithm, producing `ordered_ids` and `conflict_ids` (cycles). The navbar lists all visible events with `○` unplaced/no-edges, `●` placed, and red conflict styling. The canvas draws only timed events, sorted newest-first, with conflicts red. See [`docs/data-model.md`](docs/data-model.md) and [`docs/ui.md`](docs/ui.md).

**Tag query syntax**: queries are case-insensitive regexes matched against space-joined full tag paths (`"A::B A::C"`). `"colors::red"` matches that path; `"colors::"` matches any tag under `colors`; `"colors::(red|blue)"` matches scoped alternatives; `"red|blue"` matches either segment anywhere in the joined string. Name/description filters use the same regex matcher (invalid regex falls back to lowercase substring).

**Tag autocomplete behavior**: event/connection tag pickers suggest existing tags matching the typed text, support ↑↓ navigation and Enter/`+` confirmation (selected suggestion or typed `a::b::c` path). Event/connection/source/before/after pickers show a red background when no match exists and also support ↑↓ + Enter.

**Source plugin pattern**: plugins implement the `SourcePlugin` trait (`src/plugins/plugin.rs`), live under `plugins/<name>/`, are registered in `src/plugins/mod.rs`, and import via `ImportData` (`ImportKind::File` or `Url`). Long-running imports use the `WorkerRegistry` and `import_queue`; network scraping can use the global proxy pool (`src/plugins/proxy.rs`). `SourceDoc` stores `last_synced`, `source_id`, `default_folder`, and `tags`; a "Local" source is created automatically on first run. See [`docs/plugins/README.md`](docs/plugins/README.md).

**Connection types** are stored as `ConnectionTypeDoc` documents (dynamic enum with color). Three defaults are seeded only when the collection is empty: "relates to", "causes", "concurrent with".

### UI layout

```
[Top bar: project chooser | Timeline/Tags/Connections/Sources/Plugins/Workers tabs | Views | ⚙]
┌──────────────┬────────────────────────────┬──────────────────┐
│ Left navbar  │  Timeline canvas           │ Right panel      │
│ filters,     │  (custom egui Painter,     │ add/edit forms,  │
│ sources,     │   compact lanes, DAG edges,│ views, multi-    │
│ events/conns │   virtualized)             │ select, preview  │
└──────────────┴────────────────────────────┴──────────────────┘
```

Click a node in the canvas or navbar → `app.selected` → right panel shows the event/connection editor and markdown preview (`egui_commonmark`) with clickable `event://Name` / `tag://path` links and `Ctrl+F` search. The right panel uses `ScrollArea::both().auto_shrink([false, true])` and width sync logic to prevent content-driven resize; do not switch it back to vertical-only scrolling without addressing egui's width expansion (covered by `src/app/tests/right_panel.rs`).

### BonsaiDB notes

All collections use default `u64` primary keys. Cross-references use `Uuid` stored as document fields (no secondary index — lookups scan in memory, fine for personal use). `EventDoc.bonsai_key` is populated with the BonsaiDB key on reload (serde-skipped). `StorageConfiguration::new(path)` requires `use bonsaidb::local::config::Builder` in scope. `all().query()` returns `Vec<CollectionDocument<T>>`; access data via `.contents`.

### Project files beyond BonsaiDB

Project directory also stores `proxy.sqlite`, `gsmarena.db`, `keybinds.json`, `plugin_settings.json`, `app_settings.json`, `active_workers.json`, optional `gsmarena_api_spec_map.toml`, and profiler output under `ai_dev/debug/profiler/` (override with `TIMELINE_DEBUG_DIR`). See [`docs/architecture.md`](docs/architecture.md).

### Testing

`cargo test` is headless; right-panel UI tests use `egui::Context` with synthetic `RawInput`, and scenarios live in `src/app/tests/scenarios.rs` with an in-app runner (`Ctrl+Shift+T`, `TIMELINE_TEST_PANEL=1`). GSMArena live network tests are `#[ignore]`. See [`docs/testing.md`](docs/testing.md).

**Never guess external data structures.** When a plugin parses a JSON/HTML/CSV shape you don't have in front of you (API response field names, SSR page format, CSV columns…), do not assume field names or structure. Instead, write a probe test that fetches the real data and panics with a pretty-print of the structure — then mark it `#[ignore]` so it doesn't run in CI. Run it once, read the output, then write the real parser against facts.

```rust
#[test]
#[ignore] // run manually: cargo test probe_foo -- --ignored --nocapture
fn probe_foo_structure() {
    let raw = fetch_live_data();
    println!("{}", serde_json::to_string_pretty(&raw).unwrap());
    panic!("done — check output above");
}
```
