# Timeline

Desktop app for managing and visualizing event timelines. Built with [eframe/egui](https://github.com/emilk/egui) and the embedded [BonsaiDB](https://bonsaidb.io/) database.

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
python3 -m http.server --directory dist
```

`PUBLIC_URL` must match the deployed subpath (for GitHub Pages project sites
`/repo-name/`; override with `/` for a root/user site). The target builds the WASM
bundle with Trunk, exports the project to `dist/data.json`, and adds `.nojekyll`.
Publish `dist/` to GitHub Pages (for example `npx gh-pages -d dist`).

The web build loads the snapshot into memory: viewing, filtering, editing and undo
work in the browser, but changes are not persisted and plugins/workers are not
available. The exported `data.json` is publicly accessible. See
[.claude/docs/web-export.md](.claude/docs/web-export.md) for details.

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

- [Documentation index](.claude/docs/README.md) — architecture, data model, UI, plugins, testing
- [Architecture](.claude/docs/architecture.md) — module layout, app loop, caches, project files
- [Plugin guide](.claude/docs/plugins/README.md) — plugin API, workers, proxy pool, built-in plugins

## File tree

```
src/
├── main.rs              — entry point, runs eframe
├── plugin.rs            — SourcePlugin trait + import data types
├── model.rs             — document types (EventDoc, ConnectionDoc, TagDoc, …)
├── db.rs                — BonsaiDB schema, open()
├── sort.rs              — Kahn topological sort over before/after DAG
├── filter.rs            — tag/name/description filtering
├── keybinds.rs          — keybind config
└── app/
    ├── mod.rs           — App struct, action methods, App::open()
    ├── canvas.rs        — timeline canvas (egui Painter)
    ├── navbar.rs        — left panel: unplaced events + conflicts
    ├── right_panel.rs   — right panel: markdown editor
    ├── top_bar.rs       — filter bar + view controls
    ├── sources_panel.rs — sources list + plugin import UI
    ├── tags.rs          — tag management
    ├── connections.rs   — connection type management
    ├── settings.rs      — settings dialog
    ├── tests.rs         — integration tests

plugins/                 — plugin source (included via src/plugins/mod.rs)
├── txt_source/          — plain-text file importer
├── yt_comments/         — YouTube comments via Data API v3
└── gsmarena_api/        — GSMArena phone catalog via Node.js scraper

doc/
├── architecture.md
└── plugin-guide.md
```

Data is stored in `timeline.bonsaidb` inside the project folder.
