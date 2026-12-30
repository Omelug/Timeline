use chrono::{DateTime, Utc};
use sqlx::any::AnyPoolOptions;
use sqlx::{AnyPool, Row};
use std::collections::HashMap;
use std::path::Path;

pub struct PluginDb {
    pool: AnyPool,
    rt: tokio::runtime::Runtime,
}

#[derive(Debug, Clone)]
pub struct Brand {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub fetched_at: DateTime<Utc>,
    #[allow(dead_code)]
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct Phone {
    pub id: String,
    pub brand_id: String,
    pub name: String,
    pub url: Option<String>,
    pub announced_year: Option<i32>,
    pub announced_month: Option<u32>,
    pub fetched_at: DateTime<Utc>,
    #[allow(dead_code)]
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct PhoneDetailRow {
    pub specs_json: String,
    pub variants_json: Option<String>,
    pub fetched_at: DateTime<Utc>,
}

impl PluginDb {
    fn make_rt() -> Result<tokio::runtime::Runtime, String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
    }

    async fn run_ddl(pool: &AnyPool, sqlite: bool) -> Result<(), sqlx::Error> {
        if sqlite {
            sqlx::query("PRAGMA journal_mode=WAL").execute(pool).await?;
        }
        for sql in [
            "CREATE TABLE IF NOT EXISTS brands (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, slug TEXT NOT NULL,
                fetched_at BIGINT NOT NULL, updated_at BIGINT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS phones (
                id TEXT PRIMARY KEY, brand_id TEXT NOT NULL, name TEXT NOT NULL,
                url TEXT, announced_year INTEGER, announced_month INTEGER,
                fetched_at BIGINT NOT NULL, updated_at BIGINT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS phone_details (
                phone_id TEXT PRIMARY KEY, specs_json TEXT NOT NULL,
                variants_json TEXT,
                fetched_at BIGINT NOT NULL, updated_at BIGINT NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY, value TEXT NOT NULL
            )",
        ] {
            sqlx::query(sql).execute(pool).await?;
        }
        // Migration for existing DBs: add variants_json column if missing (error = already exists, ignore)
        let _ = sqlx::query("ALTER TABLE phone_details ADD COLUMN variants_json TEXT")
            .execute(pool)
            .await;
        Ok(())
    }

    fn open_url(url: &str, with_ddl: bool) -> Result<Self, String> {
        sqlx::any::install_default_drivers();
        let rt = Self::make_rt()?;
        let pool = rt
            .block_on(AnyPoolOptions::new().max_connections(5).connect(url))
            .map_err(|e| e.to_string())?;
        if with_ddl {
            rt.block_on(Self::run_ddl(&pool, url.starts_with("sqlite:")))
                .map_err(|e| e.to_string())?;
        }
        Ok(Self { pool, rt })
    }

    pub fn open(project_path: &Path) -> Result<Self, String> {
        // ?mode=rwc: create file if missing (sqlx default is create_if_missing=false)
        let url = format!(
            "sqlite:{}?mode=rwc",
            project_path.join("gsmarena.db").display()
        );
        Self::open_url(&url, true)
    }

    pub fn open_ro(project_path: &Path) -> Result<Self, String> {
        let path = project_path.join("gsmarena.db");
        if !path.exists() {
            return Err("gsmarena.db not found".into());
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
        // max_connections(1): in-memory SQLite is per-connection, one pool connection = one DB
        sqlx::any::install_default_drivers();
        let rt = Self::make_rt()?;
        let pool = rt
            .block_on(
                AnyPoolOptions::new()
                    .max_connections(1)
                    .connect("sqlite::memory:"),
            )
            .map_err(|e| e.to_string())?;
        rt.block_on(Self::run_ddl(&pool, true))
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

    // ── Brands ────────────────────────────────────────────────────────────────

    pub fn get_brands(&self) -> Result<Vec<Brand>, sqlx::Error> {
        self.rt.block_on(async {
            let rows = sqlx::query(
                "SELECT id, name, slug, fetched_at, updated_at FROM brands ORDER BY name",
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| Brand {
                    id: r.get(0),
                    name: r.get(1),
                    slug: r.get(2),
                    fetched_at: ts(r.get::<i64, _>(3)),
                    updated_at: ts(r.get::<i64, _>(4)),
                })
                .collect())
        })
    }

    /// Returns (brand_id, phone_count, detail_count) for all brands in one round-trip.
    pub fn get_brand_counts(&self) -> Result<HashMap<String, (usize, usize)>, sqlx::Error> {
        self.rt.block_on(async {
            let phones = sqlx::query("SELECT brand_id, COUNT(*) FROM phones GROUP BY brand_id")
                .fetch_all(&self.pool)
                .await?;
            let details = sqlx::query(
                "SELECT p.brand_id, COUNT(*) FROM phone_details pd
                 JOIN phones p ON pd.phone_id = p.id GROUP BY p.brand_id",
            )
            .fetch_all(&self.pool)
            .await?;
            let mut map: HashMap<String, (usize, usize)> = HashMap::new();
            for r in phones {
                *map.entry(r.get::<String, _>(0)).or_default() = (r.get::<i64, _>(1) as usize, 0);
            }
            for r in details {
                map.entry(r.get::<String, _>(0)).or_default().1 = r.get::<i64, _>(1) as usize;
            }
            Ok(map)
        })
    }

    pub fn upsert_brand(&self, b: &Brand) -> Result<(), sqlx::Error> {
        let now = Utc::now().timestamp();
        self.rt.block_on(async {
            sqlx::query(
                "INSERT INTO brands (id, name, slug, fetched_at, updated_at) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name, slug = excluded.slug, updated_at = excluded.updated_at",
            )
            .bind(&b.id)
            .bind(&b.name)
            .bind(&b.slug)
            .bind(b.fetched_at.timestamp())
            .bind(now)
            .execute(&self.pool)
            .await
            .map(|_| ())
        })
    }

    pub fn brands_fetched_at(&self) -> Option<DateTime<Utc>> {
        self.rt.block_on(async {
            sqlx::query("SELECT MIN(fetched_at) FROM brands")
                .fetch_one(&self.pool)
                .await
                .ok()
                .and_then(|r| r.get::<Option<i64>, _>(0))
                .map(ts)
        })
    }

    pub fn brand_count(&self) -> i64 {
        self.rt.block_on(async {
            sqlx::query("SELECT COUNT(*) FROM brands")
                .fetch_one(&self.pool)
                .await
                .map(|r| r.get::<i64, _>(0))
                .unwrap_or(0)
        })
    }

    // ── Phones ────────────────────────────────────────────────────────────────

    pub fn upsert_phone(&self, p: &Phone) -> Result<(), sqlx::Error> {
        let now = Utc::now().timestamp();
        self.rt.block_on(async {
            sqlx::query(
                "INSERT INTO phones
                   (id, brand_id, name, url, announced_year, announced_month, fetched_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name, url = excluded.url,
                   announced_year = excluded.announced_year,
                   announced_month = excluded.announced_month,
                   updated_at = excluded.updated_at"
            ).bind(&p.id).bind(&p.brand_id).bind(&p.name).bind(&p.url)
             .bind(p.announced_year).bind(p.announced_month.map(|m| m as i32))
             .bind(p.fetched_at.timestamp()).bind(now)
             .execute(&self.pool).await.map(|_| ())
        })
    }

    pub fn get_phones_for_brand(&self, brand_id: &str) -> Result<Vec<Phone>, sqlx::Error> {
        self.rt.block_on(async {
            let rows = sqlx::query(
                "SELECT id, brand_id, name, url, announced_year, announced_month, fetched_at, updated_at
                 FROM phones WHERE brand_id = ?
                 ORDER BY announced_year DESC NULLS LAST, name"
            ).bind(brand_id).fetch_all(&self.pool).await?;
            Ok(rows.into_iter().map(|r| Phone {
                id: r.get(0), brand_id: r.get(1), name: r.get(2),
                url: r.get(3),
                announced_year: r.get::<Option<i32>, _>(4),
                announced_month: r.get::<Option<i32>, _>(5).map(|m| m as u32),
                fetched_at: ts(r.get::<i64, _>(6)),
                updated_at: ts(r.get::<i64, _>(7)),
            }).collect())
        })
    }

    pub fn brand_phones_fetched_at(&self, brand_id: &str) -> Option<DateTime<Utc>> {
        self.rt.block_on(async {
            sqlx::query("SELECT MIN(fetched_at) FROM phones WHERE brand_id = ?")
                .bind(brand_id)
                .fetch_one(&self.pool)
                .await
                .ok()
                .and_then(|r| r.get::<Option<i64>, _>(0))
                .map(ts)
        })
    }

    pub fn phone_count_for_brand(&self, brand_id: &str) -> i64 {
        self.rt.block_on(async {
            sqlx::query("SELECT COUNT(*) FROM phones WHERE brand_id = ?")
                .bind(brand_id)
                .fetch_one(&self.pool)
                .await
                .map(|r| r.get::<i64, _>(0))
                .unwrap_or(0)
        })
    }

    // ── Phone details ─────────────────────────────────────────────────────────

    pub fn upsert_phone_detail(
        &self,
        phone_id: &str,
        specs: &HashMap<String, HashMap<String, String>>,
        variants: &[(String, String, String)],
    ) -> Result<(), sqlx::Error> {
        let specs_json = serde_json::to_string(specs).unwrap_or_default();
        let variants_json = serde_json::to_string(variants).ok();
        let now = Utc::now().timestamp();
        self.rt.block_on(async {
            sqlx::query(
                "INSERT INTO phone_details (phone_id, specs_json, variants_json, fetched_at, updated_at)
                 VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(phone_id) DO UPDATE SET
                   specs_json = excluded.specs_json,
                   variants_json = excluded.variants_json,
                   updated_at = excluded.updated_at"
            ).bind(phone_id).bind(&specs_json).bind(&variants_json).bind(now).bind(now)
             .execute(&self.pool).await.map(|_| ())
        })
    }

    pub fn get_phone_detail(&self, phone_id: &str) -> Option<PhoneDetailRow> {
        self.rt.block_on(async {
            sqlx::query("SELECT specs_json, variants_json, fetched_at FROM phone_details WHERE phone_id = ?")
                .bind(phone_id)
                .fetch_optional(&self.pool).await.ok()
                .flatten()
                .map(|r| PhoneDetailRow {
                    specs_json: r.get(0),
                    variants_json: r.get(1),
                    fetched_at: ts(r.get::<i64, _>(2)),
                })
        })
    }

    pub fn detail_fetched_at(&self, phone_id: &str) -> Option<DateTime<Utc>> {
        self.rt.block_on(async {
            sqlx::query("SELECT fetched_at FROM phone_details WHERE phone_id = ?")
                .bind(phone_id)
                .fetch_optional(&self.pool)
                .await
                .ok()
                .flatten()
                .map(|r| ts(r.get::<i64, _>(0)))
        })
    }

    pub fn detail_count_for_brand(&self, brand_id: &str) -> i64 {
        self.rt.block_on(async {
            sqlx::query(
                "SELECT COUNT(*) FROM phone_details pd
                 JOIN phones p ON pd.phone_id = p.id WHERE p.brand_id = ?",
            )
            .bind(brand_id)
            .fetch_one(&self.pool)
            .await
            .map(|r| r.get::<i64, _>(0))
            .unwrap_or(0)
        })
    }

    pub fn clear_empty_phone_details(&self) -> Result<usize, sqlx::Error> {
        self.rt.block_on(async {
            let r =
                sqlx::query("DELETE FROM phone_details WHERE specs_json = '{}' OR specs_json = ''")
                    .execute(&self.pool)
                    .await?;
            Ok(r.rows_affected() as usize)
        })
    }
}

fn ts(epoch: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(epoch, 0).unwrap_or_else(Utc::now)
}
