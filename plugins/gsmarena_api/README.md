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

Settings are saved to `gsmarena.db` in the project folder.

## Data stored

The plugin maintains its own SQLite database (`gsmarena.db`) with:
- `brands` — id, name, slug, fetch timestamp
- `phones` — id, brand, name, URL, announced year/month, fetch timestamp
- `settings` — TTL values

## Notes

- GSMArena is scraped with a polite 500ms delay between brand requests.
- Announced date is parsed from the brand listing page (year + month when available).
- Per-phone detail pages are not fetched (would require ~1 request per device).
