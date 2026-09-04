# GSMArena Plugin

Imports phone models from [GSMArena](https://gsmarena.com) using a native Rust scraper (no Node.js required).

## Usage

**Import brand** — enter a brand name (e.g. `Samsung`, `Apple`) and click *Import brand*. A background worker downloads the matching brand(s), stores phones in the plugin cache, and imports them into the timeline.

**Download all** — fetches every brand into the plugin cache without importing to the timeline. Useful to warm the cache before selective imports.

Workers run in the background. Use the **Workers** tab to monitor progress, pause, or cancel.

## Plugin settings

| Setting | Default | Description |
|---------|---------|-------------|
| Brand list TTL | 7 days | How long the brand list cache is valid. 0 = never expire. |
| Phone data TTL | 0 (never) | How long cached phone data is valid. 0 = never re-fetch. |
| Detail TTL | 0 (never) | How long per-phone detail pages are cached. |
| Fetch phone details | true | Fetch individual device pages (slow, ~1 req/phone). |
| Download delay | 3s | Delay between requests to avoid rate limiting. |

Settings are saved to `gsmarena.db` in the project folder.

## Spec → tag mapping

Tags are generated from phone spec pages using rules in `spec_map.toml` (embedded in the binary). To override, place a `gsmarena_spec_map.toml` file in the project directory — it is loaded automatically on the next import.

Each rule specifies a GSMArena spec **category**, optional **key**, and **mode**:

```toml
[[rules]]
category = "Network"
key = "Technology"
tag_prefix = "gsmarena::network"
mode = "contains_any"
values = ["5G", "LTE", "HSPA"]
```

### Modes

| Mode | Behaviour |
|------|-----------|
| `contains_any` | Emit one tag per substring found in the value. Use `replace = [["+", "plus"]]` for char substitutions. |
| `regex` | Capture group 1 becomes the tag value. Options: `suffix`, `strip_chars`, `first_variant` (split on `,` first). |
| `first_words` | Take first `n` words joined by `sep` (default `_`). |
| `keyword_prefix` | Find first matching keyword, extract to `stop_at`. |
| `bool_yes` | If value contains "yes" (case-insensitive), emit `prefix::yes`. |
| `leading_gb` | Extract leading GB storage value (skips when value is only RAM). |
| `block` | For every key in the category emit `prefix::key::value`. |

Use `try_keys = ["Single", "Dual", "Triple"]` to try multiple keys in order (first match wins).

Each imported phone also gets its full spec table written to the event description as markdown.

## Markdown links

Inside any event description you can link to other events or filter by tag:

```markdown
[Samsung Galaxy S24](event://Samsung Galaxy S24)   ← click to focus that event
[Samsung phones](tag://gsmarena::samsung)           ← click to filter by tag
```

Links appear as clickable buttons above the preview. The syntax follows standard markdown but uses the `event://` and `tag://` URL schemes.

## Data stored

The plugin maintains its own SQLite database (`gsmarena.db`) with:
- `brands` — id, name, slug, fetch timestamp
- `phones` — id, brand, name, URL, announced year/month, fetch timestamp
- `phone_details` — specs JSON per phone, fetch timestamp
- `settings` — TTL values and flags
