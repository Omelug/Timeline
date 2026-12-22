# Timeline

Desktop app for managing and visualizing event timelines. Built with [eframe/egui](https://github.com/emilk/egui) and the embedded [BonsaiDB](https://bonsaidb.io/) database.

> **AI / coding agents:** start with [ai_dev/README.md](ai_dev/README.md), then read [ai_dev/docs/CODE_CULTURE.md](ai_dev/docs/CODE_CULTURE.md).

## Requirements

- [Nix](https://nixos.org/) with flakes enabled, or standard NixOS
- On non-Nix systems: Rust (stable), pkg-config, X11/Wayland libraries

## Running on NixOS

Enter the dev shell first — it sets up `LD_LIBRARY_PATH` for Wayland/X11/GL and makes `rustup` available:

```sh
nix develop
cargo run
```

On first run the app creates a project folder at `/data/default` (or `~/timeline_data` if `/data` doesn't exist) and opens it automatically. A different folder can be chosen via **Open Project…** in the top bar.

## Build

```sh
cargo build           # debug
cargo build --release
```

## Static web / GitHub Pages export

Build a read-only WebAssembly site from a local project directory (the folder
containing `timeline.bonsaidb`):

```sh
rustup target add wasm32-unknown-unknown   # already done in `nix develop`
make github_page DATA=/path/to/project PUBLIC_URL=/Timeline/
python3 -m http.server --directory target/web
```

`PUBLIC_URL` must match the deployed subpath (for GitHub Pages project sites
`/repo-name/`; override with `/` for a root/user site). The target compiles the
WASM library with `cargo`, generates `timeline.js`/`timeline_bg.wasm` with
`wasm-bindgen` into `target/web/`, writes the `index.html` page there, exports the
project to `target/web/data.json`, and adds `.nojekyll`. Publish `target/web/` to
GitHub Pages (for example `npx gh-pages -d target/web`).

The web build loads the snapshot into memory: viewing, filtering, editing and undo
work in the browser, but changes are not persisted and plugins/workers are not
available. The exported `data.json` is publicly accessible. See
[ai_dev/docs/web-export.md](ai_dev/docs/web-export.md) for details.

## Tests

```sh
cargo test
```

Tests require no display and no running app — the logic layer (sorting, filtering, CRUD, undo/redo) is separated from the UI and tested directly against BonsaiDB in a temp directory.

| Module | What it tests |
|--------|--------------|
| `sort::tests` | Kahn topological sort — linear chain, cycle, diamond DAG, time-based ordering |
| `filter::tests` | Tag filtering (prefix, alternatives, regex), name filtering |
| `app::tests` | Event/connection CRUD, undo/redo stack, ordering edges, tags |

## Lint and format

```sh
cargo clippy
cargo fmt
```

## Documentation

- [AI / coding-agent guide](ai_dev/README.md) — entry point: quick context, docs index, TODO workflow
- [Code culture](ai_dev/docs/CODE_CULTURE.md) — working rules and conventions for agents
- [Documentation index](ai_dev/docs/README.md) — architecture, data model, UI, plugins, testing

## File tree

```
src/
├── lib.rs               — library crate modules
├── main.rs              — native entry point, runs eframe
├── web_entry.rs         — native eframe setup
├── web.rs               — WASM entry point
├── bin/export.rs        — snapshot exporter CLI
├── snapshot.rs          — portable project snapshot
├── store.rs             — store abstraction (BonsaiDB / in-memory)
├── model.rs             — document types (EventDoc, ConnectionDoc, TagDoc, …)
├── db.rs                — BonsaiDB schema, open_at()
├── sort.rs              — Kahn topological sort over before/after DAG
├── filter.rs            — tag/name/description filtering
├── keybinds.rs          — keybind config
├── profiler.rs          — frame profiler
├── plugins/             — SourcePlugin trait, workers, proxy pool, spec rules
└── app/
    ├── mod.rs           — App struct, actions, update loop
    ├── canvas.rs        — timeline canvas (egui Painter)
    ├── graph_layout.rs  — compact lane/column assignment
    ├── navbar.rs        — left panel: filters, events, connections
    ├── right_panel.rs   — right panel: editors, views, markdown preview
    ├── top_bar.rs       — tabs and view controls
    ├── tags.rs          — tag management
    ├── connections.rs   — connection type management
    ├── sources_panel.rs — sources list + plugin import UI
    ├── plugins_panel.rs — plugins + proxy tabs
    ├── workers_panel.rs — worker status/logs
    ├── settings.rs      — settings dialog
    └── tests/           — headless integration and UI tests

plugins/                 — plugin source (included via src/plugins/mod.rs)
├── txt_source/          — plain-text file importer
├── yt_comments/         — YouTube comments via Data API v3
└── gsmarena_api/        — GSMArena phone catalog via Node.js scraper

ai_dev/                  — agent entry point and technical documentation
doc/                     — TODO.txt / TODO_DONE.txt
```

Data is stored in `timeline.bonsaidb` inside the project folder.
