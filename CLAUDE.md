# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Commands

```sh
cargo build          # compile
cargo run            # run (needs a Wayland/X11 display)
cargo test
cargo clippy
cargo fmt
```

## Architecture

Desktop GUI app — eframe/egui frontend, BonsaiDB embedded database (`timeline.bonsaidb` in the working directory).

### Module layout

| File | Responsibility |
|------|---------------|
| `src/model.rs` | All document types (`EventDoc`, `ConnectionDoc`, `TagDoc`, `SourceDoc`, `ConnectionTypeDoc`, `SavedViewDoc`) + embedded `InfoPart` + `FilterState` |
| `src/db.rs` | `TimelineSchema` (BonsaiDB schema) + `open()` |
| `src/sort.rs` | Kahn's topological sort over the before/after DAG → `(ordered_ids, conflict_ids)` |
| `src/filter.rs` | `tag_matches()` (prefix-query syntax), `event_visible()`, `connection_visible()` |
| `src/app.rs` | `App` struct, all egui panels and dialog windows |

### Data model

`InfoPart` (embedded, not a collection) holds `id: Uuid`, `name`, `tags: HashSet<Uuid>`, `description` (markdown). Both `EventDoc` and `ConnectionDoc` embed it.

**Time ordering**: `EventDoc.before` = IDs of events this must come before; `EventDoc.after` = IDs of events that must precede this. `sort.rs` builds a DAG and runs Kahn's algorithm. Cycles produce `conflict_ids` — those events go to the navbar, not the timeline canvas. Events with no edges at all are also unplaced (navbar).

**Tag query syntax**: `"colors::red"` = exact path; `"colors::"` = any tag prefixed with `colors`; `"colors::(red|blue)"` = scoped alternatives; `"red|blue"` = match last segment against alternatives.

**Source plugin pattern**: `SourceDoc` stores `last_synced` and `default_folder`. A "Local" source is created automatically on first run. Additional sources (e.g. RSS/Atom parser) add their own `SourceDoc` to the DB and supply an `update` function in code; they are not modeled as a Rust trait yet.

**Connection types** are stored as `ConnectionTypeDoc` documents (dynamic enum). Three defaults are seeded on first run: "relates to", "causes", "concurrent with".

### UI layout

```
[Top bar: Tag / Name / Desc filters | Events☑ Connections☑ | Views… | + Event | + Connection]
┌──────────────┬────────────────────────────┬──────────────────┐
│ Left navbar  │  Timeline canvas           │ Description panel│
│ (unplaced +  │  (custom egui Painter,     │ (markdown via    │
│  conflicts)  │   git-tree style)          │  egui_commonmark)│
└──────────────┴────────────────────────────┴──────────────────┘
```

Click a node in the canvas or navbar → `app.selected` → right panel renders markdown.

### BonsaiDB notes

All collections use default `u64` primary keys. Cross-references use `Uuid` stored as document fields (no secondary index — lookups scan in memory, fine for personal use). `StorageConfiguration::new(path)` requires `use bonsaidb::local::config::Builder` in scope. `all().query()` returns `Vec<CollectionDocument<T>>`; access data via `.contents`.

V pick věcech chci našeptávání podle textu (pokud nejde najít, obravit pozadí červeně)                   
U tagů chci našeptávání a /reenter jako potvrzení pro přidání 


add unit tests 