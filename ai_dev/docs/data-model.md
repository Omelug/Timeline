# Data model and core logic

## BonsaiDB schema

`src/db.rs` defines `TimelineSchema` with six collections:

| Collection name | Document | App-level identity | Notes |
|-----------------|----------|--------------------|-------|
| `events` | `EventDoc` | `info.id: Uuid` | `bonsai_key: u64` cached after reload, never serialized |
| `connections` | `ConnectionDoc` | `info.id: Uuid` | Embeds `InfoPart` |
| `tags` | `TagDoc` | `id: Uuid` | Hierarchical via `prefix: Vec<Uuid>` parent IDs |
| `sources` | `SourceDoc` | `id: Uuid` | Local source seeded automatically |
| `connection-types` | `ConnectionTypeDoc` | `id: Uuid` | Dynamic enum with color |
| `saved-views` | `SavedViewDoc` | `id: Uuid` | Stores a complete `FilterState` |

All collections use BonsaiDB's default `u64` collection primary keys internally.
Documents are loaded with `Type::all(&db).query()` and accessed through `.contents`.
Cross-document references are UUIDs checked by in-memory scans or hash maps; there are
no BonsaiDB secondary indexes.

## Documents (`src/model.rs`)

### `InfoPart` (embedded, not a collection)

Shared by `EventDoc` and `ConnectionDoc`:

```rust
pub struct InfoPart {
    pub id: Uuid,
    pub name: String,
    pub tags: HashSet<Uuid>,      // TagDoc IDs
    pub description: String,      // Markdown rendered by egui_commonmark
}
```

### `EventDoc`

```rust
pub struct EventDoc {
    pub info: InfoPart,
    pub time: Option<DateTime<Utc>>,
    pub before: HashSet<Uuid>,    // IDs this event must come BEFORE
    pub after: HashSet<Uuid>,     // IDs that must come BEFORE this event
    pub sources: HashSet<Uuid>,   // SourceDoc IDs
    #[serde(skip)]
    pub bonsai_key: u64,
}
```

- `EventDoc::new(name, source_id)` starts with `sources = {source_id}`.
- `is_unplaced()` is true when both `before` and `after` are empty (UI styling).
- `time` is optional; events without a time are not drawn on the canvas timeline but
  appear in the left navbar.

### `ConnectionDoc` and `ConnectionTypeDoc`

```rust
pub struct ConnectionDoc {
    pub info: InfoPart,
    pub events: HashSet<Uuid>,       // member EventDoc IDs
    pub connection_type: Uuid,       // ConnectionTypeDoc ID
}

pub struct ConnectionTypeDoc {
    pub id: Uuid,
    pub name: String,
    pub color: [u8; 3],              // default [100, 180, 255]
}
```

Three connection types are seeded only when the collection is empty: `relates to`,
`causes`, `concurrent with`. Canvas rendering only shows connections with at least
two member events. Connections can be filtered with `partial_conn_match`: if enabled,
a connection also appears when at least two of its member events pass the event filter.

### `TagDoc`

```rust
pub struct TagDoc {
    pub id: Uuid,
    pub name: String,                // leaf name
    pub prefix: Vec<Uuid>,           // ordered parent tag IDs (root → parent)
    #[serde(default)]
    pub order: u32,                  // lower = lower priority; highest/last wins
    #[serde(rename)] pub bg_color: Option<[u8; 3]>,
    pub text_color: Option<[u8; 3]>,
}
```

`TagDoc::full_name(&all_tags)` resolves the prefix chain into a `::`-separated path,
e.g. `colors::red`. `find_or_create_tag(query)` splits on `::`, trims each segment,
and creates missing intermediate tags in order (manual creation assigns increasing
`order`; plugin imports use `find_or_create_tag_unordered` so new imported tags keep
`order = 0` and do not add ordering priority). Tag paths can be entered manually in
pickers or created by plugins.

Tag `order` is edit/reorder priority: in the navbar, visible event tags with colors are
sorted by `order` and the last (highest) one supplies background/text colors for the
event label.

Deleting a tag only deletes the `TagDoc`; references to its UUID in events,
connections, or sources are not cleaned up and simply resolve to nothing.

### `SourceDoc`

```rust
pub struct SourceDoc {
    pub id: Uuid,
    pub name: String,
    pub source_id: Option<String>,   // stable external identifier used by plugins
    pub last_synced: Option<DateTime<Utc>>,
    pub default_folder: Option<String>,
    pub tags: HashSet<Uuid>,
}
```

A source named `"Local"` is created automatically if missing. Events always belong to
at least one source (`EventDoc::new`), and can belong to multiple sources; the canvas
draws one lane per visible source and multi-source events get connector lines/dots.

### `FilterState` and `SavedViewDoc`

```rust
pub struct FilterState {
    pub tag_query: String,
    pub name_query: String,
    pub desc_query: String,
    pub show_events: bool,
    pub show_connections: bool,
    pub source_ids: HashSet<Uuid>,   // empty = all sources
    pub partial_conn_match: bool,    // connection if >=2 member events pass filter
    pub graph_horizontal: bool,      // rotate canvas 90° (lanes top→bottom, rows left→right)
}

pub struct SavedViewDoc {
    pub id: Uuid,
    pub name: String,
    pub filter: FilterState,
}
```

`FilterState::show_all()` enables events and connections with empty queries. When a
saved view is active, changes to `self.filter` are auto-saved to its `SavedViewDoc`
after a 1-second debounce.

## Ordering DAG (`src/sort.rs`)

`sort_events(events) -> (ordered_ids, conflict_ids)`:

- Builds directed edges from both fields:
  - `e.before` adds `e.id → before_id`.
  - `e.after` adds `after_id → e.id`.
- Deduplicates edges in a `HashSet`.
- Runs Kahn's algorithm using a min-priority queue keyed by
  `(timed_priority, timestamp_millis, uuid)`:
  - timed events first, earliest timestamp first;
  - untimed events after all timed events;
  - UUID final tie-breaker for deterministic output.
- Any events left with indegree > 0 after the queue drains form `conflict_ids`
  (cycles/unreachable cycle members). The navbar highlights them red; the canvas
  draws conflicts red instead of their lane color.

The left navbar marks events with no edges as `○` (unplaced) and with edges as `●`.
The canvas separately sorts visible *timed* events newest-first and draws DAG edges
for visible `after` relationships between event primary lanes.

## Filtering (`src/filter.rs`)

All text matching is case-insensitive **regex** (`RegexBuilder`), cached in a
thread-local map (cleared above 32 entries). Invalid regexes fall back to lowercase
substring matching. An empty query matches everything.

- `event_visible`:
  1. `show_events` must be true.
  2. Source filter: if `source_ids` is non-empty, event must share at least one source.
  3. Name matches `name_query`; description matches `desc_query` (case-insensitive regex, invalid patterns fall back to an escaped literal match). Both tag and description filter inputs are debounced 400 ms before committing to `FilterState`.
  4. Tag query: if non-empty, matches against a space-joined string of the event's
     tags' full names (e.g. `"A::B A::C"`).
- `connection_visible`:
  1. `show_connections` must be true.
  2. Name/description queries match.
  3. Tag query matches against its full tag names.
  - Source filter is not applied to connections in `connection_visible`.

Tag query examples (because matching is regex against full `::` paths):

| Query | Matches |
|-------|---------|
| `colors::red` | tags containing the path `colors::red` |
| `colors::` | any tag path with the `colors::` prefix |
| `colors::(red\|blue)` | scoped alternatives |
| `red\|blue` | either segment anywhere in the joined tag string |
| `^A$` | anchored exact match against the whole joined tag string |

## Mutations, undo, and redo (`src/app/mod.rs`)

`UndoOp` variants:

- `Event(EventDoc)` — snapshot before mutation; inverse restores snapshot.
- `Connection(ConnectionDoc)` — snapshot before mutation.
- `CreateEvent(Uuid)` / `CreateConnection(Uuid)` — inverse deletes the document and
  returns a delete snapshot op.
- `DeleteEvent(EventDoc)` / `DeleteConnection(ConnectionDoc)` — inverse re-inserts,
  returns create op.
- `Multi(Vec<UndoOp>)` — applies ops in order, reverses inverse list.

`push_undo` clears redo and caps the undo stack at 100 entries. `undo()` pops and
applies an op, pushing the inverse onto redo; `redo()` symmetrically reverses it.

Not all mutations are undoable: creating/updating/deleting events and connections via
`create_event`, `create_connection_with`, `delete_*_id`, `update_event`,
`update_connection`, `delete_tags` (single tag or multi-delete as one `Multi` op), and
`delete_selected` (multi delete as one `Multi` op) push undo ops. Tag style edits and
source/connection-type/saved-view management write directly to BonsaiDB.

Deleting an event or connection does not remove references to it from other documents
(such as connection member sets or ordering edges); dangling UUIDs are simply ignored
by rendering/lookups.

## Plugin import data (`src/plugins/plugin.rs`)

Import types:

```rust
pub struct EventImport {
    pub name: String,
    pub time: Option<DateTime<Utc>>,
    pub tags: Vec<String>,       // tag paths like "youtube::VIDEO_ID"
    pub description: String,
}

pub struct ConnectionImport {
    pub name: String,
    pub tags: Vec<String>,
    pub event_names: Vec<String>, // resolved against events in this import
}

pub struct ImportData {
    pub source_name: String,
    pub source_id: String,        // matches existing SourceDoc.source_id
    pub events: Vec<EventImport>,
    pub connections: Vec<ConnectionImport>,
}
```

Pipeline methods on `App`:

- `import_from_plugin(data, plugin_id)` — single-source import:
  - Finds or creates `SourceDoc` with matching `source_id`; stamps `last_synced` and
    adds `plugin::<plugin_id>` tag to the source.
  - For events: existing events in that source are matched by cloned name; existing
    ones have `time`, `description`, `tags` overwritten. New events are inserted and
    counted. Tag paths are resolved via `find_or_create_tag`.
  - Connections: all are inserted as new `ConnectionDoc`s using the first available
    connection type; `event_names` resolve to event UUIDs via this import's map.
- `import_from_plugin_multi(all_data, plugin_id)` — two-pass import for multiple
  logical sources (YouTube authors): pass 1 creates/updates sources and events across
  all `ImportData`, matching existing events by `(source_id, name)` and overwriting
  `time`, `description`, `tags` (new events are counted). Builds one shared
  event-name → UUID map so connections can reference events from other sources in
  pass 2. Existing connections with the same name and resolved event set are updated
  (type + tags) instead of duplicated; new ones are counted. Stamps plugin tag +
  `last_synced` on all involved sources.

Import counts returned are `(events_added, connections_added)` (new items only).
