# Timeline Roadmap

> **Workflow:** one feature branch + PR per item. Bugs / optimisations / duplication found during other tasks go in **Bugs / tech-debt** below.
> Override profiler output dir: `TIMELINE_DEBUG_DIR=/path cargo run`

## In progress
- Color system: muted base colors, dim non-selected lanes when item is selected
- Right panel: prevent content-driven auto-grow
- Profiler: per-panel frame timing, dumps to `.claude/debug/profiler/profile_latest.json` every 5 s

## Planned
- Text autocomplete for name/event fields (highlight red bg when no match found)
- Tag autocomplete with Enter/re-enter to confirm addition
- Unit tests (CLAUDE.md: "add unit tests")

## Bugs / tech-debt
_(add here when spotted during other work)_

## Done
- Plugin system (`SourcePlugin` trait, file + URL import kinds)
- BonsaiDB schema + topological sort (Kahn's algorithm, cycle detection → conflict list)
- Filter system: tag query syntax (`colors::`, `colors::(red|blue)`, `red|blue`)
- Sources panel + proxy lists with error checking
- Markdown description editor (CommonMark) with Ctrl+F in-panel search
- Timeline cache + graph layout (compact git-tree style column assignment)
- gsmarena plugin (device specs + markdown links)
- Saved views with auto-persist filter
- Multi-select (Ctrl+click), undo/redo stack
