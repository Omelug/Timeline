# Timeline Roadmap

> **Workflow:** one feature branch + PR per item. Bugs / optimisations / duplication found during other tasks go in **Bugs / tech-debt** below.
> Override profiler output dir: `TIMELINE_DEBUG_DIR=/path cargo run`

## In progress
_(nothing — all recent work is in open branches)_

## Planned
_(nothing currently scheduled — add items here)_

## Bugs / tech-debt
_(add here when spotted during other work)_

## Done
- Color system: muted base colors, dim non-selected lanes when item is selected (`main`)
- Right panel: prevent content-driven auto-grow (`main`)
- Profiler: per-panel frame timing → `.claude/debug/profiler/profile_latest.json` (`main`)
- Text autocomplete for pickers: all event/before/after/source/connection-event pickers have live filter + red bg + ↑↓ nav + Enter (`main`)
- Tag autocomplete: ↑↓ navigation + Enter-to-confirm in both event and connection tag pickers (branch: `feat/tag-autocomplete`)
- Unit tests: graph_layout column-assignment (7 tests) + connection_visible (4 tests) + import fix (branch: `feat/unit-tests`, 48 total)
- Plugin system (`SourcePlugin` trait, file + URL import kinds)
- BonsaiDB schema + topological sort (Kahn's algorithm, cycle detection → conflict list)
- Filter system: tag query syntax (`colors::`, `colors::(red|blue)`, `red|blue`)
- Sources panel + proxy lists with error checking
- Markdown description editor (CommonMark) with Ctrl+F in-panel search
- Timeline cache + graph layout (compact git-tree style column assignment)
- gsmarena plugin (device specs + markdown links)
- Saved views with auto-persist filter
- Multi-select (Ctrl+click), undo/redo stack
