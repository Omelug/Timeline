# Plugin Tag Decorations + YouTube Thumbnails

**Date:** 2026-12-30

## Scope

Two related features:

1. **Global tag-based decoration** — SourcePlugins can opt in to decorate *any* event (not just events owned by their source), driven by tag matching.
2. **YouTube video import + inline thumbnails** — New "Video" import mode in the YT plugin; events with `youtube:video::<id>` tag show a thumbnail image in the canvas below their label.

---

## Part 1: Global tag-based decoration

### Problem

`event_decorations()` and `node_style()` on `SourcePlugin` are today only called for events where `ev.sources` contains a source belonging to that plugin. A plugin cannot visually affect events it doesn't own.

### Solution

Add an opt-in method to `SourcePlugin`:

```rust
fn decorate_global(&self) -> bool { false }
```

Default `false` → no behavior change for existing plugins.

**Canvas change (`src/app/canvas.rs`):**

Before the per-row event loop, build:
```rust
let global_plugins: Vec<&dyn SourcePlugin> = all_src_plugins.iter()
    .filter(|p| p.decorate_global())
    .map(AsRef::as_ref)
    .collect();
```

Inside the event node loop, after the existing source-specific decorations block, add a second pass:

```rust
for plugin in &global_plugins {
    for dec in plugin.event_decorations(ev, &self.tags, now) { ... }
    // node_style: only applied if source-specific style is None
}
```

Priority for `node_style`: source-specific > global > source color. `event_decorations`: all decorations are additive (source-specific AND global both drawn).

**Files touched:** `src/plugins/plugin.rs`, `src/app/canvas.rs`

---

## Part 2: YouTube video import + inline thumbnails

### 2a. Import mode

`render_url_ui` gains a Comments/Video toggle (stored as `"yt_comments::_mode"` in plugin state, default `"comments"`).

**Video import** (`import_url` when mode is `"video"`):
- Fetch video title from OG meta tag: `GET https://www.youtube.com/watch?v={id}`, regex-extract `<meta property="og:title" content="...">`, decode basic HTML entities. No API key needed.
- If API key is present, prefer the existing `fetch_video_title` API path.
- Create one `ImportData` with one `EventImport`:
  - `name` = video title
  - `tags` = `["youtube:video::{video_id}"]`
  - `description` = `"https://youtube.com/watch?v={video_id}"`
  - `source_id` = `"yt_video"` (single shared source for all video events)

### 2b. Thumbnail URL method

New optional method on `SourcePlugin`:

```rust
fn event_thumbnail_url(
    &self,
    _ev: &EventDoc,
    _tags: &[TagDoc],
) -> Option<String> { None }
```

YT plugin sets `decorate_global() -> true` and implements:
```rust
fn event_thumbnail_url(&self, _ev: &EventDoc, tags: &[TagDoc]) -> Option<String> {
    // Find tag matching "youtube:video::<id>"
    tags.iter()
        .find(|t| t.full_name matches "youtube::video::*")
        .map(|t| format!("https://img.youtube.com/vi/{}/mqdefault.jpg", video_id_from_tag(t)))
}
```

Thumbnail URL is deterministic from the tag — no extra HTTP call.

### 2c. Texture cache

**New types in `src/app/mod.rs`:**

```rust
pub(super) enum ThumbnailPending {
    Fetching,
    Ready { w: u32, h: u32, bytes: Vec<u8> },
    Failed,
}
```

**New fields on `App` (non-wasm only):**

```rust
thumbnail_pending: Arc<Mutex<HashMap<String, ThumbnailPending>>>,
thumbnail_handles: HashMap<String, egui::TextureHandle>,  // main-thread only
```

**Flow during canvas draw:**
1. Query global plugins for `event_thumbnail_url(ev, tags)`.
2. For each URL found:
   - `thumbnail_handles` contains it → draw
   - `thumbnail_pending` contains `Ready` → `ctx.load_texture()`, move to `handles`, draw
   - `thumbnail_pending` contains `Fetching` → draw nothing (loads next frame)
   - Not present → insert `Fetching`, spawn `std::thread` using `ureq` + `image` crate to fetch+decode JPEG, store `Ready` or `Failed` into `thumbnail_pending`

**New dep (non-wasm):** `image = { version = "0.25", default-features = false, features = ["jpeg"] }`

### 2d. Canvas rendering

**New `FilterState` field:** `show_yt_thumbnails: bool` (default false, `#[serde(default)]`).

When `show_yt_thumbnails` is true: `step = 90.0` instead of `34.0` in `draw_timeline`. All rows get the same larger step — simple, no variable-height refactor.

**Thumbnail rect** (vertical mode only, not horizontal):
- Left edge: same x as event label (`slot_center(rightmost_col) + node_r + label_gap`)
- Top edge: `node_pos.y + 10.0` (just below label)
- Size: 99 × 56 px (16:9 at 56px height)

**Click handling:** if `click` falls within the thumbnail rect, extract YouTube URL from the event's `description` field and call `painter.ctx().open_url(egui::output::OpenUrl { url, new_tab: true })`.

**`layout_changed_vs`** must include `show_yt_thumbnails` (changing it alters step → row offsets change).

### 2e. Views panel toggle

Add `show_yt_thumbnails` toggle to `src/app/right_panel.rs` in the Views section, next to other axis toggles. Only visible when at least one event with a `youtube:video::` tag is visible (or unconditionally — simpler, ponytail choice: unconditional).

---

## Files changed

| File | Change |
|------|--------|
| `src/plugins/plugin.rs` | +`decorate_global()`, +`event_thumbnail_url()` on `SourcePlugin` |
| `src/app/canvas.rs` | global plugin decoration pass; thumbnail fetch/draw logic |
| `src/app/mod.rs` | +`thumbnail_pending`, +`thumbnail_handles` on `App` |
| `src/model.rs` | +`show_yt_thumbnails` on `FilterState`, update `layout_changed_vs` and `Default` |
| `src/app/right_panel.rs` | +toggle for `show_yt_thumbnails` |
| `plugins/yt_comments/mod.rs` | +Video tab, +`decorate_global`, +`event_thumbnail_url`, +OG title fetch |
| `Cargo.toml` | +`image` dep (non-wasm, jpeg only) |
| `ai_dev/docs/plugins/README.md` | document new API methods |
| `ai_dev/docs/ui.md` | document thumbnail toggle |

---

## Out of scope

- Variable row heights per event (uniform step increase is enough)
- Horizontal mode thumbnails (vertical mode only)
- Thumbnail size configuration (56×99 fixed is sufficient)
- Caching thumbnails to disk (in-memory per session is enough)
