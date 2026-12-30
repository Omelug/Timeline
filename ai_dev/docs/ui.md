# UI

> In the WASM web build, the **Open Project…**, **Plugins** and **Workers** tabs/actions
> are hidden; see [web-export.md](web-export.md). structure and interactions

The UI is built with egui immediate-mode panels. `App::update` draws the top bar and
then the active tab's panels.

## Top bar (`src/app/top_bar.rs`)

`TopBottomPanel::top("top")` contains:

- Project name (or `[TEST] scenario name` while a test runner is active).
- **Open Project…** folder picker (`rfd`).
- Tabs: **Timeline** (`Tab::File`), **Tags**, **Connections**, **Sources**,
  **Plugins**, **Workers**.
- In Timeline tab: **Views** toggle (opens saved-views/add/view list in right panel).
- Right-aligned **⚙** button toggling the Settings window.

## Timeline tab layout

Three regions when `Tab::File` is active:

```
[Top bar]
┌──────────────┬────────────────────────────┬──────────────────┐
│ Left navbar  │  Timeline canvas           │ Right panel      │
│ filters,     │  (custom egui Painter)     │ add/edit/views/  │
│ sources,     │                            │ multi-select +   │
│ lists        │                            │ markdown preview │
└──────────────┴────────────────────────────┴──────────────────┘
```

### Left navbar (`src/app/navbar.rs`, `SidePanel::left("navbar")`, default 220 px)

- Filter fields: tag query (debounced 400 ms, Enter commits immediately), name query,
  description query (debounced 400 ms, Enter or losing focus commits immediately).
- Toggles: `Events`, `Conn.` (connections), `partial` connection matching, layout
  orientation `↕` vertical / `↔` horizontal.
- **Sources** list with checkboxes (max height 150). Source membership is tracked with
  `filter.source_ids` (empty means all) and `all_sources_unchecked` for the special
  "all unchecked" state. Clicking a source name selects it in Sources context.
  While a source is selected, Space toggles its shown checkbox and ↑/↓ selects the
  adjacent source (scrolling it into view) without falling through to Events.
- **Events** list: `+` opens Add Event in right panel. Rows are lazily rendered
  (`show_rows`) with:
  - `○` unplaced (no ordering edges) / `●` placed prefix;
  - conflict events highlighted red;
  - optional tag colors from highest-priority visible tag with colors;
  - Ctrl+click multi-select, Shift+click range select, Enter/click select.
- **Connections** list: `+` opens Add Connection; `⋯` marks connections with fewer
  than 2 events, `↔` otherwise; same selection behavior.
- Arrow Up/Down navigates selected event/connection and requests canvas scrolling to
  the event (`scroll_to_event`). If only a source is selected instead, arrows stay in
  the Sources list. Selecting an event/connection (including by clicking the canvas or
  following a markdown `event://` link) clears `selected_source`, and event/connection
  selection takes priority over a stale source selection for arrow navigation.

### Timeline canvas (`src/app/canvas.rs`, center `CentralPanel`)

The center panel contains a two-axis `ScrollArea` with id `timeline_canvas` and
`auto_shrink([false, false])`. If all sources are unchecked, it shows a hint label
instead.

The canvas is painted manually with `egui::Painter`:

- **Cache rebuild** (`rebuild_timeline_cache`) runs only when `data_version` or
  `filter` changes:
  1. Visible events with `time.is_some()` sorted **newest first** by timestamp, with
     UUID tie-break. Untimed events are excluded from the canvas.
  2. Visible source set from `filter.source_ids` / all-unchecked state.
  3. Route each visible event row to each visible source it belongs to, or to the
     orphan bucket if it has none.
  4. Visible connections with `>= 2` events, applying `connection_visible` or
     `partial_conn_match` (≥ 2 visible member events).
  5. `graph_layout::assign_cols` assigns compact columns (lanes) for source,
     orphan, and connection lanes. Lanes occupy a column from their first to last
     row; columns are reused once the previous lane ends (`col_end < first`), earlier
     input priority wins ties. Sources are ordered first, then orphan, then
     connections.
  6. Cache per-row primary lane, sorted/deduped source columns, source/connection
     colors, event→sources map, and DAG edges (`ev.after` predecessor→event when
     different primary lanes), so drawing only does lookups per frame.
- **Geometry**: `slot_gap = 20`, `step = 34`, `node_r = 7`, `pad = 10`,
  `header = 80` with lanes / `20` without; label gap 8. Vertical mode puts lanes in
  columns and rows top→bottom; horizontal mode rotates the axes (rows left→right,
  lanes top→bottom, rotated labels).
- **Rendering** (virtualized to visible rows/slots):
  - Source lane vertical lines in per-source colors (`LANE_COLORS`, indexed by
    full `self.sources` order via `source_color_map`, not visible source order or
    column), so toggling Sources never changes a source's timeline color.
  - Orphan lane grey line.
  - Connection lanes: header label + colored lane line + dots at member rows +
    connector from event node to connection dot + clickable header selection.
  - DAG edges as cubic Béziers between event primary lanes (alpha ~100).
  - Event nodes with labels; multi-source events draw a connector between their
    source dots. Events with no time/edges are dimmed if drawn; conflicts are red.
  - Selection highlighted white ring; selecting dims unrelated source lanes,
    connections, and events (multiplier 0.3).
  - Clicking a node/label/connection header selects it; Ctrl+click toggles
    multi-selection. `scroll_to_event` centers the event and clears itself.
- Rendering is clipped and only draws rows/slots intersecting the visible clip rect.

### Right panel (`src/app/right_panel.rs`, `SidePanel::right("right_panel")`)

Content is inside `ScrollArea::both().auto_shrink([false, true])`:

- Both scroll axes are intentionally enabled even though the panel does not scroll
  sideways normally. egui's ScrollArea with only vertical scrolling expands its width
  to fit overflowing content (e.g. wide markdown tables), which would otherwise grow
  the SidePanel and its persisted `PanelState` width. With both axes enabled and
  horizontal `auto_shrink = false`, panel width stays fixed and wide content scrolls
  or clips.
- Width is controlled by `right_panel_width` (initial 320). A persisted egui
  `PanelState` is forced back to this stored width when the resize handle is not
  being dragged (including after narrow-window clamping), and updated only during an
  active resize drag. This prevents content width and window-size changes from
  permanently resizing the panel.

Right panel contents depend on state, in priority order:

1. **Add Event** — name, optional specific date/time (date picker + hour/minute drag
   values), markdown description, Create/Cancel. Save keybind also creates when name
   is non-empty.
2. **Add Connection** — name, dynamic connection type selection, event search with
   keyboard navigation/Enter and list, description, Create (requires name and type) /
   Cancel.
3. **Views** — save current filter as a named `SavedViewDoc`, select/delete saved
   views. Active view saves filter changes after a 1-second debounce.
4. **Multi-selection summary** — counts events/connections, Delete all (undoable as
   one `Multi` op), Clear selection.
5. **Event editor**:
   - Name, collapsible markdown Description, Save/Delete (keybinds also work).
   - Sources section: remove sources, search/add with red background when no match,
     ↑↓ navigation + Enter, clickable suggestions.
   - Time section: date picker + hour/minute, Set time / Clear; displays current time.
   - Ordering section: "Comes after" and "Comes before" lists with remove buttons
     and search pickers (red no-match background, ↑↓ + Enter, click).
   - Tags section: current tags with remove, text entry for existing/new `a::b::c`
     path with autocomplete suggestions (↑↓ navigation; Enter/`+` confirms selected
     suggestion or typed path). This implements the requested tag autocomplete and
     Enter-to-confirm behavior.
   - Markdown Preview.
6. **Connection editor**:
   - Name, type selector, collapsible description, Save/Delete.
   - Events in connection list (sorted by event time) with remove and search picker
     (red background on no match, ↑↓ + Enter, click).
   - Tags with autocomplete/Enter confirmation (same behavior as events).
   - Markdown Preview.
7. **No selection** hint.

#### View panel — axis toggles and event list

The right panel's **Views** mode includes axis toggles (rendered in `right_panel.rs`):

| Toggle | FilterState field | Plugin |
|--------|-------------------|--------|
| ⭐ Star axis | `show_star_axis` | `star_plugin` |
| 💰 Price axis | `show_price_axis` | `aukro_price_axis` |
| 👁 Watchers axis | `show_watchers_axis` | `aukro_watchers_axis` |
| 🎬 YT Thumbnails | `show_yt_thumbnails` | `yt_comments` (global decorator) |
| 📋 Event list | `show_event_list` | (built-in, not a view plugin) |

Each toggle writes directly to `self.filter` after the draft is confirmed (no debounce). `layout_changed_vs` includes all flags so layout rebuilds when any is toggled.

**YT Thumbnails toggle:** when enabled, the canvas row step increases from 34 px to 90 px, and events tagged `youtube::video::<id>` display a 99×56 px thumbnail below their label. Thumbnails are fetched from `img.youtube.com` in a background thread (`fetch_thumbnail_bytes` in `canvas.rs`), decoded as JPEG via the `image` crate, and cached in `App::thumbnail_handles` (main thread) / `App::thumbnail_pending` (shared with fetch threads). Clicking a thumbnail opens `https://youtube.com/watch?v=<id>` in a new browser tab. Only works in vertical mode.

**Event list** (`render_event_list` in `right_panel.rs`):

Renders a reorderable list of all visible timeline events (same filter as the canvas). Events appear sorted by time (newest first), with timeless events appended alphabetically. Each row shows a drag handle (`⠿`) and the event name (truncated to 24 chars with `…`).

Drag semantics:
- Dragging a row to a new position calls `apply_list_reorder(ordered_ids, src_idx, dst_idx)`.
- If `src == dst` or the effective position is unchanged, the call is a no-op.
- Otherwise the moved event's intra-list ordering edges (before/after entries that point to other events in this list) are cleared, then `moved.before` is set to `{successor_id}` and `successor.after` gains `moved_id`. This creates a DAG constraint that the canvas will respect on the next layout rebuild.
- No cycle detection is performed; the topological sort silently handles cycles by leaving conflicting events in their existing order.

Persistence: ordering edges are stored in `EventDoc.before` / `EventDoc.after` (HashSet<Uuid>) in BonsaiDB, so they survive app restarts. The list itself is not stored separately.

#### Markdown preview and links

`show_markdown_with_links`:

- `Ctrl+F` toggles an in-panel search bar (Escape closes, shows match count or red
  "no match", lists matching lines in a scrollable snippet area).
- Special markdown links matching `[text](event://Name)` or `[text](tag://path)` are
  rendered as clickable links/buttons above the preview. Clicking `event://` selects
  the event with that exact name; clicking `tag://` sets `filter.tag_query`.
- Special links are stripped to plain `text` before feeding markdown to
  `egui_commonmark` so they do not open the OS browser.
- Preview uses `CommonMarkViewer` with cached `CommonMarkCache`; max width is clamped
  to available panel width.

## Other tabs

### Tags (`src/app/tags.rs`)

Central panel showing tags with a **Tree/List toggle** next to the search field
(`App.tag_view_tree`, default tree), capped at `MAX_RENDERED = 300` visible rows.
- **Tree view**: hierarchical tree derived from `TagDoc.prefix`, leaf names indented
  by depth, siblings sorted alphabetically by name (case-insensitive; `TagDoc.order`
  is ignored). No per-row action buttons — only a small collapse/expand arrow
  (`▾`/`▸`) on nodes with children (collapsed IDs in `App.tag_tree_collapsed`).
  Missing parent references or malformed cyclic prefixes fall back to roots.
- **List view**: flat full `::` path names sorted by `TagDoc.order`
  (lowest → highest priority), with per-row Style (`✏`) and Delete (`🗑`) buttons.
  There are no move/reorder arrows (they are intentionally omitted).
- Both views show `(N events M conns)` usage counts, share Ctrl+click/Shift range
  selection via `PanelSel`, Ctrl+A select all visible tags, Delete/Backspace or Delete
  button deletion, and double-click to set `filter.tag_query` and switch to Timeline.
- Keyboard navigation when no text field is focused: `↑`/`↓` select the previous/next
  visible row (scrolling it into view), and in tree view `→` expands / `←` collapses
  the selected node's subtree.
- Search matches full `::` paths; in tree view it includes ancestors as context and
  force-expands all branches while a query is active.
- Tag deletion does not remove UUID references from documents.

### Connections (`src/app/connections.rs`)

Manages `ConnectionTypeDoc`s: add form with name + color, list with color square,
selection/multi-select (`PanelSel`), inline edit name/color, Save/Cancel, per-row
delete and "Delete all" for multi-selection. Deletion does not remove or rewrite
connections using the deleted type.

### Sources (`src/app/sources_panel.rs`)

Manages `SourceDoc`s: `+` create form (name + optional external source_id), collapsible
per-source editor for name, source_id, last synced timestamp (read-only), Save/Delete,
and Tags sub-section (list/remove, add existing or new tag path with autocomplete
suggestions). Deleting a source does not remove UUID references from events.

### Plugins + Proxy (`src/app/plugins_panel.rs`)

Sub-tabs stored in `plugin_settings["_panel::tab"]`:

- **Plugins**: one collapsible per registered `SourcePlugin` with description and
  embedded readme (rendered via CommonMark), then import UI by kind:
  - File plugins: extension hint + **Import…** file dialog → `plugin.import(path)` →
    `import_from_plugin`, result message stored in `import_msg`.
  - URL plugins: `plugin.render_url_ui(ui, &mut plugin_settings, &PluginCtx)` returns
    `(Option<query>, save_settings)`; trigger runs `plugin.import_url(query, settings)`
    synchronously (blocking UI for network calls) → `import_from_plugin_multi`.
- **Proxy**: controls for enabling rotation, min rest hours, status table (url,
  broken/in use/ok/untested, score, last used), proxy list text editor (line list;
  large lists >~500 lines switch to summary mode with button controls), file load
  replace/merge, proxy list sources editor (URL, prefix, enabled, interval minutes,
  manual Download, last fetched + source success statistics). Edits call `proxy::save`,
  `merge`, `set_min_rest_hours`, `set_list_sources`, `fetch_list_source`. Saving proxy
  config resumes workers paused with a "No valid proxy" reason.

### Workers (`src/app/workers_panel.rs`)

Lists `WorkerInfo` entries with colored status badge, name, plugin id, Pause/Resume/
Cancel buttons, current message/error, and collapsible timestamped log (stick to
bottom, max 500 entries). "Clear done" removes inactive worker entries.

### Settings window (`src/app/settings.rs`)

Editable keybind table (Undo, Redo, Save/Create, Delete, Test panel) with click-to-
capture next key (Escape cancels), Reset to defaults, and checkbox "Restart active
workers on startup". Keybind changes are persisted immediately to `keybinds.json`.

### Profiler window (`src/app/mod.rs`)

F12 toggles a small window showing FPS, frame count, and a striped table of timed
sections with avg/max milliseconds (hot > 5 ms highlighted).

## Global shortcuts (`src/keybinds.rs`)

Defaults (`KeybindsConfig::default`):

| Action | Default | Notes |
|--------|---------|-------|
| `undo` | Ctrl+Z | Global |
| `redo` | Ctrl+Shift+Z | Global |
| `save` | Ctrl+S | In editors / add forms |
| `delete` | Delete | Selected item, multi-delete, tag panel |
| `test_panel` | Ctrl+Shift+T | Toggle in-app test panel |

Additional hard-coded shortcuts:

- `Ctrl+A` selects all visible events/connections when no text field has focus
  (tag panel has its own Ctrl+A handling).
- `F12` toggles profiler.
- `Ctrl+F` toggles description preview search in right panel.
- `ArrowUp`/`ArrowDown` navigate navbar lists when no text field focused.
- `Enter` confirms selected item in pickers/tag autocomplete/event name search.
- `Escape` closes description search or cancels keybind capture.

## Selection helpers

- `Selected::{Event(Uuid), Connection(Uuid)}` for main timeline selection.
- `toggle_multi((selected, extra), s)` implements Ctrl-click semantics (removing the
  primary promotes an extra item; clicking primary deselects when no extras).
- `PanelSel` (`primary` + `extra`) implements Ctrl and Shift range selection for
  UUID-keyed list panels (Tags, Connection Types), with `ordered_ids` defining ranges.
