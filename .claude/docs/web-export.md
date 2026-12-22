# Static web export (WASM)

Timeline can be exported as a static, read-only website built with WebAssembly
(`wasm32-unknown-unknown`) and served by GitHub Pages or any static file host.
The desktop build continues to use BonsaiDB; the web build loads a JSON snapshot
into memory and has no database, filesystem, network plugins or background workers.

## Building and exporting

Prerequisites:

- Rust target `wasm32-unknown-unknown` (`rustup target add wasm32-unknown-unknown`)
- [Trunk](https://trunkrs.dev/) (included in the `nix develop` shell)

```sh
nix develop                        # provides trunk + adds the wasm32 target
make github_page DATA=/path/to/project
```

`DATA` must be the native project directory (the folder containing
`timeline.bonsaidb`, `keybinds.json`, etc.). The target:

1. Builds the WASM bundle with `trunk build --release --public-url <PUBLIC_URL>`
   into `dist/` (override with `WEB_DIST=...`).
2. Runs `cargo run --bin timeline-export -- <DATA> dist/data.json` to write the snapshot
   (the first WASM release compile can take several minutes).
3. Adds `dist/.nojekyll` (so GitHub Pages serves files beginning with `_`).

`PUBLIC_URL` defaults to `/`. For a GitHub Pages project site set the repository
path, e.g. `PUBLIC_URL=/Timeline/` (and keep it consistent with the Pages URL):

```sh
make github_page DATA=/path/to/project PUBLIC_URL=/Timeline/
```

Preview locally (browsers block WASM/fetch from `file://`):

```sh
python3 -m http.server --directory dist
# open http://localhost:8000/ (or http://localhost:8000/Timeline/ for PUBLIC_URL=/Timeline/)
```

The generated `dist/` directory is ignored by git. To publish it with the
`gh-pages` npm helper:

```sh
npx gh-pages -d dist
```

Then enable **Settings → Pages → Deploy from branch → gh-pages / root** in the
GitHub repository. Re-run `make github_page DATA=...` and republish whenever the
project data changes. Alternatively upload `dist/` as a Pages artifact, or copy
its files to a `gh-pages` worktree.

The export can also be run on its own:

```sh
cargo run --bin timeline-export -- /path/to/project snapshot.json
# omit the output path to write JSON to stdout
```

## Snapshot format

`src/snapshot.rs` defines `ProjectSnapshot`, a versioned (`format_version: 1`)
portable JSON object:

```json
{
  "format_version": 1,
  "project_name": "default",
  "exported_at": "2026-01-01T12:00:00Z",
  "events": [],
  "connections": [],
  "tags": [],
  "sources": [],
  "conn_types": [],
  "saved_views": []
}
```

All collections are plain arrays of the existing `model.rs` documents. BonsaiDB
primary keys (`EventDoc.bonsai_key`) are `#[serde(skip)]` and never exported.
Missing arrays/defaults deserialize as empty collections, so older or partial
snapshots still load. The snapshot contains the full project content
(including descriptions, tags, connections and saved views) and is publicly
downloadable from the hosted page — do not publish private data.

## Architecture and cfg split

The crate is split into a library (`src/lib.rs`, `crate-type = ["cdylib", "rlib"]`)
and thin native/export binaries:

- `src/main.rs` — native entry point calling `web_entry::run()`.
- `src/web_entry.rs` — native `eframe::run_native` setup (`App::new`) and window.
- `src/web.rs` — wasm entry point (`#[wasm_bindgen(start)]`): fetches `./data.json`,
  constructs `App::from_snapshot`, and starts `eframe::WebRunner` on
  `canvas#the_canvas_id`.
- `index.html` — Trunk template with the full-viewport canvas, loading/error
  status element and `<link data-trunk rel="rust" data-target-name="timeline" />`.
- `src/bin/export.rs` — `timeline-export` binary (native only; wasm target stubs
  out the binary so Trunk's workspace build succeeds).
- `src/store.rs` — `Store` abstraction decoupling `App` from BonsaiDB:
  - `BonsaiStore` (native only) wraps the BonsaiDB `Database`.
  - `MemoryStore` wraps `RefCell<ProjectSnapshot>` for the web build and tests.
- `src/snapshot.rs` — snapshot type and `from_store(&dyn Store, ...)`.

`App` holds `store: Box<dyn Store>` and all mutations/undo/redo go through it.
On the web, edits work in memory (including undo/redo) but are lost on reload.
`App::from_snapshot` ensures a `"Local"` source and default connection types if
they are missing, just like `App::open`.

Native-only modules and fields are gated with `#[cfg(not(target_arch = "wasm32"))]`:

- `src/db.rs`, `src/plugins/`, `src/web_entry.rs`
- `plugins_panel`, `workers_panel`, `tests` modules and their `App` fields
- filesystem settings/worker persistence, `rfd` project picker, `on_exit`,
  proxy/workers/import queue polling, test panel
- native-only Cargo dependencies (`bonsaidb`, `rfd`, `ureq`, `reqwest`, `scraper`,
  `sqlx`, `tokio`, `toml`)

Wasm-only dependencies are `wasm-bindgen`, `wasm-bindgen-futures` and `web-sys`.
Shared timing uses `web-time::Instant` so profiling/debounce timestamps work in
both targets; `Profiler::maybe_dump` is a no-op on wasm.

### Web UI differences

- Top bar shows the snapshot project name; **Open Project…**, **Plugins** and
  **Workers** tabs are hidden.
- Timeline, Tags, Connections and Sources tabs, filtering, views, markdown
  preview, links, editing and undo/redo all work against `MemoryStore`.
- Keybind Settings still works in-session; the native worker-startup option is
  hidden and settings are not persisted in the browser.

## Limitations

- No BonsaiDB in the browser; changes are not saved. To update the published
  site, edit in the desktop app, re-run `make github_page DATA=...`, and redeploy.
- No import plugins, background workers, proxy pool, file dialogs or test panel.
- No native project settings files (`keybinds.json`, `plugin_settings.json`,
  `app_settings.json`) are read on the web; keybinds reset to defaults.
- The whole `data.json` is fetched at startup; very large projects (especially
  huge markdown descriptions) increase load time and memory usage.
- GitHub Pages serves the site over HTTPS; use relative `./data.json` fetch and
  the correct `PUBLIC_URL` so the WASM/JS assets resolve under the repository
  subpath.

## Tests

All targets are covered headlessly:

- `snapshot::tests` — JSON roundtrip, defaults for missing fields, `bonsai_key`
  omitted, `from_store` copies all collections.
- `store::tests` — `MemoryStore` CRUD for every collection.
- `app::tests::web_snapshot` — `App::from_snapshot` defaults/seeding, mutation
  and undo/redo through the in-memory store, preservation of connections/tags/views.
- `cargo check --target wasm32-unknown-unknown --lib --bins` verifies the WASM
  compilation path without launching Trunk.
