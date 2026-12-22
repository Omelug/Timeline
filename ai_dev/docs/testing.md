# Testing

## Running tests

```sh
cargo test                       # all unit/integration tests (headless, no display)
cargo test <filter>              # filtered, e.g. right_panel, app::tests::events, scenario_
cargo test -- --test-threads=1   # useful if BonsaiDB/SQLite surfaces a lock issue
cargo test -- --nocapture        # show stdout
cargo test -- --ignored          # GSMArena network tests (require internet)
cargo check --target wasm32-unknown-unknown --lib --bins   # verify WASM build path
```

Tests do not need a display or a running app. Logic tests construct `App` against a
real temporary BonsaiDB directory; UI tests use an `egui::Context` with synthetic
`RawInput`.

CI (`.github/workflows/ci.yml`) runs `cargo test` on Ubuntu with system deps for
eframe/glow (X11/Wayland/EGL/GL headers, pkg-config).

## Test layout

| Location | Coverage |
|----------|----------|
| `src/sort.rs` (`sort::tests`) | Kahn topological sort: linear chain, cycle conflicts, no-edge events, timed ordering, diamond DAG, dangling before/after references ignored |
| `src/filter.rs` (`filter::tests`) | Case-insensitive regex matching, tag prefix/alternatives/anchors, empty queries, name filtering, connection filtering, nested tag paths, unknown tag IDs ignored |
| `src/keybinds.rs` (`keybinds::tests`) | Key name roundtrip for supported keys, unknown/lowercase rejection, modifier display order, default keybind config |
| `src/profiler.rs` (`profiler::tests`) | Rolling sample window cap, per-section average/max sorting, FPS calculation, frame counter |
| `src/plugins/proxy.rs` (`proxy::tests`) | Proxy list parsing/validation, source IDs, error/success reporting, request selection/release/resting, auto-proxy resolution, save dedup |
| `src/plugins/workers.rs` (`workers::tests`) | Worker status lifecycle, duplicate active spawn rejection, log/message/error propagation, log cap, start-paused resume |
| `src/app/picker.rs` (`picker::tests`) | Event choice ordering/exclusion, picker error fill |
| `src/app/graph_layout.rs` (`graph_layout::tests`) | Compact column assignment: single/overlapping/non-overlapping lanes, orphan column, connections, empty input, packing |
| `src/app/tests/events.rs` | Event create/delete/update persistence, timed events, undo/redo create/delete/update |
| `src/app/tests/connections.rs` | Connection create/delete and membership |
| `src/app/tests/ordering.rs` | Ordering edges integration with sort and cycle conflicts |
| `src/app/tests/tags.rs` | Tag creation and persistence on events |
| `src/app/tests/selection.rs` | `PanelSel` click semantics, undo-stack eviction cap, multi-delete as one undo step, select-all visible, `fmt_time` |
| `src/app/tests/imports.rs` | Plugin re-import updates existing events/source/connections, multi-import cross-source connections, source reuse for same `source_id`, source stamping |
| `src/app/tests/timeline.rs` | Timeline cache invalidation/rebuild after event/connection create and clear |
| `src/app/tests/right_panel.rs` | UI right-panel width regression tests using `egui::Context` |
| `src/app/tests/scenarios.rs` | Headless execution of all steps in `scenarios::ALL` |
| `src/snapshot.rs` (`snapshot::tests`) | JSON snapshot roundtrip, missing-field defaults, `bonsai_key` omitted, `from_store` copies collections |
| `src/store.rs` (`store::tests`) | `MemoryStore` load/save/delete CRUD for all collections |
| `src/app/tests/web_snapshot.rs` | `App::from_snapshot` defaults/seeding, in-memory CRUD + undo/redo, data preservation |
| `plugins/gsmarena_api/tests.rs` | Scraper parsers, spec→tag rules, plugin SQLite DB, staleness helpers; ignored live network tests |

### Test helpers (`src/app/tests/mod.rs`)

- `temp_app() -> (App, PathBuf)`: creates a unique temp directory under
  `std::env::temp_dir()` named `timeline_test_<uuid>`, calls `App::open(dir)`, and
  returns the app + path.
- `cleanup(dir)`: removes the temp directory (best-effort).
- Because `App::open` creates real BonsaiDB/proxy SQLite files in the temp dir, tests
  share no state between app instances but may contend on DB locks if external app
  processes or parallel access hit the same files/locks; `--test-threads=1` is a safe
  fallback.

### Right-panel UI tests (`src/app/tests/right_panel.rs`)

Use `egui::Context::default()` with a fixed `RawInput::screen_rect` (1280×720, or
200×720 for narrow-window tests), run `app.right_panel(ctx)` through `ctx.run`, and
inspect both `app.right_panel_width` and persisted
`egui::containers::panel::PanelState::load(ctx, Id::new("right_panel"))`.
Covered regressions:

- short/empty content does not shrink the panel;
- long markdown table content does not expand the panel;
- stored custom width (480) is preserved;
- narrow viewport clamps temporarily but restoring a wide viewport restores stored
  width.

## Scenario system

`src/app/tests/scenarios.rs` defines `Scenario`/`Step` lists. Each step has a label
and a `fn(&mut App) -> Result<(), String>`. `scenarios::ALL` currently contains:

0. Create event
1. Events + connection
2. Tag creation

Headless tests in `src/app/tests/scenarios.rs` run each scenario's steps against
`temp_app()` and panic with the failed step label/message on error.

The same scenarios power the **in-app Test Scenarios window**
(`src/app/tests/test_panel.rs`):

- Open/close with the configured `test_panel` keybind (default Ctrl+Shift+T) or
  launch with `TIMELINE_TEST_PANEL=1`.
- `TIMELINE_TEST_SCENARIOS=0,2` restricts the visible scenario buttons (useful with
  `make gui-test-failed`, which maps failed headless test names to indexes via awk).
- Opening/resetting a scenario switches the app to a fresh temp DB under
  `std::env::temp_dir()/timeline_test_<idx>` (saving the original project path);
  closing restores the original project.
- Buttons: Step ▶ (run next step), Run All ▶▶ (loop until done/failure), Reset,
  Close. Step results are shown inline with ✓/✗/▶/○ and error text.

Makefile targets:

```sh
make gui-test          # launch app with test panel pre-selected
make gui-test-failed   # run headless scenarios, reopen GUI only with failing ones
```

If adding a scenario:

1. Add steps in `src/app/tests/scenarios.rs` and register in `ALL`.
2. Add a corresponding `#[test] fn scenario_<name>()` in
   `src/app/tests/scenarios.rs`.
3. Update the awk mapping in `Makefile` for `gui-test-failed` if needed.

## Plugin tests

GSMArena tests use static HTML fixtures in `scraper::test_html` and
`PluginDb::open_in_memory()`; they do not touch the network. Ignored tests in
`plugins/gsmarena_api/tests.rs` perform live fetches against gsmarena.com:

```sh
cargo test -- --ignored
```

Some ignored tests include sleeps/delays to avoid rate limiting and may print
diagnostics without failing when network fetches are blocked/rate-limited.
