# Plugins, workers, and proxy pool

Built-in plugin details are split into individual pages:

- [TXT source](txt-source.md) — plain-text file importer
- [YouTube comments](yt-comments.md) — video comments via YouTube Data API v3
- [GSMArena](gsmarena-api.md) — phone catalog scraper, local cache, spec→tag rules
- [Aukro Phones](aukro-phones.md) — aukro.cz phone auction listings, hourly sync, standalone scheduler

View plugins (canvas UI injectors, no data import):

- **Star plugin** (`plugins/star_plugin/mod.rs`) — per-row ★/✕ quick-action buttons that toggle `star`/`useless` tags
- **Aukro Price axis** (`plugins/aukro_price_axis/mod.rs`) — shows `price+cheapest_shipping Kč` per event row; toggle `show_price_axis`
- **Aukro Watchers axis** (`plugins/aukro_watchers_axis/mod.rs`) — shows 👁watchers/🔨bidders per event row; toggle `show_watchers_axis`

## Two plugin kinds

| Kind | Trait | Registered in | Purpose |
|------|-------|---------------|---------|
| Source | `SourcePlugin` | `plugins::all()` | Import data, optionally decorate event nodes |
| View | `ViewPlugin` | `plugins::all_view_plugins()` | Inject per-row UI into the canvas; no data |

The canvas does **not** know specific plugin names. It queries all registered plugins each frame.

## SourcePlugin API (`src/plugins/plugin.rs`)

Every import plugin implements `SourcePlugin: Send + Sync`:

```rust
pub trait SourcePlugin: Send + Sync {
    fn name(&self) -> &str;
    fn plugin_id(&self) -> &str;
    fn description(&self) -> &str { "" }
    fn readme(&self) -> &str { "" }
    fn import_kind(&self) -> ImportKind { ImportKind::File }
    fn file_extensions(&self) -> &[&str] { &[] }

    // File plugins
    fn import(&self, _path: &Path) -> Result<ImportData, String> { Err(...) }

    // URL plugins: draw UI each frame; return (Some(query) to trigger import, save_settings?)
    fn render_url_ui(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        _ctx: &PluginCtx,
    ) -> (Option<String>, bool) { ... }

    fn import_url(
        &self,
        _url: &str,
        _settings: &HashMap<String, String>,
    ) -> Result<Vec<ImportData>, String> { Err(...) }

    // Restore a worker after app restart; false if not supported
    fn try_respawn(&self, _name: &str, _args: &str, _ctx: &PluginCtx) -> bool { false }

    // Canvas decoration: called per visible event row to describe node overlays.
    fn event_decorations(
        &self,
        _ev: &EventDoc,
        _tags: &[TagDoc],
        _now: DateTime<Utc>,
    ) -> Vec<EventDecoration> { vec![] }
}
```

### NodeStyle and event_decorations

A source plugin can customize the visual appearance of its event circles via two complementary methods:

**`node_style()`** — override the circle's fill color and/or radius:

```rust
fn node_style(
    &self,
    _ev: &EventDoc,
    _tags: &[TagDoc],
    _now: DateTime<Utc>,
) -> Option<NodeStyle> { None }

pub struct NodeStyle {
    pub fill: Option<egui::Color32>,  // None = use source color
    pub radius_scale: f32,            // 1.0 = default radius
}
```

**`event_decorations()`** — overlay effects drawn *on top of* the circle:

```rust
pub enum EventDecoration {
    /// Horizontal strikethrough line through the circle.
    Strikethrough { color: egui::Color32 },
    /// Concentric border ring around the circle.
    Ring { width: f32, color: egui::Color32 },
    /// Small text/emoji drawn above the circle.
    Icon { glyph: &'static str, color: egui::Color32 },
}
```

Both are called per visible event frame. `node_style` is applied before `circle_filled`; decorations are drawn after. Priority: `is_sel` (white) > `is_conflict` (red) > `node_style.fill` > source color.

**Aukro example:** ended auctions (`ev.time < now`) → red fill via `node_style`; auctions with 5+ bids → `radius_scale: 1.2`.

**`decorate_global()`** — opt in to decorate **all** events, not just events from this plugin's source:

```rust
fn decorate_global(&self) -> bool { false }
```

When `true`, `event_decorations()`, `node_style()`, and `event_thumbnail_url()` are called for every visible event each frame, regardless of `ev.sources`. Use this for tag-driven styling.

**`event_thumbnail_url()`** — return a thumbnail image URL for an event (canvas displays it as an inline image):

```rust
fn event_thumbnail_url(
    &self,
    _ev: &EventDoc,
    _all_tags: &[TagDoc],
) -> Option<String> { None }
```

Only called when `decorate_global()` returns `true`. `all_tags` is the full tag list; filter by `ev.info.tags` to find matches. The canvas fetches the image in a background thread, decodes it with the `image` crate, and renders it below the event label when `FilterState::show_yt_thumbnails` is on. Click on the thumbnail opens a URL derived from the event's tags.

**YouTube example:** `YtCommentsPlugin` sets `decorate_global() -> true` and returns `https://img.youtube.com/vi/<id>/mqdefault.jpg` for events tagged `youtube::video::<id>`.

- `PluginCtx<'a>` provides `workers: &WorkerRegistry`,
  `project_path: &Path`, and `import_queue: &ImportQueue`.
- `state` passed to `render_url_ui` is the project's persisted `plugin_settings`
  map (`plugin_settings.json`). Convention: plugin-scoped keys such as
  `plugin_id::field`; UI-only tab state uses `plugin_id::_tab`.
- `import_kind` is `ImportKind::File` or `ImportKind::Url`.
- Data types are `ImportData`, `EventImport`, `ConnectionImport` (see
  [data-model.md](../data-model.md#plugin-import-data-srcpluginspluginrs) for fields and
  the import pipeline).

## ViewPlugin API (`src/plugins/plugin.rs`)

A `ViewPlugin` injects per-row UI elements into the canvas (no data import). Registered separately from source plugins.

```rust
pub trait ViewPlugin: Send + Sync {
    fn name(&self) -> &str;
    /// Width (px) of the axis column this plugin reserves in the left margin.
    /// Return 0 when disabled (e.g. based on FilterState).
    fn axis_width(&self, _filter: &FilterState) -> f32 { 0.0 }
    /// Draw per-event-row UI. Called once per visible row each frame.
    /// Return Some(ViewAction) to request a tag mutation; None otherwise.
    fn draw_row(&self, painter: &egui::Painter, ctx: ViewDrawCtx) -> Option<ViewAction>;
}

pub struct ViewDrawCtx<'a> {
    pub ev: &'a EventDoc,
    pub tags: &'a [TagDoc],
    pub node_pos: egui::Pos2,  // centre of the event's circle
    pub node_r: f32,           // radius of the event's circle
    pub axis_x: f32,           // left edge of this plugin's reserved column (0 = disabled)
    pub axis_w: f32,           // width of this plugin's reserved column
    pub click: Option<egui::Pos2>,  // primary-click position this frame, if any
}

pub enum ViewAction {
    /// Find or create tag at `tag_path` and toggle it on `event_id`.
    ToggleTag { event_id: Uuid, tag_path: String },
    /// Remove tag at `tag_path` from `event_id` if present.
    RemoveTag { event_id: Uuid, tag_path: String },
}
```

The canvas calls each registered view plugin's `draw_row` after drawing the event node. At most one `ViewAction` is applied per frame (first plugin wins). The app resolves the tag path (creating missing nodes) and saves the event.

**Example — Star plugin** (`plugins/star_plugin/mod.rs`):
- `axis_width`: returns `24.0` when `filter.show_star_axis` is true, else `0.0`.
- `draw_row`: draws a ★ (filled if `star` tag present, outline otherwise) and an ✕ button (only if `useless` tag is active). Clicking ★ returns `ToggleTag { tag_path: "star" }`; clicking ✕ returns `RemoveTag { tag_path: "useless" }`.
- The ⭐ Star axis toggle is exposed in the Views panel (`src/app/right_panel.rs`) and stored in `FilterState.show_star_axis`.

## Registration

Plugin sources live under `plugins/<name>/` and are included into the crate in
`src/plugins/mod.rs` using `#[path = "../../plugins/<name>/mod.rs"]`. `plugins::all()`
returns a fresh `Vec<Box<dyn SourcePlugin>>` with the active instances. `plugins::all_view_plugins()` returns `Vec<Box<dyn ViewPlugin>>`. Register a new
plugin by adding its module include and `Box::new(...)` entry in the appropriate function; the Plugins panel automatically lists source plugins.

## Adding a source plugin — checklist

1. Create `plugins/my_plugin/mod.rs` and `README.md` (embedded via `include_str!`).
2. Add `"my_plugin"` to `BUILTINS` in `build.rs` to prevent the build script from treating it as an external plugin.
3. Implement `SourcePlugin`:
   - File plugin: return `ImportKind::File`, extensions, implement `import`.
   - URL plugin: return `ImportKind::Url`, implement `render_url_ui` and
     `import_url`. Use `state.entry("my_plugin::_field".into())` for persistent
     inputs; return `save = true` when settings should be saved.
   - Long-running network work should spawn a worker through `ctx.workers.spawn`
     and push `ImportData` into `ctx.import_queue` instead of blocking the UI.
   - Optionally implement `event_decorations()` to annotate event nodes in the canvas (e.g. strikethrough for ended auctions).
4. If workers should survive app restart, implement `try_respawn` parsing the same
   JSON `spawn_args` you pass to `workers.spawn`.
5. Register in `src/plugins/mod.rs`: add `#[path ...]` module and `Box::new(...)` in `all()`.
6. Add tests (pure parsing/logic; mark network tests `#[ignore]`).
7. Document user behavior in `plugins/my_plugin/README.md` and add a page under
   `ai_dev/docs/plugins/` linked from this index.

## Adding a view plugin — checklist

1. Create `plugins/my_view/mod.rs`.
2. Add `"my_view"` to `BUILTINS` in `build.rs`.
3. Implement `ViewPlugin` (no data import, only canvas drawing).
   - Use `axis_width()` to reserve left-margin space (can be conditional on `FilterState`).
   - Use `draw_row()` with `egui::Painter` calls; use `ctx.click` to detect interaction.
   - Return `Some(ViewAction)` to mutate a tag; the app handles persistence.
4. Register in `src/plugins/mod.rs`: add `#[path ...]` module and `Box::new(...)` in `all_view_plugins()`.
5. If the plugin has a UI toggle, add a `bool` field to `FilterState` in `src/model.rs`
   (with `#[serde(default)]`) and wire it in `layout_changed_vs()`, `Default`, and `right_panel.rs`.

## Import pipeline overview

- UI panels call plugin APIs and then either:
  - `App::import_from_plugin(data, Some(plugin_id))` for a single
    `ImportData` (used by File imports), or
  - `App::import_from_plugin_multi(Vec<ImportData>, plugin_id)` for URL plugins that
    return multiple logical sources (YouTube authors, etc.).
- Background workers push `(plugin_id, ImportData)` into `import_queue`; the main
  frame loop drains the queue and calls `import_from_plugin` for each item, then
  reloads once.
- Imported sources are matched by `SourceDoc.source_id == ImportData.source_id`; if
  missing, a `SourceDoc` is created. Sources receive `last_synced = now` and the tag
  `plugin::<plugin_id>`.
- Tag paths in events/connections are resolved/created via `find_or_create_tag`.
- Events and connections creation/lookup details differ between single and multi
  import; see [data-model.md](../data-model.md#plugin-import-data-srcpluginspluginrs).

## Workers (`src/plugins/workers.rs`)

`WorkerRegistry` is an `Arc<Mutex<...>>` cloneable handle used by the app and plugins.

- `WorkerInfo` (serializable for persistence): UUID `id`, `name`, `plugin_id`,
  `status`, `message`, `created_at`, `spawn_args` (plugin-defined JSON string),
  timestamped `log` (capped at `MAX_LOG = 500` per worker).
- `WorkerStatus`: `Running`, `Paused(reason)`, `Done`, `Error(msg)`, `Cancelled`.
  `is_active()` is true for Running/Paused.
- `WorkerRegistry::spawn(name, plugin_id, spawn_args, closure)`:
  - rejects spawning if an active worker with the same name exists (returns false);
  - creates a thread and a `WorkerHandle`; if `start_paused` is set (restore path),
    the thread blocks until first Resume before running the closure.
- `send_cmd(id, WorkerCmd::{Pause, Resume, Cancel})` sends through a bounded
  `sync_channel(8)` (non-blocking `try_send`).
- `poll()` drains update channel messages into `WorkerInfo` status/message/log; called
  each frame and from the Workers panel.
- `active_infos()`, `infos()`, `remove_done()`, `set_start_paused(bool)`.
- `WorkerHandle` methods used by worker code:
  - `log`, `message` (also updates current status line), `error`, `done`;
  - `poll()` non-blocking check for Cancel/Pause (returns true if cancelled; Pause
    blocks until resume);
  - `block_until_resume(reason)`, `self_pause(msg)`,
    `self_pause_with_wakeup(msg, closure)` (checks cancel/resume every 500 ms and
    wakes when closure returns true);
  - all report updates back to registry through channels.

Restart flow: on exit with `restart_workers_on_startup`, active workers' `WorkerInfo`
are written to `active_workers.json`. On next launch, app looks up the plugin by
`plugin_id` and calls `try_respawn(name, spawn_args, ctx)` with the registry in
start-paused mode. Currently only the GSMArena plugin implements `try_respawn`.

## Proxy pool (`src/plugins/proxy.rs`)

A process-global `ProxyPool` (`OnceLock<Arc<Mutex<ProxyPool>>>`) manages rotating
outbound proxies for scraper plugins, persisted to `proxy.sqlite` via sqlx SQLite.

Data structures:

- `ProxyEntry`: `url`, `in_use`, `last_used`, `sources` (source IDs that supplied
  it), `error_count`, `score`, `broken`, `connected`.
- `SourceStats`: `imported`, `success`, `errors`, `broken`; `rate()` = success /
  (success + errors), default 1.0 when no attempts.
- `ProxyListSource`: `url`, `prefix`, `enabled`, `interval_mins` (default 1440,
  alias `interval_hours`), `last_fetched`.

Selection (`request()`):

- Returns `NoProxy` if disabled or empty.
- Otherwise picks an entry that is not `in_use`, not `broken`, and whose `last_used`
  is older than `min_rest_secs` (default 24h). Ranks by maximum success rate among
  its `sources`, tie-break older `last_used` first.
- Marks chosen entry `in_use` and stamps `last_used`, returns `Proxy(url)`.
- If no candidate exists returns `AllInUse`.
- `release(url)` clears `in_use`, stamps `last_used`, increments `wake_count`
  (worker wake-up signal), persists update.
- `report_error(url)` increments error count/score (min -10); marks `broken` at
  >= 5 errors (count keeps incrementing); updates per-source stats.
- `report_success(url)` marks `connected` and updates source stats.
- `resolve_auto(auto_url, working_url)` replaces an `auto://` entry with the concrete
  protocol URL that worked.

Persistence:

- SQLite file `proxy.sqlite` in project directory, WAL mode.
- Tables: `pool_config` (id=1, enabled, min_rest_hours), `proxies`, `proxy_sources`
  (url+source_id), `source_stats` (source_id PK), `list_sources`.
- Writes are queued through a global `SyncSender<DbOp>` (capacity 50,000) to a
  background "proxy-db" writer thread that batches ops in a transaction and opens
  its SQLite pool lazily on the first write. `load(path)` reads state into the global
  pool; if `path` differs from the writer's current database (project switch), the
  old writer is closed and a new one is started for the new project.
- `save(path, enabled, Vec<String>)` updates enabled + replaces proxies preserving
  per-URL stats/sources when possible.
- `merge(path, proxies)` adds new URLs without removing existing ones.
- `parse_proxy_list` parses lines, skips blank/`#` comments, validates `host:port`,
  accepts schemes `socks5://`, `socks4://`, `http://`, `https://`, `auto://`; bare
  `host:port` gets `auto://` (or supplied prefix).
- `fetch_list_source` / `check_auto_fetch`: downloads list URLs with `ureq` on a
  background thread, parses with the source prefix, deduplicates against pool,
  updates `last_fetched`, source stats, and adds proxies. `check_auto_fetch` runs
  every frame from the app update loop and spawns due fetches when proxy rotation is
  enabled.
- `source_id_for_url(url)` = `<domain>_<hash32>` stable per list URL.
- `wake_count` is used as a coarse version counter by UI cache and waiting workers.
