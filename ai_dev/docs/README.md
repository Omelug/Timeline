# Timeline documentation

Technical documentation for contributors and coding agents working on this repository.
Start with [`../README.md`](../README.md) for the quick context, and read
[`CODE_CULTURE.md`](CODE_CULTURE.md) for working conventions.

| Document | Covers |
|----------|--------|
| [CODE_CULTURE.md](CODE_CULTURE.md) | Working rules for agents: TODO workflow, commits, docs, file size, RustRover MCP |
| [architecture.md](architecture.md) | Process/entry point, module map, `App` state, update loop, caching, project files on disk, profiler |
| [data-model.md](data-model.md) | BonsaiDB schema, documents, tags, ordering DAG, filtering, undo/redo, imports |
| [ui.md](ui.md) | Tabs/panels, timeline canvas layout, navbar, right panel editors, markdown links, keybinds |
| [plugins/README.md](plugins/README.md) | `SourcePlugin` API, import pipeline, workers, proxy pool, plugin checklist |
| [plugins/txt-source.md](plugins/txt-source.md) | TXT source file importer |
| [plugins/yt-comments.md](plugins/yt-comments.md) | YouTube comments importer |
| [plugins/gsmarena-api.md](plugins/gsmarena-api.md) | GSMArena phone scraper, cache DB, spec→tag rules |
| [testing.md](testing.md) | Headless tests, scenarios, in-app test panel, GUI test helpers, ignored network tests, CI |
| [web-export.md](web-export.md) | Static WASM/GitHub Pages export, `ProjectSnapshot`, `Store`/`MemoryStore`, cfg split, `make github_page` |

External-facing documentation lives in the repository root and plugin folders:

- `README.md` — user-facing build/run instructions.
- `plugins/*/README.md` — user documentation embedded into the Plugins panel via `include_str!`.
- `doc/TODO.txt` / `doc/TODO_DONE.txt` — open/resolved tasks and issues.
- `ai_dev/debug/ROADMAP.md` — working roadmap and bug/tech-debt list (not an architecture reference).
- `ai_dev/debug/profiler/` — runtime profiler output, not source documentation.
