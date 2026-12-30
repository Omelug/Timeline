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

## Unit tests by module

| Module | What it covers |
|--------|----------------|
| `app::tests::view_plugins` | View plugin axis widths, overlap detection, cumulative offsets |
| `app::tests::ordering` | DAG sort, event list reorder DAG constraints |
| `plugins::aukro_price_axis::tests` | Price and cheapest-shipping parsing from markdown descriptions |
| `plugins::aukro_phones::tests` | DB roundtrip, upsert, brand/condition extraction, watchers/bidders fields |

### View plugin axis tests (`src/app/tests/view_plugins.rs`)

Tests verify that registered view plugins reserve non-overlapping left-margin columns:

- **`view_plugin_axes_do_not_overlap`** — with all axes enabled, checks that no two plugins'
  `[axis_x, axis_x + axis_w)` intervals intersect.
- **`view_plugin_total_width_matches_sum`** — total reserved width equals the sum of each
  plugin's `axis_width()`.
- **`view_plugin_disabled_has_zero_width`** — when `FilterState` has all axis flags off,
  every plugin returns `axis_width() == 0.0`.

### DAG reorder test (`src/app/tests/ordering.rs`)

**`list_reorder_adds_dag_constraint`** — calls `apply_list_reorder` with a 3-event ordered
list, moves the last event to the first position, and verifies that:
- `moved.before` contains the event that was originally first (now its successor).
- The original first event's `after` contains `moved`.
- No duplicate edges are introduced.

### Price axis parsing tests (`plugins/aukro_price_axis/mod.rs`)

Six tests cover `parse_price` and `parse_cheapest_shipping`:

- Price found / not found in a description fragment.
- Cheapest shipping: single method, multiple methods (picks minimum), no shipping section,
  "Osobní odběr" (pick-up only, no price → no result).
