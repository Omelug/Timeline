# GSMArena plugin

Source: [`plugins/gsmarena_api`](../../../plugins/gsmarena_api) · user docs:
[`plugins/gsmarena_api/README.md`](../../../plugins/gsmarena_api/README.md)

- `plugin_id = "gsmarena_api"`, `ImportKind::Url`; the URL action returns an error
  because all work is triggered from its custom UI via background workers.
- Native Rust scraper using `scraper` crate; no Node.js.
- `PluginDb` (`plugins/gsmarena_api/db.rs`): separate SQLite database
  `<project>/gsmarena.db` via sqlx `AnyPool`, tables:
  - `brands` (id, name, slug, fetched_at, updated_at)
  - `phones` (id, brand_id, name, url, announced_year, announced_month,
    fetched_at, updated_at)
  - `phone_details` (phone_id PK, specs_json, fetched_at, updated_at)
  - `settings` (key, value)
  - helpers for CRUD, counts, fetch timestamps, settings; `open_ro` check without
    DDL; test-only `open_in_memory`.
- Scraper (`scraper.rs`):
  - `get_raw(url, proxy)` supports direct/proxy requests via ureq (SOCKS/HTTP) and
    reqwest for `https://` proxies. Detects `RATELIMIT` (429/503/403, "Too Many
    Requests" body), `CLOUDFLARE` challenge markers.
  - `auto://host:port` tries socks5/socks4/http in parallel and resolves winner.
  - `parse_brands` parses makers.php3 table links (`slug-phones-id`).
  - `parse_phones_page` parses brand phone list (`div.makers li > a`,
    `strong span` name, date spans) and pagination next link; `url_next_page`
    fallback increments `-pN.php`.
  - `parse_announced_date` extracts year (1990–2100) and full/abbreviated month.
  - `parse_phone_detail` parses `#specs-list` rows into
    `category → key → value` map (skips empty/`-`); also parses
    `div.swiper-slide a[href]` into `variants: Vec<(id, name, url)>` for sibling
    model variants (e.g. Wi-Fi vs LTE editions of the same device).
- `spec_map.rs`:
  - `SpecMap::load(project_path, plugin_id, default_toml)` loads project override
    `{plugin_id}_spec_map.toml` (for GSMArena: `gsmarena_api_spec_map.toml`),
    otherwise parses embedded `spec_map.toml` (note: plugin README mentions
    `gsmarena_spec_map.toml`; actual code uses the plugin_id-based filename).
  - Scans all phones' detail specs in rule order and emits `prefix::value` tags.
  - Rule fields: `category`, `key`, `try_keys`, `tag_prefix`, `mode`, `values`,
    `replace`, `pattern`, `suffix`, `strip_chars`, `first_variant`, `n`, `sep`,
    `keywords`, `stop_at`.
  - Modes: `contains_any`, `regex` (capture group 1), `first_words`,
    `keyword_prefix`, `keyword_split`, `bool_yes`, `leading_gb`, `block` (all
    key/value pairs in category).
  - `specs_to_description` renders markdown tables per category (known category
    order then alphabetical remainder) plus source URL footer.
- Settings (stored in `gsmarena.db` `settings` table, edited in plugin Settings tab):
  - `brands_ttl_days` (default 7), `phones_ttl_days` (default 0 = never expire),
    `details_ttl_days` (default 0), `fetch_details` (default true),
    `download_delay_secs` (default 3), `pause_on_ratelimit` (default true).
  - `is_stale`: TTL 0 never stale, <0 always stale, None always stale.
- Scraper helpers:
  - `parse_phone_name(html)`: extracts device name from `h1.specs-phone-name-title`
    or `<title>` fallback.
  - `parse_phone_brand_link(html)`: finds the breadcrumb brand link
    (`a[href*="-phones-"]`) and returns `(brand_id, brand_name)`.
- Worker entry points (`worker.rs`):
  - `run_brand_import(query, project_path, import_queue, ...)`: finds matching
    brands by name/slug, ensures brand phone list and details (with caching/TTLs and
    polite delay), then pushes one `ImportData` per brand into `import_queue`.
  - `run_import_from_cache(brand_id, brand_name, ...)`: builds ImportData from
    cached phones/details and pushes it.
  - `run_download_brand(brand_id, brand_name, ...)`: fetches phone list + details
    into cache only.
  - `run_download_all(...)`: iterates all brands and caches phone lists (subject to
    TTLs/delay).
  - `run_url_import(url, ...)`: fetches a single device URL (stripping `#fragment`),
    parses specs and swiper variants, registers all as phones in DB, fetches variant
    details, then pushes an ImportData for just that device + its variants.
  - Proxy handling: `acquire_proxy` loops/parses `NoProxy`/`AllInUse` (pauses with
    wakeup when all in use), waits 1s connect grace, `ProxyGuard` releases on drop.
  - `fetch_with_retry`: on Cloudflare pauses worker; on rate limit switches proxy
    when `pause_on_ratelimit` is true, otherwise retries 3 times with exponential
    backoff; on connection errors switches proxy and retries; interruptible sleep
    checks cancel every 100 ms.
  - `build_events_for_phones(db, phones, brand_prefix, brand_name, brand_slug,
    fetch_details, smap) -> Vec<EventImport>`: shared event-building logic used by
    both `build_import_data` and `run_url_import`.
  - `build_import_data`: delegates to `build_events_for_phones` for all brand phones;
    tags `gsmarena::<brand_slug>` plus spec-derived tags + spec markdown description;
    time from announced year/month (month defaults to 1) or Launch details date;
    `source_id = gsmarena::<brand.id>`.
  - `fetch_phone_details(db, phones, ...)`: shared detail-fetch loop used by
    `run_brand_import` and `run_download_brand`; called twice (second pass picks up
    variant phones registered during the first pass).
  - `try_respawn` supports `spawn_args` JSON kinds: `brand_import` (`query`),
    `import_cache` (`brand_id`, `brand_name`), `download_brand` (`brand_id`,
    `brand_name`), `download_all`, `url_import` (`url`).
- UI (`mod.rs`): Import tab (brand input, Import brand, Download all; URL input for
  single-device import, Import from URL button; refreshable cached brands list with
  counts + per-brand Download/Import buttons) and Settings tab (TTL inputs, fetch
  details checkbox, delay, pause-on-ratelimit checkbox) with settings saved to
  `gsmarena.db`. Brand list cache JSON is kept in
  `plugin_settings["gsmarena_api::_brands_json"]` and refreshed via `⟳`.
- Tests (`tests.rs`): parser/spec-rule/DB/settings/staleness tests using embedded
  HTML fixtures and in-memory DB; network tests are `#[ignore]`.
- The plugin also uses the shared proxy pool and worker registry documented in
  [README.md](README.md).
