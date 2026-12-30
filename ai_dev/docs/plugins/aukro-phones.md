# Aukro Phones plugin

Source: [`plugins/aukro_phones`](../../../plugins/aukro_phones) · user docs: [`plugins/aukro_phones/README.md`](../../../plugins/aukro_phones/README.md)

- `plugin_id = "aukro_phones"`, `ImportKind::Url`
- Uses the Aukro anonymous token (no OAuth2 needed for read-only access)
- SQLite cache: `<project>/aukro.db` (`ListingDb` in `db.rs`)
- No new dependencies; uses `ureq` (already a dep via gsmarena_api) and `sqlx`

## Files

| File | Responsibility |
|------|---------------|
| `db.rs` | `ListingDb`: SQLite tables `listings` + `settings`; upsert, active/all query, settings CRUD |
| `client.rs` | Token fetch/cache (`/token/generate`), `search_phones` (POST `/offers/searchItemsCommon`), `fetch_offer_detail` (GET `/offers/{id}`), brand/condition extraction |
| `worker.rs` | `run_hourly_scan`, `run_full_rescan`, `run_scan_now` entry points; `build_import_data`, `listing_tags` |
| `mod.rs` | `AurkoPhonesPlugin`: Scan + Settings tabs, auto-start of hourly worker, `try_respawn` |
| `tests.rs` | DB roundtrip, upsert, brand extraction, condition normalisation, import data shape; network tests `#[ignore]` |

## API notes

**Base URL:** `https://aukro.cz/api/v2`

**Token:** `GET /token/generate?userAgent=timeline-aukro/1.0` — cached in `aukro.db` settings as `anon_token`/`token_expires_ts`, refreshed 1h before expiry.

**Search:** `POST /offers/searchItemsCommon?sort=createdAt:DESC&size=180&page={n}` with body `{"categorySeoUrl":"mobilni-telefony","auction":true,"finished":false,"searchRedirectDisabled":true}`.

**Detail:** `GET /offers/{id}` — used during daily full rescan for price/status updates.

**Response field names:** Exact field names are not publicly documented. `client.rs` tries multiple likely names (`endingAt`/`endDate`/`endTime`, `currentPrice.amount`/`price.amount`, `name`/`title`, etc.) with `serde_json::Value`. If the API changes shape, update `parse_offer_summary` and `fetch_offer_detail`.

**Rate limit:** 1 request/second max (documented guidance). `worker.rs` sleeps 1100ms between requests.

## Scheduler binary

`src/bin/aukro_scheduler.rs` — CLI for running scans without the GUI.

```
aukro-scheduler --project <path> [--hourly | --daily | --daemon]
```

Flow: creates a `WorkerRegistry` + `ImportQueue` → spawns the worker thread → waits for completion → drains queue → opens BonsaiDB → calls `timeline::app::importer::apply_import` for each `ImportData`.

The `importer::apply_import` function in `src/app/importer.rs` is the shared core: it loads current state from any `Store`, applies an `ImportData` batch (upsert events, create tags, update source), and returns `(added, connections_added)`. `App::import_from_plugin` delegates to it then calls `self.reload()`.

## Worker modes

| Worker name | Function | Behaviour |
|-------------|----------|-----------|
| `aukro:hourly` | `run_hourly_scan` | Loops forever: scan → `self_pause_with_wakeup(1h)` |
| `aukro:full_rescan` | `run_full_rescan` | Runs once per invocation, then `done()` |
| `aukro:scan_now` | `run_scan_now` | Same logic as hourly scan, runs once |

All support `try_respawn` with `spawn_args` JSON `{"kind": "hourly_scan"|"full_rescan"|"scan_now"}`.

## Tags

Tag paths emitted per listing:

| Tag | When |
|-----|------|
| `aukro::auction` | always |
| `category::phones` | always |
| `brand::<Brand>` | brand detected from parameters or title |
| `condition::new` | condition field contains "nov" without "použit" |
| `condition::used` | condition contains "použit"/"bazar"/"second" |
| `auction::ending_today` | end_time < now + 24h |
| `auction::ending_this_week` | end_time < now + 7 days |
| `aukro::finished` | auction end_time is in the past (set on re-import after scan marks it finished) |

The `plugin::aukro_phones` tag is added automatically by the import pipeline (via `apply_import`'s `plugin_id` parameter), not by the worker itself.

## Canvas decorations

`AurkoPhonesPlugin` implements `event_decorations()`: when `ev.time < now` (auction already ended), returns `EventDecoration::Strikethrough { color: rgba(200,80,80,180) }`. The canvas draws a red strikethrough line through the event's circle node. No DB query needed — the event's timestamp is the auction end time.

## Event description

`listing_description()` in `worker.rs` builds the event's markdown description. After the main listing details it appends a **Doprava** section listing available shipping methods sorted cheapest-first (from `Listing.shipping: Vec<(String, i64)>` populated by `parse_shipping()` in `client.rs`, which tries multiple possible API field names: `deliveryMethods`, `postageOptions`, `deliveries`, `shipping`, `postage`).
