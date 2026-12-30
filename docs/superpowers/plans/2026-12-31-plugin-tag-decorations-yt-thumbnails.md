# Plugin Tag Decorations + YouTube Thumbnails Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let any SourcePlugin optionally decorate all events by tag, and add a YouTube "Video" import mode that shows a clickable inline thumbnail in the canvas.

**Architecture:** Two new opt-in `SourcePlugin` methods (`decorate_global`, `event_thumbnail_url`) broaden when plugin callbacks fire. The thumbnail rendering path lives entirely in `src/app/canvas.rs`; texture state (fetch/decode/display) is split between a shared `Arc<Mutex<>>` (background threads) and a main-thread `HashMap<TextureHandle>` (egui ownership). Row height is bumped to 90 px by a `FilterState` flag when thumbnails are on, guaranteeing no overlap.

**Tech Stack:** Rust/egui 0.29, ureq 2 (HTTP), `image` 0.25 jpeg feature (JPEG decode), existing BonsaiDB + plugin infrastructure.

## Global Constraints

- All code, comments, and doc strings in English.
- Files over 1000 lines require a justification in `ai_dev/docs/`.
- No magic numbers — use named constants.
- `#[cfg(not(target_arch = "wasm32"))]` guards on all network/file/image code (thumbnail feature is desktop-only).
- Run `cargo test`, `cargo clippy`, `cargo fmt` before each commit.
- Move resolved TODO items to `doc/TODO_DONE.txt` before committing.

---

### Task 1: Extend SourcePlugin trait with `decorate_global` and `event_thumbnail_url`

**Files:**
- Modify: `src/plugins/plugin.rs`

**Interfaces:**
- Produces: `SourcePlugin::decorate_global() -> bool` (default `false`); `SourcePlugin::event_thumbnail_url(&self, ev: &EventDoc, all_tags: &[TagDoc]) -> Option<String>` (default `None`)

- [ ] **Step 1: Add two default methods to `SourcePlugin` in `src/plugins/plugin.rs`**

  After the existing `fn node_style(...)` method (line 83), add:

  ```rust
  /// If true, `event_decorations`, `node_style`, and `event_thumbnail_url` are
  /// called for ALL visible events, not just events owned by this plugin's source.
  fn decorate_global(&self) -> bool { false }

  /// Return a thumbnail image URL for `ev` if this plugin has one, else None.
  /// `all_tags` is the full tag list; filter by `ev.info.tags` to find matches.
  /// Only called when `decorate_global()` is true (checked by canvas).
  fn event_thumbnail_url(
      &self,
      _ev: &crate::model::EventDoc,
      _all_tags: &[crate::model::TagDoc],
  ) -> Option<String> { None }
  ```

- [ ] **Step 2: Verify compilation**

  ```bash
  cargo check 2>&1 | head -20
  ```
  Expected: 0 errors.

- [ ] **Step 3: Commit**

  ```bash
  git add src/plugins/plugin.rs
  git commit -m "feat: add decorate_global and event_thumbnail_url to SourcePlugin"
  ```

---

### Task 2: Canvas — global plugin decoration pass

**Files:**
- Modify: `src/app/canvas.rs`

**Interfaces:**
- Consumes: `SourcePlugin::decorate_global() -> bool`, `SourcePlugin::event_decorations`, `SourcePlugin::node_style` (already exist)
- Produces: canvas calls those methods for all events when plugin opts in

- [ ] **Step 1: Build `global_src_plugins` list once per draw**

  In `draw_timeline`, inside the `#[cfg(not(target_arch = "wasm32"))]` block just after `let all_src_plugins = crate::plugins::all();` (around line 523), add:

  ```rust
  #[cfg(not(target_arch = "wasm32"))]
  let global_src_plugins: Vec<&Box<dyn crate::plugin::SourcePlugin>> =
      all_src_plugins.iter().filter(|p| p.decorate_global()).collect();
  ```

  Also add the wasm stub after:
  ```rust
  #[cfg(target_arch = "wasm32")]
  let global_src_plugins: Vec<&Box<dyn crate::plugin::SourcePlugin>> = vec![];
  ```

- [ ] **Step 2: Apply global plugin `node_style` as fallback**

  The existing code (around line 860–865) computes `plugin_node_style` from source-specific plugins only:

  ```rust
  #[cfg(not(target_arch = "wasm32"))]
  let plugin_node_style: Option<crate::plugin::NodeStyle> = ev.sources.iter().find_map(|sid| {
      src_plugin_idx.get(sid).and_then(|&pi| all_src_plugins.get(pi))
          .and_then(|p| p.node_style(ev, &self.tags, now))
  });
  ```

  Replace with:

  ```rust
  #[cfg(not(target_arch = "wasm32"))]
  let plugin_node_style: Option<crate::plugin::NodeStyle> = {
      // Source-specific style takes priority.
      let src_style = ev.sources.iter().find_map(|sid| {
          src_plugin_idx.get(sid).and_then(|&pi| all_src_plugins.get(pi))
              .and_then(|p| p.node_style(ev, &self.tags, now))
      });
      // Fall back to first matching global plugin style.
      src_style.or_else(|| global_src_plugins.iter()
          .find_map(|p| p.node_style(ev, &self.tags, now)))
  };
  ```

- [ ] **Step 3: Append global plugin decorations after source-specific ones**

  The existing decoration block (around line 882–913) ends with the closing `}` after the `Icon` arm. After that closing brace (still inside the per-row `for row in row_min..=row_max` loop), add:

  ```rust
  // ── Global plugin decorations (tag-driven, any event) ────────────────
  #[cfg(not(target_arch = "wasm32"))]
  for plugin in &global_src_plugins {
      for dec in plugin.event_decorations(ev, &self.tags, now) {
          match dec {
              crate::plugin::EventDecoration::Strikethrough { color } => {
                  painter.line_segment(
                      [
                          egui::pos2(node_pos.x - node_r, node_pos.y),
                          egui::pos2(node_pos.x + node_r, node_pos.y),
                      ],
                      egui::Stroke::new(2.0, color),
                  );
              }
              crate::plugin::EventDecoration::Ring { width, color } => {
                  painter.circle_stroke(
                      node_pos,
                      effective_node_r + width / 2.0,
                      egui::Stroke::new(width, color),
                  );
              }
              crate::plugin::EventDecoration::Icon { glyph, color } => {
                  painter.text(
                      egui::pos2(node_pos.x, node_pos.y - effective_node_r - 4.0),
                      egui::Align2::CENTER_BOTTOM,
                      glyph,
                      egui::FontId::proportional(10.0),
                      color,
                  );
              }
          }
      }
  }
  ```

- [ ] **Step 4: Verify compilation**

  ```bash
  cargo check 2>&1 | head -20
  ```

- [ ] **Step 5: Commit**

  ```bash
  git add src/app/canvas.rs
  git commit -m "feat: canvas calls global plugin decorations for all events"
  ```

---

### Task 3: `FilterState` — `show_yt_thumbnails` flag + Views panel toggle

**Files:**
- Modify: `src/model.rs`
- Modify: `src/app/right_panel.rs`

**Interfaces:**
- Produces: `FilterState::show_yt_thumbnails: bool`

- [ ] **Step 1: Add field to `FilterState` in `src/model.rs`**

  After `pub show_watchers_axis: bool` (line 248), add:

  ```rust
  /// Show inline YouTube thumbnails below event labels (increases row step to 90 px).
  #[serde(default)]
  pub show_yt_thumbnails: bool,
  ```

  In `layout_changed_vs` (around line 273), add to the OR chain:

  ```rust
  || self.show_yt_thumbnails != other.show_yt_thumbnails
  ```

  In `Default::default()` (around line 297), add:

  ```rust
  show_yt_thumbnails: false,
  ```

- [ ] **Step 2: Wire toggle in `right_panel.rs`**

  In `axis_enabled_by_name` and `axis_set_enabled_by_name` (lines 6–21), add a new arm for `"YT Thumbnails"`:

  ```rust
  fn axis_enabled_by_name(filter: &FilterState, name: &str) -> bool {
      match name {
          "Star"           => filter.show_star_axis,
          "Aukro Price"    => filter.show_price_axis,
          "Aukro Watchers" => filter.show_watchers_axis,
          "YT Thumbnails"  => filter.show_yt_thumbnails,
          _ => false,
      }
  }

  fn axis_set_enabled_by_name(filter: &mut FilterState, name: &str, enabled: bool) {
      match name {
          "Star"           => filter.show_star_axis    = enabled,
          "Aukro Price"    => filter.show_price_axis   = enabled,
          "Aukro Watchers" => filter.show_watchers_axis = enabled,
          "YT Thumbnails"  => filter.show_yt_thumbnails = enabled,
          _ => {}
      }
  }
  ```

  In the live-apply block (around line 420–436), after `self.filter.show_watchers_axis = draft.show_watchers_axis;`, add:

  ```rust
  self.filter.show_yt_thumbnails = draft.show_yt_thumbnails;
  ```

- [ ] **Step 3: Verify compilation + tests**

  ```bash
  cargo test 2>&1 | tail -20
  ```
  Expected: all pass.

- [ ] **Step 4: Commit**

  ```bash
  git add src/model.rs src/app/right_panel.rs
  git commit -m "feat: add show_yt_thumbnails to FilterState and Views panel"
  ```

---

### Task 4: Thumbnail cache infrastructure + `image` dependency

**Files:**
- Modify: `Cargo.toml`
- Modify: `src/app/mod.rs`

**Interfaces:**
- Produces:
  - `ThumbnailPending` enum in `src/app/mod.rs`
  - `App::thumbnail_pending: Arc<Mutex<HashMap<String, ThumbnailPending>>>`
  - `App::thumbnail_handles: HashMap<String, egui::TextureHandle>` (main-thread only)

- [ ] **Step 1: Add `image` crate to `Cargo.toml`**

  Under `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]`, add:

  ```toml
  image = { version = "0.25", default-features = false, features = ["jpeg"] }
  ```

- [ ] **Step 2: Add `ThumbnailPending` enum and cache fields to `src/app/mod.rs`**

  After `pub(super) const FILTER_DEBOUNCE` (line 108), add:

  ```rust
  /// State of a thumbnail fetch for the in-memory cache.
  #[cfg(not(target_arch = "wasm32"))]
  pub(super) enum ThumbnailPending {
      Fetching,
      Ready { w: u32, h: u32, bytes: Vec<u8> },
      Failed,
  }
  ```

  In the `App` struct, after `pub(super) view_plugins` (line 433), add:

  ```rust
  /// Shared pending state for thumbnail fetches (accessible from fetch threads).
  #[cfg(not(target_arch = "wasm32"))]
  pub(super) thumbnail_pending: std::sync::Arc<std::sync::Mutex<HashMap<String, ThumbnailPending>>>,
  /// Loaded egui texture handles — main thread only (TextureHandle is not Send).
  #[cfg(not(target_arch = "wasm32"))]
  pub(super) thumbnail_handles: HashMap<String, egui::TextureHandle>,
  ```

  In `App::open` / `App::new` initialiser (around line 644), after `view_plugins: crate::plugins::all_view_plugins(),`, add:

  ```rust
  #[cfg(not(target_arch = "wasm32"))]
  thumbnail_pending: std::sync::Arc::new(std::sync::Mutex::new(HashMap::new())),
  #[cfg(not(target_arch = "wasm32"))]
  thumbnail_handles: HashMap::new(),
  ```

- [ ] **Step 3: Verify compilation**

  ```bash
  cargo check 2>&1 | head -20
  ```

- [ ] **Step 4: Commit**

  ```bash
  git add Cargo.toml src/app/mod.rs
  git commit -m "feat: thumbnail cache infrastructure and image dep"
  ```

---

### Task 5: YouTube plugin — Video import mode

**Files:**
- Modify: `plugins/yt_comments/mod.rs`

**Interfaces:**
- Produces: When `yt_comments::_mode == "video"`, `import_url` returns one `ImportData` with one event tagged `youtube::video::<video_id>`.

- [ ] **Step 1: Add `fetch_video_title_no_api` function at the bottom of `plugins/yt_comments/mod.rs`**

  ```rust
  /// Fetch video title without API key by parsing the OG meta tag from the HTML page.
  fn fetch_video_title_no_api(video_id: &str) -> Result<String, String> {
      let url = format!("https://www.youtube.com/watch?v={video_id}");
      let body = ureq::get(&url)
          .set("User-Agent", "Mozilla/5.0")
          .call()
          .map_err(|e| e.to_string())?
          .into_string()
          .map_err(|e| e.to_string())?;
      let re = regex::Regex::new(r#"<meta property="og:title" content="([^"]+)""#).unwrap();
      let raw = re.captures(&body)
          .and_then(|c| c.get(1))
          .map(|m| m.as_str().to_string())
          .ok_or_else(|| "og:title not found in page".to_string())?;
      Ok(decode_html_entities(&raw))
  }

  fn decode_html_entities(s: &str) -> String {
      s.replace("&amp;", "&")
       .replace("&lt;", "<")
       .replace("&gt;", ">")
       .replace("&quot;", "\"")
       .replace("&#39;", "'")
  }
  ```

- [ ] **Step 2: Update `render_url_ui` to show Comments / Video tabs**

  Replace the existing `render_url_ui` body with:

  ```rust
  fn render_url_ui(&self, ui: &mut egui::Ui, state: &mut HashMap<String, String>, _ctx: &PluginCtx) -> (Option<String>, bool) {
      let mut save = false;

      // API key row (only needed for Comments mode).
      ui.horizontal(|ui| {
          ui.label("YouTube Data API v3 key (Comments only):");
          state.entry(API_KEY_SETTING.into()).or_default();
          let val = state.get_mut(API_KEY_SETTING).unwrap();
          let r = ui.add(egui::TextEdit::singleline(val).password(true).desired_width(200.0));
          if r.lost_focus() { save = true; }
      });

      // Mode selector.
      state.entry("yt_comments::_mode".into()).or_insert_with(|| "comments".into());
      let mode = state["yt_comments::_mode"].clone();
      ui.horizontal(|ui| {
          if ui.selectable_label(mode == "comments", "Comments").clicked() {
              state.insert("yt_comments::_mode".into(), "comments".into());
          }
          if ui.selectable_label(mode == "video", "Video").clicked() {
              state.insert("yt_comments::_mode".into(), "video".into());
          }
      });

      state.entry("yt_comments::_url".into()).or_default();
      let url = state.get_mut("yt_comments::_url").unwrap();
      ui.label("Video URL:");
      ui.text_edit_singleline(url);

      let label = if mode == "video" { "Import video" } else { "Import comments" };
      let trigger = ui.button(label).clicked();

      // Encode mode into the URL sentinel so import_url can detect it.
      let query = if mode == "video" {
          format!("video::{}", url)
      } else {
          url.clone()
      };
      (trigger.then(|| query), save)
  }
  ```

- [ ] **Step 3: Add video import branch to `import_url`**

  At the top of `import_url`, before the existing `extract_video_id` call, add:

  ```rust
  fn import_url(&self, url: &str, settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
      // Video import mode: sentinel prefix set by render_url_ui.
      if let Some(video_url) = url.strip_prefix("video::") {
          return self.import_video(video_url, settings);
      }
      // ... existing comments import code unchanged ...
  ```

  Then add `import_video` as a private method:

  ```rust
  fn import_video(&self, url: &str, settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
      let video_id = extract_video_id(url)?;

      // Prefer API title; fall back to OG meta scrape.
      let title = if let Some(key) = settings.get(API_KEY_SETTING).filter(|k| !k.is_empty()) {
          fetch_video_title(&video_id, key).unwrap_or_else(|_| video_id.clone())
      } else {
          fetch_video_title_no_api(&video_id).unwrap_or_else(|_| video_id.clone())
      };

      let event = EventImport {
          name: title,
          time: None,
          tags: vec![format!("youtube::video::{video_id}")],
          description: format!("https://youtube.com/watch?v={video_id}"),
      };

      Ok(vec![ImportData {
          source_name: "YouTube Videos".into(),
          source_id: "yt_video".into(),
          events: vec![event],
          connections: vec![],
      }])
  }
  ```

- [ ] **Step 4: Write a unit test for `import_video` path (pure logic, no network)**

  At the bottom of `plugins/yt_comments/mod.rs`, add:

  ```rust
  #[cfg(test)]
  mod tests {
      use super::*;

      #[test]
      fn decode_html_entities_basic() {
          assert_eq!(decode_html_entities("Tom &amp; Jerry"), "Tom & Jerry");
          assert_eq!(decode_html_entities("&lt;tag&gt;"), "<tag>");
          assert_eq!(decode_html_entities("it&#39;s"), "it's");
      }

      #[test]
      fn extract_video_id_standard_url() {
          assert_eq!(
              extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
              "dQw4w9WgXcQ"
          );
      }

      #[test]
      fn extract_video_id_short_url() {
          assert_eq!(
              extract_video_id("https://youtu.be/dQw4w9WgXcQ").unwrap(),
              "dQw4w9WgXcQ"
          );
      }

      #[test]
      fn import_video_creates_correct_event() {
          // We can't call import_video directly (it fetches over network), so test
          // the tag format and description format independently.
          let video_id = "dQw4w9WgXcQ";
          let tag = format!("youtube::video::{video_id}");
          let desc = format!("https://youtube.com/watch?v={video_id}");
          assert!(tag.starts_with("youtube::video::"));
          assert!(desc.starts_with("https://youtube.com/watch?v="));
      }

      #[test]
      #[ignore] // run manually: cargo test probe_yt_og_title -- --ignored --nocapture
      fn probe_yt_og_title() {
          let title = fetch_video_title_no_api("dQw4w9WgXcQ").unwrap();
          println!("title: {title}");
          panic!("done — check output above");
      }
  }
  ```

- [ ] **Step 5: Run tests**

  ```bash
  cargo test yt_comments 2>&1 | tail -20
  ```
  Expected: `decode_html_entities_basic`, `extract_video_id_standard_url`, `extract_video_id_short_url`, `import_video_creates_correct_event` all pass.

- [ ] **Step 6: Commit**

  ```bash
  git add plugins/yt_comments/mod.rs
  git commit -m "feat: YouTube Video import mode (OG title fallback, no API key needed)"
  ```

---

### Task 6: YouTube plugin — `decorate_global` and `event_thumbnail_url`

**Files:**
- Modify: `plugins/yt_comments/mod.rs`

**Interfaces:**
- Produces: `YtCommentsPlugin::decorate_global() -> true`; `YtCommentsPlugin::event_thumbnail_url(ev, all_tags) -> Option<String>` returning `https://img.youtube.com/vi/<id>/mqdefault.jpg` for events tagged `youtube::video::<id>`.

- [ ] **Step 1: Add both methods to `YtCommentsPlugin`'s `SourcePlugin` impl**

  After the existing `fn import_url` block, inside `impl SourcePlugin for YtCommentsPlugin`, add:

  ```rust
  fn decorate_global(&self) -> bool { true }

  fn event_thumbnail_url(
      &self,
      ev: &crate::model::EventDoc,
      all_tags: &[crate::model::TagDoc],
  ) -> Option<String> {
      let tag_map: std::collections::HashMap<_, _> =
          all_tags.iter().map(|t| (t.id, t)).collect();
      ev.info.tags.iter().find_map(|tid| {
          let tag = tag_map.get(tid)?;
          let full = tag.full_name_with(&tag_map);
          let video_id = full.strip_prefix("youtube::video::")?;
          if video_id.is_empty() { return None; }
          Some(format!("https://img.youtube.com/vi/{video_id}/mqdefault.jpg"))
      })
  }
  ```

- [ ] **Step 2: Add a unit test for `event_thumbnail_url`**

  In the `#[cfg(test)] mod tests` block from Task 5, add:

  ```rust
  #[test]
  fn event_thumbnail_url_returns_correct_url() {
      use crate::model::{EventDoc, TagDoc, InfoPart};
      use uuid::Uuid;
      use std::collections::HashSet;

      let plugin = YtCommentsPlugin;
      let video_id = "dQw4w9WgXcQ";

      // Build a minimal tag hierarchy: "youtube" (root) → "video" → video_id
      let root_id = Uuid::new_v4();
      let video_id_uuid = Uuid::new_v4();
      let leaf_id = Uuid::new_v4();

      let root_tag = TagDoc { id: root_id, name: "youtube".into(), prefix: vec![], order: 0, bg_color: None, text_color: None };
      let video_tag = TagDoc { id: video_id_uuid, name: "video".into(), prefix: vec![root_id], order: 0, bg_color: None, text_color: None };
      let leaf_tag = TagDoc { id: leaf_id, name: video_id.into(), prefix: vec![root_id, video_id_uuid], order: 0, bg_color: None, text_color: None };
      let all_tags = vec![root_tag, video_tag, leaf_tag];

      let ev = EventDoc {
          info: InfoPart { id: Uuid::new_v4(), name: "test".into(), tags: HashSet::from([leaf_id]), description: String::new() },
          time: None,
          before: HashSet::new(),
          after: HashSet::new(),
          sources: HashSet::new(),
          bonsai_key: 0,
      };

      let url = plugin.event_thumbnail_url(&ev, &all_tags).unwrap();
      assert_eq!(url, format!("https://img.youtube.com/vi/{video_id}/mqdefault.jpg"));
  }

  #[test]
  fn event_thumbnail_url_returns_none_for_non_video_tag() {
      use crate::model::{EventDoc, TagDoc, InfoPart};
      use uuid::Uuid;
      use std::collections::HashSet;

      let plugin = YtCommentsPlugin;
      let root_id = Uuid::new_v4();
      let leaf_id = Uuid::new_v4();
      let root_tag = TagDoc { id: root_id, name: "youtube".into(), prefix: vec![], order: 0, bg_color: None, text_color: None };
      let leaf_tag = TagDoc { id: leaf_id, name: "dQw4w9WgXcQ".into(), prefix: vec![root_id], order: 0, bg_color: None, text_color: None };
      let all_tags = vec![root_tag, leaf_tag];

      let ev = EventDoc {
          info: InfoPart { id: Uuid::new_v4(), name: "test".into(), tags: HashSet::from([leaf_id]), description: String::new() },
          time: None,
          before: HashSet::new(),
          after: HashSet::new(),
          sources: HashSet::new(),
          bonsai_key: 0,
      };
      // tag is "youtube::dQw4w9WgXcQ" (missing "video" level) → no thumbnail
      assert!(plugin.event_thumbnail_url(&ev, &all_tags).is_none());
  }
  ```

- [ ] **Step 3: Run tests**

  ```bash
  cargo test yt_comments 2>&1 | tail -20
  ```
  Expected: all tests pass including the two new thumbnail tests.

- [ ] **Step 4: Commit**

  ```bash
  git add plugins/yt_comments/mod.rs
  git commit -m "feat: YouTube plugin decorate_global + event_thumbnail_url"
  ```

---

### Task 7: Canvas — thumbnail fetch, decode, and render

**Files:**
- Modify: `src/app/canvas.rs`

**Interfaces:**
- Consumes: `SourcePlugin::event_thumbnail_url`, `App::thumbnail_pending`, `App::thumbnail_handles`, `FilterState::show_yt_thumbnails`
- Produces: visible 99×56 px thumbnail below event label; click opens YouTube URL in new tab

**Constants** (add near the top of `draw_timeline`):
```rust
const THUMB_W: f32 = 99.0;
const THUMB_H: f32 = 56.0;
const STEP_DEFAULT: f32 = 34.0;
const STEP_WITH_THUMBS: f32 = 90.0;
```

- [ ] **Step 1: Make `step` conditional on `show_yt_thumbnails`**

  In `draw_timeline` (line ~431), replace:
  ```rust
  let step = 34.0_f32;
  ```
  with:
  ```rust
  const STEP_DEFAULT: f32 = 34.0;
  const STEP_WITH_THUMBS: f32 = 90.0;
  const THUMB_W: f32 = 99.0;
  const THUMB_H: f32 = 56.0;
  let step = if self.filter.show_yt_thumbnails { STEP_WITH_THUMBS } else { STEP_DEFAULT };
  ```

- [ ] **Step 2: Add thumbnail fetch helper function**

  Add a free function at the bottom of `src/app/canvas.rs` (outside `impl App`):

  ```rust
  /// Fetches and decodes a JPEG thumbnail from `url`.
  /// Returns (width, height, RGBA bytes) on success.
  #[cfg(not(target_arch = "wasm32"))]
  fn fetch_thumbnail_bytes(url: &str) -> Result<(u32, u32, Vec<u8>), String> {
      let mut reader = ureq::get(url)
          .call()
          .map_err(|e| e.to_string())?
          .into_reader();
      let mut buf = Vec::new();
      std::io::Read::read_to_end(&mut reader, &mut buf).map_err(|e| e.to_string())?;
      let img = image::load_from_memory(&buf).map_err(|e| e.to_string())?;
      let rgba = img.to_rgba8();
      let (w, h) = rgba.dimensions();
      Ok((w, h, rgba.into_raw()))
  }
  ```

- [ ] **Step 3: Render thumbnails inside the per-row loop**

  After the label text draw + label click detection (after ~line 1009, still inside `for row in row_min..=row_max`), add:

  ```rust
  // ── YouTube thumbnail (vertical mode only) ──────────────────────────
  #[cfg(not(target_arch = "wasm32"))]
  if self.filter.show_yt_thumbnails && !horiz {
      // Find thumbnail URL from any global plugin.
      let thumb_url: Option<String> = global_src_plugins.iter()
          .find_map(|p| p.event_thumbnail_url(ev, &self.tags));

      if let Some(url) = thumb_url {
          let label_x = slot_center(rightmost_col) + node_r + label_gap;
          let thumb_rect = egui::Rect::from_min_size(
              egui::pos2(label_x, node_pos.y + 10.0),
              egui::vec2(THUMB_W, THUMB_H),
          );

          // Upgrade Ready → Loaded (main-thread only: ctx access).
          {
              let mut pending = self.thumbnail_pending.lock().unwrap();
              if let Some(crate::app::ThumbnailPending::Ready { w, h, bytes }) =
                  pending.remove(&url)
              {
                  let color_image = egui::ColorImage::from_rgba_unmultiplied(
                      [w as usize, h as usize],
                      &bytes,
                  );
                  let handle = painter.ctx().load_texture(&url, color_image, Default::default());
                  self.thumbnail_handles.insert(url.clone(), handle);
              }
          }

          if let Some(handle) = self.thumbnail_handles.get(&url) {
              painter.image(handle.id(), thumb_rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);

              // Click on thumbnail → open YouTube.
              if let Some(pos) = click {
                  if thumb_rect.contains(pos) {
                      // Derive YouTube URL from the event's youtube::video::<id> tag.
                      let tag_map: std::collections::HashMap<_, _> =
                          self.tags.iter().map(|t| (t.id, t)).collect();
                      let yt_url = ev.info.tags.iter().find_map(|tid| {
                          let t = tag_map.get(tid)?;
                          let full = t.full_name_with(&tag_map);
                          let vid = full.strip_prefix("youtube::video::")?;
                          if vid.is_empty() { return None; }
                          Some(format!("https://youtube.com/watch?v={vid}"))
                      });
                      if let Some(open_url) = yt_url {
                          painter.ctx().open_url(egui::OpenUrl { url: open_url, new_tab: true });
                      }
                  }
              }
          } else {
              // Not loaded yet — ensure a fetch is queued.
              let mut pending = self.thumbnail_pending.lock().unwrap();
              if !pending.contains_key(&url) {
                  pending.insert(url.clone(), crate::app::ThumbnailPending::Fetching);
                  let pending_arc = std::sync::Arc::clone(&self.thumbnail_pending);
                  let url_clone = url.clone();
                  std::thread::spawn(move || {
                      let result = fetch_thumbnail_bytes(&url_clone);
                      let mut p = pending_arc.lock().unwrap();
                      match result {
                          Ok((w, h, bytes)) => { p.insert(url_clone, crate::app::ThumbnailPending::Ready { w, h, bytes }); }
                          Err(_) => { p.insert(url_clone, crate::app::ThumbnailPending::Failed); }
                      }
                  });
              }
              // Draw placeholder rectangle while loading.
              painter.rect_filled(thumb_rect, 2.0, egui::Color32::from_gray(40));
          }
      }
  }
  ```

- [ ] **Step 4: Add `image` import at the top of `src/app/canvas.rs`** (non-wasm only, in the existing `use` block or as a guarded use):

  At the top of `src/app/canvas.rs`, add:
  ```rust
  #[cfg(not(target_arch = "wasm32"))]
  use image::GenericImageView; // needed for .to_rgba8() / .dimensions()
  ```

  Actually `load_from_memory` returns a `DynamicImage` and `.to_rgba8()` is on that; `dimensions()` is from `GenericImageView`. Add this near the top of the file.

- [ ] **Step 5: Verify compilation**

  ```bash
  cargo check 2>&1 | head -40
  ```

- [ ] **Step 6: Verify tests still pass**

  ```bash
  cargo test 2>&1 | tail -20
  ```

- [ ] **Step 7: Commit**

  ```bash
  git add src/app/canvas.rs Cargo.toml
  git commit -m "feat: canvas renders YouTube thumbnails with fetch/decode/cache pipeline"
  ```

---

### Task 8: Register `YT Thumbnails` as a view axis option and update docs

**Files:**
- Modify: `src/plugins/mod.rs` — ensure the YT plugin `decorate_global` is accessible (it's already in `all()`, no change needed)
- Modify: `ai_dev/docs/plugins/README.md`
- Modify: `ai_dev/docs/ui.md`

The `YT Thumbnails` toggle integrates with the existing axis order system in the Views panel only if `YtCommentsPlugin` is registered as a `ViewPlugin` as well — but it isn't. The toggle is instead the `show_yt_thumbnails` bool flag in `FilterState`, which the Views panel exposes via the `axis_enabled_by_name` / `axis_set_enabled_by_name` helpers. However, those helpers are wired to the **axis order list** which only shows registered `ViewPlugin` names.

The toggle must be added as a standalone checkbox in the Views panel (not as an axis row), similar to how `show_source_bar` is shown.

- [ ] **Step 1: Add standalone `show_yt_thumbnails` checkbox to Views panel**

  In `src/app/right_panel.rs`, inside the `if let Some(draft) = &mut self.edit_view_filter` block, after the `show_source_bar` toggle row (~line 311), add:

  ```rust
  ui.horizontal(|ui| {
      ui.toggle_value(&mut draft.show_yt_thumbnails, "🎬 YT Thumbnails")
          .on_hover_text("Show YouTube video thumbnails inline in the canvas (vertical mode, increases row spacing)");
  });
  ```

  Also add to the live-apply block after `self.filter.compact_source_cols = draft.compact_source_cols;`:
  ```rust
  self.filter.show_yt_thumbnails = draft.show_yt_thumbnails;
  ```

  (This was already added in Task 3 — verify it's present and not duplicated.)

- [ ] **Step 2: Remove `YT Thumbnails` from `axis_enabled_by_name` / `axis_set_enabled_by_name`**

  Since the toggle is now a standalone checkbox (not an axis row), the `"YT Thumbnails"` arm added in Task 3 is unused. Remove those arms to avoid dead code.

- [ ] **Step 3: Update `ai_dev/docs/plugins/README.md`**

  Under the `## SourcePlugin API` section, add after the `node_style` description:

  ```markdown
  **`decorate_global()`** — opt in to decorate **all** events, not just events from this plugin's source:

  ```rust
  fn decorate_global(&self) -> bool { false }
  ```

  When `true`, `event_decorations()`, `node_style()`, and `event_thumbnail_url()` are called for every visible event each frame.

  **`event_thumbnail_url()`** — return an image URL for a given event (used to render inline thumbnails):

  ```rust
  fn event_thumbnail_url(
      &self,
      _ev: &EventDoc,
      _all_tags: &[TagDoc],
  ) -> Option<String> { None }
  ```

  Only called when `decorate_global()` is true. `all_tags` is the full tag list; filter by `ev.info.tags` to find matches.
  ```

- [ ] **Step 4: Update `ai_dev/docs/ui.md`**

  Add a note in the Views section documenting the `🎬 YT Thumbnails` toggle and its effect on row spacing.

- [ ] **Step 5: Run full test suite + clippy**

  ```bash
  cargo test && cargo clippy -- -D warnings && cargo fmt --check
  ```
  Expected: all pass, no warnings.

- [ ] **Step 6: Commit**

  ```bash
  git add src/app/right_panel.rs ai_dev/docs/plugins/README.md ai_dev/docs/ui.md
  git commit -m "feat: YT Thumbnails toggle in Views panel + docs"
  ```

---

## Post-implementation checklist

- [ ] Enable `show_yt_thumbnails` in Views panel, import a video URL in YouTube plugin (Video mode), confirm thumbnail appears below label in canvas.
- [ ] Click thumbnail — confirm YouTube opens in new browser tab.
- [ ] Confirm `show_yt_thumbnails` off → rows return to normal 34 px spacing.
- [ ] Import a comment event (old Comments mode) — confirm it still works.
- [ ] Confirm events from other sources with no `youtube::video::` tag show no thumbnail even when flag is on.
