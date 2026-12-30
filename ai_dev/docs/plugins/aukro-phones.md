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
| `aukro::watchers::N` | watchers count from API response (integer N) |
| `aukro::bids::N` | bidder/bid count from API response (integer N) |

The `plugin::aukro_phones` tag is added automatically by the import pipeline (via `apply_import`'s `plugin_id` parameter), not by the worker itself.

### Watchers and bidder data

The category search response (`searchItemsCommon`) includes engagement data in each offer's JSON:

| JSON field | Stored as | Tag |
|-----------|-----------|-----|
| `watchersCount` | `Listing.watchers: Option<i64>` | `aukro::watchers::N` |
| `biddersCount` / `bidderCount` | `Listing.bidders: Option<i64>` | `aukro::bids::N` |
| `biddingPrice.amount` | `Listing.highest_bid: Option<i64>` | (description only) |

Both `biddersCount` and `bidderCount` are tried (API uses both spellings). Fields are stored in the SQLite `listings` table (columns added via `ALTER TABLE ... ADD COLUMN` migration, errors from existing columns are silently ignored). They are populated during each hourly/full scan without extra HTTP requests.

## Canvas decorations

`AurkoPhonesPlugin` implements `event_decorations()`: when `ev.time < now` (auction already ended), returns `EventDecoration::Strikethrough { color: rgba(200,80,80,180) }`. The canvas draws a red strikethrough line through the event's circle node.

It also implements `node_style()` for time-dependent visual cues:

| Condition | Effect |
|-----------|--------|
| `ev.time < now` (auction ended) | Red fill `rgb(180,60,60)` |
| Bidder count ≥ 5 | `radius_scale: 1.2` (20% larger circle) |

Bid count is parsed from the event's markdown description field (`**Příhozy:** N`). No DB query is needed — the event timestamp and description are available in `EventDoc`.

## Event description

`listing_description()` in `worker.rs` builds the event's markdown description with these sections:

- **Základní informace** — price, condition, end time.
- **Sledující / Příhozy / Nejvyšší nabídka** — engagement data (omitted if not available):
  - `**Sledující:** N` — number of watchers.
  - `**Příhozy:** N` — number of bids/bidders.
  - `**Nejvyšší nabídka:** N Kč` — current highest bid.
- **Doprava** — shipping methods sorted cheapest-first (from `Listing.shipping: Vec<(String, i64)>` populated by `parse_shipping()` in `client.rs`, which tries multiple possible API field names: `deliveryMethods`, `postageOptions`, `deliveries`, `shipping`, `postage`).

The price axis plugin (`aukro_price_axis`) parses **Aktuální cena** and the cheapest **Doprava** entry from this description to compute a total. The watchers axis plugin (`aukro_watchers_axis`) parses **Sledující** and **Příhozy** similarly.
