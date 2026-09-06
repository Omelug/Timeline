# Testing

## Headless tests (no display required)

```sh
cargo test                  # all tests
cargo test scenario_        # only scenarios
cargo test events::         # only event tests
cargo test -- --nocapture   # with stdout
```

Failing tests only show in the output — passing tests print a single `ok`.

### Test layout

| Module | What it covers |
|--------|----------------|
| `app::tests::events` | Event CRUD, undo/redo |
| `app::tests::connections` | Connection CRUD |
| `app::tests::ordering` | DAG sort integration |
| `app::tests::tags` | Tag operations |
| `app::tests::scenarios` | Step-by-step scenarios (headless) |
| `sort::tests` | Kahn topological sort |
| `filter::tests` | Tag/name/description filtering |

Scenarios in `src/app/tests/scenarios.rs` mirror the GUI scenarios in `src/app/scenarios.rs`.
A failing scenario prints the name of the step that broke, e.g.:

```
thread '...' panicked at 'step 'Assert event 'Alpha' exists' failed: event 'Alpha' not found'
```

## GUI scenario runner (requires display)

The test panel runs the same scenarios interactively inside the app.

```sh
make gui-test           # open app with test panel pre-selected (run all → click Run All ▶▶)
make gui-test-failed    # run headless first, open GUI showing only failing scenarios
```

`gui-test-failed` runs `cargo test scenario_` to detect failures, then launches the app
with only those scenarios visible in the panel. If all pass, it exits without opening the GUI.

### Adding a new scenario

1. Add steps to `src/app/scenarios.rs` and register in `ALL`.
2. Add a matching `#[test]` in `src/app/tests/scenarios.rs` (`run_scenario(&ALL[N])`).
3. Add the new index to the `awk` mapping in `Makefile` (`gui-test-failed` target).
