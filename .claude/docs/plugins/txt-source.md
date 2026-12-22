# TXT source plugin

Source: [`plugins/txt_source`](../../../plugins/txt_source) · user docs:
[`plugins/txt_source/README.md`](../../../plugins/txt_source/README.md)

- `plugin_id = "txt_source"`, `ImportKind::File`, extension `txt`.
- File format documented in `plugins/txt_source/README.md`:
  - First non-empty line must be `Source: <source_name>, <source_id>`.
  - `Event:\tname\ttime\ttags` and `Conn:\tname\ttime\ttags` lines (fields tab-
    separated, comments `#`, blanks skipped).
  - Time parses `YYYY-MM-DD HH:MM` or `YYYY-MM-DD` as UTC; tags comma-separated
    hierarchical paths.
  - Produces one `ImportData`; `Conn` entries have empty `event_names` (they create
    standalone connection docs without event links).
- Import is synchronous via file dialog.
- No background worker or URL UI; uses the standard single `ImportData` pipeline
  (`App::import_from_plugin`).
