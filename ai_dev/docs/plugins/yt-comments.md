# YouTube plugins

Source: [`plugins/yt_comments`](../../../plugins/yt_comments) · user docs:
[`plugins/yt_comments/README.md`](../../../plugins/yt_comments/README.md)

Two separate plugins live in this directory.

---

## YouTube Comments (`plugin_id = "yt_comments"`)

`ImportKind::Url`, synchronous.

- Settings: `yt_comments::api_key` (required), `yt_comments::_url`.
- `import_url`:
  - Extracts video ID from `youtube.com/watch?v=...` or `youtu.be/...`.
  - Fetches video title, then pages `commentThreads` API v3 (100/page, up to 1 000).
  - Groups by author channel ID → one `ImportData` per author (`source_id = yt_author::<channelId>`).
  - Event name: `[Video Title] Author (YYYY-MM-DD): <first 100 chars>…`; tag `youtube::<video_id>`.
  - `@handle` mentions → `ConnectionImport`. Re-import updates in place (no duplicates).
- API errors parsed from JSON `error.message`.

---

## YouTube Videos (`plugin_id = "yt_video"`)

`ImportKind::Url`, synchronous. Imports one video as a single event with inline thumbnail.

- Settings: `yt_video::api_key` (optional — improves title fetch), `yt_video::_url`.
- `import_url`:
  - No API key required. Fetches OG metadata via HTTP scrape (`fetch_video_info_no_api`); if API key provided, uses Data API v3 instead.
  - Returns one `ImportData`: `source_name = channel name`, `source_id = yt_channel::<channelId>`.
  - Single event: `name = video title`, `time = publish date`, `description = youtube.com/watch?v=<id>`, tag `youtube::video::<video_id>`.
- `decorate_global() → true`: thumbnail decoration applies across all events.
- `event_thumbnail_url`: returns `https://img.youtube.com/vi/<video_id>/mqdefault.jpg` for events that carry a `youtube::video::<id>` tag; `None` otherwise.
- Canvas renders thumbnails (90 px row height, 99×56 px image) when "YT Thumbnails" toggle is on; click opens YouTube URL.
