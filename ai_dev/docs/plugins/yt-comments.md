# YouTube Comments plugin

Source: [`plugins/yt_comments`](../../../plugins/yt_comments) · user docs:
[`plugins/yt_comments/README.md`](../../../plugins/yt_comments/README.md)

- `plugin_id = "yt_comments"`, `ImportKind::Url`, synchronous URL import.
- Settings:
  - `yt_comments::api_key` (password field in UI; persisted when field loses focus)
  - `yt_comments::_url` (video URL field)
- `import_url(url, settings)`:
  - Requires API key.
  - Extracts video ID from `youtube.com/watch?v=...` or `youtu.be/...`.
  - Fetches video title (falls back to video ID), then pages through YouTube Data
    API v3 `commentThreads` (100 per page, `textFormat=plainText`) up to 1,000
    top-level comments.
  - Groups comments by author channel ID. Returns one `ImportData` per author:
    `source_name = author display name`, `source_id = yt_author::<channelId>`.
  - Each comment becomes an event named
    `[Video Title] Author (YYYY-MM-DD): <first 100 chars>…` with published timestamp
    as `time`, tag `youtube::<video_id>`, and empty description.
  - Each `@handle` mention (`@[\w-]+`) creates a `ConnectionImport` named
    `"<author> @handle"` with empty tags and `event_names = [comment event name]`.
  - Import through `import_from_plugin_multi`; all sources receive
    `plugin::yt_comments` tag. Re-import updates existing events/connections in
    place instead of creating duplicates.
  - Network/API calls run synchronously in the UI thread (UI blocks during import).
- API errors are parsed from JSON `error.message` and returned as strings.
