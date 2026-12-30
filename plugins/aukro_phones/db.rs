use chrono::{DateTime, Utc};
use sqlx::any::AnyPoolOptions;
use sqlx::{AnyPool, Row};
use std::path::Path;

pub struct ListingDb {
    pool: AnyPool,
    rt: tokio::runtime::Runtime,
}

#[derive(Debug, Clone)]
pub struct Listing {
    pub id: String,
    pub title: String,
    pub end_time: Option<DateTime<Utc>>,
    pub price_czk: Option<i64>,
    pub seller: Option<String>,
    pub url: Option<String>,
    pub brand: Option<String>,
    pub condition: Option<String>,
    pub fetched_at: DateTime<Utc>,
    pub finished: bool,
    /// Not persisted in SQLite — populated only from fresh scrape.
    pub shipping: Vec<(String, i64)>,
    pub watchers: Option<i64>,
    pub bidders: Option<i64>,
    pub highest_bid: Option<i64>,
}

impl ListingDb {
    fn make_rt() -> Result<tokio::runtime::Runtime, String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
    }

    async fn run_ddl(pool: &AnyPool) -> Result<(), sqlx::Error> {
        sqlx::query("PRAGMA journal_mode=WAL").execute(pool).await?;
        for sql in [
            "CREATE TABLE IF NOT EXISTS listings (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                end_time INTEGER,
                price_czk INTEGER,
                seller TEXT,
                url TEXT,
                brand TEXT,
                condition TEXT,
                fetched_at INTEGER NOT NULL,
                finished INTEGER NOT NULL DEFAULT 0
            )",
            "CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
        ] {
            sqlx::query(sql).execute(pool).await?;
        }
        // Migrations: SQLite doesn't support IF NOT EXISTS for ADD COLUMN, ignore duplicate errors.
        for col_sql in [
            "ALTER TABLE listings ADD COLUMN watchers INTEGER",
            "ALTER TABLE listings ADD COLUMN bidders INTEGER",
            "ALTER TABLE listings ADD COLUMN highest_bid INTEGER",
        ] {
            let _ = sqlx::query(col_sql).execute(pool).await;
        }
        Ok(())
    }

    pub fn open(project_path: &Path) -> Result<Self, String> {
        // ?mode=rwc: create file if missing (sqlx SQLite default is create_if_missing=false)
        let url = format!(
            "sqlite:{}?mode=rwc",
            project_path.join("aukro.db").display()
        );
        sqlx::any::install_default_drivers();
        let rt = Self::make_rt()?;
        let pool = rt
            .block_on(AnyPoolOptions::new().max_connections(5).connect(&url))
            .map_err(|e| e.to_string())?;
        rt.block_on(Self::run_ddl(&pool))
            .map_err(|e| e.to_string())?;
        Ok(Self { pool, rt })
    }

    pub fn open_ro(project_path: &Path) -> Result<Self, String> {
        let path = project_path.join("aukro.db");
        if !path.exists() {
            return Err("aukro.db not found".into());
        }
        sqlx::any::install_default_drivers();
        let rt = Self::make_rt()?;
        let pool = rt
            .block_on(
                AnyPoolOptions::new()
                    .max_connections(1)
                    .connect(&format!("sqlite:{}", path.display())),
            )
            .map_err(|e| e.to_string())?;
        Ok(Self { pool, rt })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        sqlx::any::install_default_drivers();
        let rt = Self::make_rt()?;
        let pool = rt
            .block_on(
                AnyPoolOptions::new()
                    .max_connections(1)
                    .connect("sqlite::memory:"),
            )
            .map_err(|e| e.to_string())?;
        rt.block_on(Self::run_ddl(&pool))
            .map_err(|e| e.to_string())?;
        Ok(Self { pool, rt })
    }

    // ── Settings ──────────────────────────────────────────────────────────────

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.rt.block_on(async {
            sqlx::query("SELECT value FROM settings WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.pool)
                .await
                .ok()
                .flatten()
                .map(|r| r.get::<String, _>(0))
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), sqlx::Error> {
        self.rt.block_on(async {
            sqlx::query(
                "INSERT INTO settings (key, value) VALUES (?, ?)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(key)
            .bind(value)
            .execute(&self.pool)
            .await
            .map(|_| ())
        })
    }

    // ── Listings ──────────────────────────────────────────────────────────────

    pub fn upsert_listing(&self, l: &Listing) -> Result<(), sqlx::Error> {
        let now = Utc::now().timestamp();
        self.rt.block_on(async {
            sqlx::query(
                "INSERT INTO listings (id, title, end_time, price_czk, seller, url, brand, condition, fetched_at, finished, watchers, bidders, highest_bid)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET
                   title = excluded.title, end_time = excluded.end_time,
                   price_czk = excluded.price_czk, seller = excluded.seller,
                   url = excluded.url, brand = excluded.brand,
                   condition = excluded.condition, fetched_at = excluded.fetched_at,
                   watchers = excluded.watchers, bidders = excluded.bidders,
                   highest_bid = excluded.highest_bid"
            )
            .bind(&l.id).bind(&l.title)
            .bind(l.end_time.map(|t| t.timestamp()))
            .bind(l.price_czk).bind(&l.seller).bind(&l.url)
            .bind(&l.brand).bind(&l.condition).bind(now)
            .bind(l.finished as i32)
            .bind(l.watchers).bind(l.bidders).bind(l.highest_bid)
            .execute(&self.pool).await.map(|_| ())
        })
    }

    pub fn update_price_and_status(
        &self,
        id: &str,
        price_czk: Option<i64>,
        finished: bool,
    ) -> Result<(), sqlx::Error> {
        self.rt.block_on(async {
            sqlx::query(
                "UPDATE listings SET price_czk = ?, finished = ?, fetched_at = ? WHERE id = ?",
            )
            .bind(price_czk)
            .bind(finished as i32)
            .bind(Utc::now().timestamp())
            .bind(id)
            .execute(&self.pool)
            .await
            .map(|_| ())
        })
    }

    pub fn get_active_listings(&self) -> Result<Vec<Listing>, sqlx::Error> {
        self.rt.block_on(async {
            let rows = sqlx::query(
                "SELECT id, title, end_time, price_czk, seller, url, brand, condition, fetched_at, finished, watchers, bidders, highest_bid
                 FROM listings WHERE finished = 0 ORDER BY end_time ASC NULLS LAST"
            ).fetch_all(&self.pool).await?;
            Ok(rows.into_iter().map(row_to_listing).collect())
        })
    }

    pub fn get_all_listings(&self) -> Result<Vec<Listing>, sqlx::Error> {
        self.rt.block_on(async {
            let rows = sqlx::query(
                "SELECT id, title, end_time, price_czk, seller, url, brand, condition, fetched_at, finished, watchers, bidders, highest_bid
                 FROM listings ORDER BY end_time ASC NULLS LAST"
            ).fetch_all(&self.pool).await?;
            Ok(rows.into_iter().map(row_to_listing).collect())
        })
    }

    pub fn listing_count(&self) -> i64 {
        self.rt.block_on(async {
            sqlx::query("SELECT COUNT(*) FROM listings")
                .fetch_one(&self.pool)
                .await
                .map(|r| r.get::<i64, _>(0))
                .unwrap_or(0)
        })
    }

    pub fn active_listing_count(&self) -> i64 {
        self.rt.block_on(async {
            sqlx::query("SELECT COUNT(*) FROM listings WHERE finished = 0")
                .fetch_one(&self.pool)
                .await
                .map(|r| r.get::<i64, _>(0))
                .unwrap_or(0)
        })
    }
}

fn row_to_listing(r: sqlx::any::AnyRow) -> Listing {
    Listing {
        id: r.get(0),
        title: r.get(1),
        end_time: r
            .get::<Option<i64>, _>(2)
            .and_then(|t| DateTime::from_timestamp(t, 0)),
        price_czk: r.get(3),
        seller: r.get(4),
        url: r.get(5),
        brand: r.get(6),
        condition: r.get(7),
        fetched_at: DateTime::from_timestamp(r.get::<i64, _>(8), 0).unwrap_or_else(Utc::now),
        finished: r.get::<i32, _>(9) != 0,
        shipping: vec![],
        watchers: r.get(10),
        bidders: r.get(11),
        highest_bid: r.get(12),
    }
}
