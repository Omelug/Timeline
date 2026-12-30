# Aukro Phones

Imports active phone auction listings from [aukro.cz](https://aukro.cz) as Timeline events.

**Event time** = auction end time.

## Tags

Each listing gets:
- `aukro::auction` — always
- `category::phones` — always
- `brand::Apple` / `brand::Samsung` / … — when brand is detected
- `condition::new` / `condition::used` — when condition data is available
- `auction::ending_today` — ends within 24 hours
- `auction::ending_this_week` — ends within 7 days

## Sync modes

| Mode | What it does |
|------|-------------|
| **Scan now** | Fetches listings created since the last scan (cursor-based, no duplicates) |
| **Full rescan** | Rechecks every active listing for price updates and auction status |
| **Auto-sync** | Runs "Scan now" automatically every hour in the background |

## Standalone scheduler

To sync without the GUI app (suitable for systemd or cron):

```sh
# One incremental scan
aukro-scheduler --project /path/to/project --hourly

# Full price rescan
aukro-scheduler --project /path/to/project --daily

# Daemon mode (hourly scan + daily full rescan)
aukro-scheduler --project /path/to/project --daemon
```

Example systemd service:

```ini
[Service]
ExecStart=/usr/local/bin/aukro-scheduler --project /data/timeline --daemon
Restart=on-failure
```

## Notes

- Uses the anonymous Aukro token (no login required)
- Rate limit: max 1 request/second (Aukro guideline)
- Token is cached in `aukro.db` and auto-refreshed before expiry
- Listing cache: `<project>/aukro.db` (SQLite)
