use rusqlite::{Connection, Result, params};
use std::path::Path;
use std::collections::HashMap;
use chrono::{DateTime, Utc};

pub struct PluginDb {
    conn: Connection,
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
    #[allow(dead_code)]
    pub fetched_at: DateTime<Utc>,
}

impl PluginDb {
    /// Read-only open — no DDL, safe to call every frame.
    pub fn open_ro(project_path: &Path) -> Result<Self> {
        use rusqlite::OpenFlags;
        let conn = Connection::open_with_flags(
            project_path.join("gsmarena.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Ok(Self { conn })
    }

    pub fn open(project_path: &Path) -> Result<Self> {
        let conn = Connection::open(project_path.join("gsmarena.db"))?;
        conn.execute_batch("
            PRAGMA journal_mode=WAL;
            CREATE TABLE IF NOT EXISTS brands (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                slug TEXT NOT NULL,
                fetched_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS phones (
                id TEXT PRIMARY KEY,
                brand_id TEXT NOT NULL,
                name TEXT NOT NULL,
                url TEXT,
                announced_year INTEGER,
                announced_month INTEGER,
                fetched_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS phone_details (
                phone_id TEXT PRIMARY KEY,
                specs_json TEXT NOT NULL,
                fetched_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
        ")?;
        Ok(Self { conn })
    }

    // ── Settings ──────────────────────────────────────────────────────────────

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn.query_row("SELECT value FROM settings WHERE key=?1", params![key], |r| r.get(0)).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO settings (key,value) VALUES (?1,?2)", params![key, value])?;
        Ok(())
    }

    // ── Brands ────────────────────────────────────────────────────────────────

    pub fn get_brands(&self) -> Result<Vec<Brand>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,name,slug,fetched_at,updated_at FROM brands ORDER BY name"
        )?;
        Ok(stmt.query_map([], |r| Ok(Brand {
            id: r.get(0)?, name: r.get(1)?, slug: r.get(2)?,
            fetched_at: ts(r.get::<_,i64>(3)?), updated_at: ts(r.get::<_,i64>(4)?),
        }))?.filter_map(Result::ok).collect())
    }

    pub fn upsert_brand(&self, b: &Brand) -> Result<()> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO brands (id,name,slug,fetched_at,updated_at) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, slug=excluded.slug, updated_at=?5",
            params![b.id, b.name, b.slug, b.fetched_at.timestamp(), now],
        )?;
        Ok(())
    }

    pub fn brands_fetched_at(&self) -> Option<DateTime<Utc>> {
        self.conn.query_row("SELECT MIN(fetched_at) FROM brands", [], |r| r.get::<_,Option<i64>>(0))
            .ok().flatten().map(ts)
    }

    pub fn brand_count(&self) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM brands", [], |r| r.get(0)).unwrap_or(0)
    }

    // ── Phones ────────────────────────────────────────────────────────────────

    pub fn upsert_phone(&self, p: &Phone) -> Result<()> {
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO phones (id,brand_id,name,url,announced_year,announced_month,fetched_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, url=excluded.url,
             announced_year=excluded.announced_year, announced_month=excluded.announced_month, updated_at=?8",
            params![p.id, p.brand_id, p.name, p.url, p.announced_year, p.announced_month,
                    p.fetched_at.timestamp(), now],
        )?;
        Ok(())
    }

    pub fn get_phones_for_brand(&self, brand_id: &str) -> Result<Vec<Phone>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,brand_id,name,url,announced_year,announced_month,fetched_at,updated_at
             FROM phones WHERE brand_id=?1 ORDER BY announced_year DESC NULLS LAST, name"
        )?;
        Ok(stmt.query_map(params![brand_id], |r| Ok(Phone {
            id: r.get(0)?, brand_id: r.get(1)?, name: r.get(2)?, url: r.get(3)?,
            announced_year: r.get(4)?, announced_month: r.get(5)?,
            fetched_at: ts(r.get::<_,i64>(6)?), updated_at: ts(r.get::<_,i64>(7)?),
        }))?.filter_map(Result::ok).collect())
    }

    pub fn brand_phones_fetched_at(&self, brand_id: &str) -> Option<DateTime<Utc>> {
        self.conn.query_row(
            "SELECT MIN(fetched_at) FROM phones WHERE brand_id=?1",
            params![brand_id], |r| r.get::<_,Option<i64>>(0),
        ).ok().flatten().map(ts)
    }

    pub fn phone_count_for_brand(&self, brand_id: &str) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM phones WHERE brand_id=?1", params![brand_id], |r| r.get(0)).unwrap_or(0)
    }

    // ── Phone details ─────────────────────────────────────────────────────────

    pub fn upsert_phone_detail(
        &self,
        phone_id: &str,
        specs: &HashMap<String, HashMap<String, String>>,
    ) -> Result<()> {
        let specs_json = serde_json::to_string(specs).unwrap_or_default();
        let now = Utc::now().timestamp();
        self.conn.execute(
            "INSERT INTO phone_details (phone_id,specs_json,fetched_at,updated_at)
             VALUES (?1,?2,?3,?4)
             ON CONFLICT(phone_id) DO UPDATE SET specs_json=excluded.specs_json, updated_at=?4",
            params![phone_id, specs_json, now, now],
        )?;
        Ok(())
    }

    pub fn get_phone_detail(&self, phone_id: &str) -> Option<PhoneDetailRow> {
        self.conn.query_row(
            "SELECT specs_json,fetched_at FROM phone_details WHERE phone_id=?1",
            params![phone_id], |r| Ok(PhoneDetailRow {
                specs_json: r.get(0)?, fetched_at: ts(r.get::<_,i64>(1)?),
            }),
        ).ok()
    }

    pub fn detail_fetched_at(&self, phone_id: &str) -> Option<DateTime<Utc>> {
        self.conn.query_row(
            "SELECT fetched_at FROM phone_details WHERE phone_id=?1",
            params![phone_id], |r| r.get::<_,i64>(0),
        ).ok().map(ts)
    }

    /// Delete phone_details rows with empty specs so they will be re-fetched.
    pub fn clear_empty_phone_details(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM phone_details WHERE specs_json='{}' OR specs_json=''",
            [],
        )?)
    }

    pub fn detail_count_for_brand(&self, brand_id: &str) -> i64 {
        self.conn.query_row(
            "SELECT COUNT(*) FROM phone_details pd JOIN phones p ON pd.phone_id=p.id WHERE p.brand_id=?1",
            params![brand_id], |r| r.get(0),
        ).unwrap_or(0)
    }
}

fn ts(epoch: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(epoch, 0).unwrap_or_else(Utc::now)
}
