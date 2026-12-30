use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqliteConnection};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};

// ── In-memory pool ────────────────────────────────────────────────────────────

pub struct ProxyEntry {
    pub url: String,
    pub in_use: bool,
    pub last_used: Option<DateTime<Utc>>,
    pub sources: Vec<String>,
    pub error_count: i32,
    pub score: i32,
    pub broken: bool,
    pub connected: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct SourceStats {
    pub imported: u32,
    pub success: u32,
    pub errors: u32,
    pub broken: u32,
}

impl SourceStats {
    pub fn rate(&self) -> f32 {
        let total = self.success + self.errors;
        if total == 0 {
            1.0
        } else {
            self.success as f32 / total as f32
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct ProxyListSource {
    pub url: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default = "bool_true")]
    pub enabled: bool,
    #[serde(default = "default_interval", alias = "interval_hours")]
    pub interval_mins: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fetched: Option<DateTime<Utc>>,
}

fn bool_true() -> bool {
    true
}
fn default_interval() -> u64 {
    24 * 60
}

pub struct ProxyPool {
    pub entries: Vec<ProxyEntry>,
    pub enabled: bool,
    pub min_rest_secs: u64,
    pub wake_count: u64,
    pub list_sources: Vec<ProxyListSource>,
    pub source_stats: HashMap<String, SourceStats>,
}

pub enum ProxyRequest {
    Proxy(String),
    NoProxy,
    AllInUse,
}

pub fn source_id_for_url(url: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let domain = url
        .split("//")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url);
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    format!("{}_{:08x}", domain, h.finish() as u32)
}

const PROXY_BROKEN_ERRORS: i32 = 5;
const PROXY_MIN_SCORE: i32 = -10;

impl ProxyPool {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            enabled: false,
            min_rest_secs: 86_400,
            wake_count: 0,
            list_sources: Vec::new(),
            source_stats: HashMap::new(),
        }
    }

    pub fn request(&mut self) -> ProxyRequest {
        if !self.enabled || self.entries.is_empty() {
            return ProxyRequest::NoProxy;
        }
        let now = Utc::now();
        let min_rest = chrono::Duration::seconds(self.min_rest_secs as i64);
        let stats = &self.source_stats;
        // Precompute each candidate's score once instead of recomputing inside max_by.
        let candidates: Vec<(usize, i32, Option<DateTime<Utc>>)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.in_use && !e.broken)
            .filter(|(_, e)| match e.last_used {
                None => true,
                Some(t) => now - t >= min_rest,
            })
            .map(|(i, e)| {
                let source_score = e
                    .sources
                    .iter()
                    .map(|s| (stats.get(s).map_or(1.0_f32, |st| st.rate()) * 1000.0) as i32)
                    .max()
                    .unwrap_or(1000);
                // e.score tracks per-proxy errors (0, -1, -2 … -10); add it so
                // a proxy with repeated individual failures ranks below fresh peers
                // from the same source.
                (i, source_score + e.score, e.last_used)
            })
            .collect();
        let idx = candidates
            .into_iter()
            .max_by(|(_, score_a, used_a), (_, score_b, used_b)| {
                score_a.cmp(score_b).then_with(|| used_b.cmp(used_a))
            })
            .map(|(i, _, _)| i);
        match idx {
            None => {
                // If every non-in_use entry is broken, no amount of waiting will help.
                let all_broken = self.entries.iter().all(|e| e.in_use || e.broken);
                if all_broken {
                    ProxyRequest::NoProxy
                } else {
                    ProxyRequest::AllInUse
                }
            }
            Some(i) => {
                self.entries[i].in_use = true;
                self.entries[i].last_used = Some(now);
                ProxyRequest::Proxy(self.entries[i].url.clone())
            }
        }
    }

    pub fn resolve_auto(&mut self, auto_url: &str, working_url: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == auto_url) {
            e.url = working_url.to_string();
        }
    }

    pub fn release(&mut self, url: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) {
            e.in_use = false;
            e.last_used = Some(Utc::now());
            self.wake_count = self.wake_count.wrapping_add(1);
            db_send(DbOp::UpdateProxy {
                url: e.url.clone(),
                last_used: e.last_used,
                error_count: e.error_count,
                score: e.score,
                broken: e.broken,
                connected: e.connected,
            });
        }
    }

    pub fn report_error(&mut self, url: &str) {
        let Some(e) = self.entries.iter_mut().find(|e| e.url == url) else {
            return;
        };
        e.error_count += 1;
        e.score = (e.score - 1).max(PROXY_MIN_SCORE);
        let just_broken = e.error_count >= PROXY_BROKEN_ERRORS && !e.broken;
        if e.error_count >= PROXY_BROKEN_ERRORS {
            e.broken = true;
        }
        db_send(DbOp::UpdateProxy {
            url: e.url.clone(),
            last_used: e.last_used,
            error_count: e.error_count,
            score: e.score,
            broken: e.broken,
            connected: e.connected,
        });
        let sources = e.sources.clone();
        for sid in &sources {
            let st = self.source_stats.entry(sid.clone()).or_default();
            st.errors += 1;
            if just_broken {
                st.broken += 1;
            }
            db_send(DbOp::SetSourceStats {
                source_id: sid.clone(),
                stats: st.clone(),
            });
        }
        self.wake_count = self.wake_count.wrapping_add(1);
    }

    pub fn report_success(&mut self, url: &str) {
        let Some(e) = self.entries.iter_mut().find(|e| e.url == url) else {
            return;
        };
        e.connected = true;
        db_send(DbOp::UpdateProxy {
            url: e.url.clone(),
            last_used: e.last_used,
            error_count: e.error_count,
            score: e.score,
            broken: e.broken,
            connected: e.connected,
        });
        let sources = e.sources.clone();
        for sid in &sources {
            let st = self.source_stats.entry(sid.clone()).or_default();
            st.success += 1;
            db_send(DbOp::SetSourceStats {
                source_id: sid.clone(),
                stats: st.clone(),
            });
        }
        self.wake_count = self.wake_count.wrapping_add(1);
    }

    fn add_with_source(&mut self, url: String, source_id: Option<&str>) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) {
            if let Some(sid) = source_id {
                if !e.sources.contains(&sid.to_string()) {
                    e.sources.push(sid.to_string());
                    let st = self.source_stats.entry(sid.to_string()).or_default();
                    st.imported += 1;
                    db_send(DbOp::SetSourceStats {
                        source_id: sid.to_string(),
                        stats: st.clone(),
                    });
                    db_send(DbOp::AddProxySource {
                        url: e.url.clone(),
                        source_id: sid.to_string(),
                    });
                }
            }
        } else {
            let sources: Vec<String> = source_id.map(|s| vec![s.to_string()]).unwrap_or_default();
            db_send(DbOp::InsertProxy { url: url.clone() });
            if let Some(sid) = source_id {
                let st = self.source_stats.entry(sid.to_string()).or_default();
                st.imported += 1;
                db_send(DbOp::SetSourceStats {
                    source_id: sid.to_string(),
                    stats: st.clone(),
                });
                db_send(DbOp::AddProxySource {
                    url: url.clone(),
                    source_id: sid.to_string(),
                });
            }
            self.entries.push(ProxyEntry {
                url,
                in_use: false,
                last_used: None,
                sources,
                error_count: 0,
                score: 0,
                broken: false,
                connected: false,
            });
            self.wake_count = self.wake_count.wrapping_add(1);
        }
    }
}

// ── Static pool ───────────────────────────────────────────────────────────────

static POOL: OnceLock<Arc<Mutex<ProxyPool>>> = OnceLock::new();

pub fn pool() -> Arc<Mutex<ProxyPool>> {
    POOL.get_or_init(|| Arc::new(Mutex::new(ProxyPool::new())))
        .clone()
}

pub fn request() -> ProxyRequest {
    pool().lock().unwrap().request()
}
pub fn release(url: &str) {
    pool().lock().unwrap().release(url);
}
pub fn report_error(url: &str) {
    pool().lock().unwrap().report_error(url);
}
pub fn report_success(url: &str) {
    pool().lock().unwrap().report_success(url);
}

// ── DB write channel ──────────────────────────────────────────────────────────

struct ProxyEntryData {
    url: String,
    last_used: Option<DateTime<Utc>>,
    error_count: i32,
    score: i32,
    broken: bool,
    connected: bool,
    sources: Vec<String>,
}

enum DbOp {
    UpdateProxy {
        url: String,
        last_used: Option<DateTime<Utc>>,
        error_count: i32,
        score: i32,
        broken: bool,
        connected: bool,
    },
    SetSourceStats {
        source_id: String,
        stats: SourceStats,
    },
    InsertProxy {
        url: String,
    },
    AddProxySource {
        url: String,
        source_id: String,
    },
    UpdateListSourceFetched {
        url: String,
        fetched: DateTime<Utc>,
    },
    ReplaceProxies {
        entries: Vec<ProxyEntryData>,
    },
    ReplaceListSources {
        sources: Vec<ProxyListSource>,
    },
    SetConfig {
        enabled: bool,
        min_rest_hours: u64,
    },
}

struct DbWriter {
    path: PathBuf,
    tx: SyncSender<DbOp>,
    handle: Option<std::thread::JoinHandle<()>>,
}

static DB_WRITER: OnceLock<Mutex<Option<DbWriter>>> = OnceLock::new();

fn db_writer_slot() -> &'static Mutex<Option<DbWriter>> {
    DB_WRITER.get_or_init(|| Mutex::new(None))
}

/// Ensure the background writer targets `db_path`. Switching projects drops
/// the old sender (the old thread finishes queued ops and exits) and starts a
/// new writer bound to the new project's database.
fn ensure_writer(db_path: &Path) {
    let mut guard = db_writer_slot().lock().unwrap();
    if guard.as_ref().is_some_and(|w| w.path == db_path) {
        return;
    }
    if let Some(old) = guard.take() {
        drop(old.tx);
        if let Some(handle) = old.handle {
            let _ = handle.join();
        }
    }
    let (tx, rx) = mpsc::sync_channel(50_000);
    let path = db_path.to_path_buf();
    let writer_path = path.clone();
    let handle = std::thread::Builder::new()
        .name("proxy-db".into())
        .spawn(move || db_writer_loop(rx, writer_path))
        .expect("spawn proxy db writer");
    *guard = Some(DbWriter {
        path,
        tx,
        handle: Some(handle),
    });
}

fn db_send(op: DbOp) {
    let guard = db_writer_slot().lock().unwrap();
    if let Some(writer) = guard.as_ref() {
        writer.tx.try_send(op).ok();
    }
}

// ── DB writer thread ──────────────────────────────────────────────────────────

fn open_opts(db_path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(std::time::Duration::from_secs(5))
}

fn db_writer_loop(rx: mpsc::Receiver<DbOp>, db_path: PathBuf) {
    if let Some(p) = db_path.parent() {
        std::fs::create_dir_all(p).ok();
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // Open lazily on the first write so the initial connect/init_schema in
    // `load` never races with the writer thread on a fresh database file.
    let mut pool: Option<sqlx::SqlitePool> = None;

    loop {
        let Ok(op) = rx.recv() else { break };
        let pool = pool.get_or_insert_with(|| {
            let pool = rt
                .block_on(
                    SqlitePoolOptions::new()
                        .max_connections(1)
                        .connect_with(open_opts(&db_path)),
                )
                .expect("proxy db writer");
            rt.block_on(init_schema(&pool));
            pool
        });
        let mut batch = vec![op];
        while let Ok(op) = rx.try_recv() {
            batch.push(op);
        }
        rt.block_on(async {
            if let Ok(mut tx) = pool.begin().await {
                for op in batch {
                    apply_db_op(&mut *tx, op).await;
                }
                tx.commit().await.ok();
            }
        });
    }
}

async fn init_schema(pool: &sqlx::SqlitePool) {
    for sql in [
        "CREATE TABLE IF NOT EXISTS pool_config (id INTEGER PRIMARY KEY, enabled INTEGER NOT NULL DEFAULT 0, min_rest_hours INTEGER NOT NULL DEFAULT 24)",
        "INSERT OR IGNORE INTO pool_config (id, enabled, min_rest_hours) VALUES (1, 0, 24)",
        "CREATE TABLE IF NOT EXISTS proxies (url TEXT PRIMARY KEY, last_used TEXT, error_count INTEGER NOT NULL DEFAULT 0, score INTEGER NOT NULL DEFAULT 0, broken INTEGER NOT NULL DEFAULT 0, connected INTEGER NOT NULL DEFAULT 0)",
        "CREATE TABLE IF NOT EXISTS proxy_sources (url TEXT NOT NULL, source_id TEXT NOT NULL, PRIMARY KEY (url, source_id))",
        "CREATE TABLE IF NOT EXISTS source_stats (source_id TEXT PRIMARY KEY, imported INTEGER NOT NULL DEFAULT 0, success INTEGER NOT NULL DEFAULT 0, errors INTEGER NOT NULL DEFAULT 0, broken INTEGER NOT NULL DEFAULT 0)",
        "CREATE TABLE IF NOT EXISTS list_sources (url TEXT PRIMARY KEY, prefix TEXT NOT NULL DEFAULT '', enabled INTEGER NOT NULL DEFAULT 1, interval_mins INTEGER NOT NULL DEFAULT 1440, last_fetched TEXT)",
    ] {
        sqlx::query(sql).execute(pool).await.ok();
    }
}

// SQL statements are kept as constants: the schema is created at runtime in
// `init_schema`, so RustRover's SQL inspections cannot resolve the tables from
// a static data source and would otherwise report false positives.
const SQL_UPDATE_PROXY: &str =
    "UPDATE proxies SET last_used=?, error_count=?, score=?, broken=?, connected=? WHERE url=?";
const SQL_INSERT_SOURCE_STATS: &str = "INSERT OR REPLACE INTO source_stats (source_id, imported, success, errors, broken) VALUES (?,?,?,?,?)";
const SQL_INSERT_PROXY_IGNORE: &str = "INSERT OR IGNORE INTO proxies (url) VALUES (?)";
const SQL_INSERT_PROXY_SOURCE_IGNORE: &str =
    "INSERT OR IGNORE INTO proxy_sources (url, source_id) VALUES (?,?)";
const SQL_UPDATE_LIST_SOURCE_FETCHED: &str = "UPDATE list_sources SET last_fetched=? WHERE url=?";
const SQL_DELETE_PROXY_SOURCES: &str = "DELETE FROM proxy_sources";
const SQL_DELETE_PROXIES: &str = "DELETE FROM proxies";
const SQL_INSERT_PROXY: &str = "INSERT INTO proxies (url, last_used, error_count, score, broken, connected) VALUES (?,?,?,?,?,?)";
const SQL_DELETE_LIST_SOURCES: &str = "DELETE FROM list_sources";
const SQL_INSERT_LIST_SOURCE: &str = "INSERT INTO list_sources (url, prefix, enabled, interval_mins, last_fetched) VALUES (?,?,?,?,?)";
const SQL_UPDATE_POOL_CONFIG: &str =
    "UPDATE pool_config SET enabled=?, min_rest_hours=? WHERE id=1";
const SQL_SELECT_POOL_CONFIG: &str = "SELECT enabled, min_rest_hours FROM pool_config WHERE id=1";
const SQL_SELECT_PROXY_SOURCES: &str = "SELECT url, source_id FROM proxy_sources";
const SQL_SELECT_PROXIES: &str =
    "SELECT url, last_used, error_count, score, broken, connected FROM proxies";
const SQL_SELECT_SOURCE_STATS: &str =
    "SELECT source_id, imported, success, errors, broken FROM source_stats";
const SQL_SELECT_LIST_SOURCES: &str =
    "SELECT url, prefix, enabled, interval_mins, last_fetched FROM list_sources";

async fn apply_db_op(tx: &mut SqliteConnection, op: DbOp) {
    match op {
        DbOp::UpdateProxy {
            url,
            last_used,
            error_count,
            score,
            broken,
            connected,
        } => {
            let lu = last_used.map(|t| t.to_rfc3339());
            sqlx::query(SQL_UPDATE_PROXY)
                .bind(lu)
                .bind(error_count as i64)
                .bind(score as i64)
                .bind(broken as i64)
                .bind(connected as i64)
                .bind(url)
                .execute(&mut *tx)
                .await
                .ok();
        }
        DbOp::SetSourceStats { source_id, stats } => {
            sqlx::query(SQL_INSERT_SOURCE_STATS)
                .bind(source_id)
                .bind(stats.imported as i64)
                .bind(stats.success as i64)
                .bind(stats.errors as i64)
                .bind(stats.broken as i64)
                .execute(&mut *tx)
                .await
                .ok();
        }
        DbOp::InsertProxy { url } => {
            sqlx::query(SQL_INSERT_PROXY_IGNORE)
                .bind(url)
                .execute(&mut *tx)
                .await
                .ok();
        }
        DbOp::AddProxySource { url, source_id } => {
            sqlx::query(SQL_INSERT_PROXY_SOURCE_IGNORE)
                .bind(url)
                .bind(source_id)
                .execute(&mut *tx)
                .await
                .ok();
        }
        DbOp::UpdateListSourceFetched { url, fetched } => {
            sqlx::query(SQL_UPDATE_LIST_SOURCE_FETCHED)
                .bind(fetched.to_rfc3339())
                .bind(url)
                .execute(&mut *tx)
                .await
                .ok();
        }
        DbOp::ReplaceProxies { entries } => {
            sqlx::query(SQL_DELETE_PROXY_SOURCES)
                .execute(&mut *tx)
                .await
                .ok();
            sqlx::query(SQL_DELETE_PROXIES).execute(&mut *tx).await.ok();
            for e in entries {
                let lu = e.last_used.map(|t| t.to_rfc3339());
                sqlx::query(SQL_INSERT_PROXY)
                    .bind(&e.url)
                    .bind(lu)
                    .bind(e.error_count as i64)
                    .bind(e.score as i64)
                    .bind(e.broken as i64)
                    .bind(e.connected as i64)
                    .execute(&mut *tx)
                    .await
                    .ok();
                for src in &e.sources {
                    sqlx::query(SQL_INSERT_PROXY_SOURCE_IGNORE)
                        .bind(&e.url)
                        .bind(src)
                        .execute(&mut *tx)
                        .await
                        .ok();
                }
            }
        }
        DbOp::ReplaceListSources { sources } => {
            sqlx::query(SQL_DELETE_LIST_SOURCES)
                .execute(&mut *tx)
                .await
                .ok();
            for ls in sources {
                let lf = ls.last_fetched.map(|t| t.to_rfc3339());
                sqlx::query(SQL_INSERT_LIST_SOURCE)
                    .bind(&ls.url)
                    .bind(&ls.prefix)
                    .bind(ls.enabled as i64)
                    .bind(ls.interval_mins as i64)
                    .bind(lf)
                    .execute(&mut *tx)
                    .await
                    .ok();
            }
        }
        DbOp::SetConfig {
            enabled,
            min_rest_hours,
        } => {
            sqlx::query(SQL_UPDATE_POOL_CONFIG)
                .bind(enabled as i64)
                .bind(min_rest_hours as i64)
                .execute(&mut *tx)
                .await
                .ok();
        }
    }
}

// ── Load from DB ──────────────────────────────────────────────────────────────

pub fn load(project_path: &Path) {
    std::fs::create_dir_all(project_path).ok();
    let db_path = project_path.join("proxy.sqlite");

    ensure_writer(&db_path);

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let db = rt
        .block_on(
            SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(open_opts(&db_path)),
        )
        .expect("proxy db load");

    rt.block_on(init_schema(&db));

    let arc = pool();
    let mut p = arc.lock().unwrap();

    rt.block_on(async {
        let cfg = sqlx::query(SQL_SELECT_POOL_CONFIG)
            .fetch_optional(&db)
            .await
            .unwrap();
        if let Some(r) = cfg {
            p.enabled = r.get::<i64, _>("enabled") != 0;
            p.min_rest_secs = r.get::<i64, _>("min_rest_hours") as u64 * 3600;
        }

        let mut url_sources: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok(rows) = sqlx::query(SQL_SELECT_PROXY_SOURCES).fetch_all(&db).await {
            for r in &rows {
                url_sources
                    .entry(r.get::<String, _>("url"))
                    .or_default()
                    .push(r.get::<String, _>("source_id"));
            }
        }

        if let Ok(rows) = sqlx::query(SQL_SELECT_PROXIES).fetch_all(&db).await {
            p.entries = rows
                .iter()
                .map(|r| {
                    let url: String = r.get("url");
                    let sources = url_sources.get(&url).cloned().unwrap_or_default();
                    ProxyEntry {
                        url,
                        sources,
                        in_use: false,
                        last_used: r
                            .get::<Option<String>, _>("last_used")
                            .and_then(|s| s.parse().ok()),
                        error_count: r.get::<i64, _>("error_count") as i32,
                        score: r.get::<i64, _>("score") as i32,
                        broken: r.get::<i64, _>("broken") != 0,
                        connected: r.get::<i64, _>("connected") != 0,
                    }
                })
                .collect();
        }

        if let Ok(rows) = sqlx::query(SQL_SELECT_SOURCE_STATS).fetch_all(&db).await {
            p.source_stats = rows
                .iter()
                .map(|r| {
                    (
                        r.get::<String, _>("source_id"),
                        SourceStats {
                            imported: r.get::<i64, _>("imported") as u32,
                            success: r.get::<i64, _>("success") as u32,
                            errors: r.get::<i64, _>("errors") as u32,
                            broken: r.get::<i64, _>("broken") as u32,
                        },
                    )
                })
                .collect();
        }

        if let Ok(rows) = sqlx::query(SQL_SELECT_LIST_SOURCES).fetch_all(&db).await {
            p.list_sources = rows
                .iter()
                .map(|r| ProxyListSource {
                    url: r.get("url"),
                    prefix: r.get("prefix"),
                    enabled: r.get::<i64, _>("enabled") != 0,
                    interval_mins: r.get::<i64, _>("interval_mins") as u64,
                    last_fetched: r
                        .get::<Option<String>, _>("last_fetched")
                        .and_then(|s| s.parse().ok()),
                })
                .collect();
        }
    });

    p.wake_count = p.wake_count.wrapping_add(1);
}

// ── Public API ────────────────────────────────────────────────────────────────

/// Remove save_if_dirty — writes now go through the channel, no polling needed.
pub fn save_if_dirty(_project_path: &Path) {}

pub fn save(_project_path: &Path, enabled: bool, proxies: Vec<String>) {
    let (config_op, replace_op) = {
        let arc = pool();
        let mut p = arc.lock().unwrap();
        p.enabled = enabled;
        let mut old_entries: HashMap<String, ProxyEntry> = HashMap::new();
        for entry in std::mem::take(&mut p.entries) {
            old_entries.entry(entry.url.clone()).or_insert(entry);
        }
        p.entries = proxies
            .into_iter()
            .map(|url| {
                let ex = old_entries.get(&url);
                ProxyEntry {
                    last_used: ex.and_then(|e| e.last_used),
                    sources: ex.map(|e| e.sources.clone()).unwrap_or_default(),
                    error_count: ex.map(|e| e.error_count).unwrap_or(0),
                    score: ex.map(|e| e.score).unwrap_or(0),
                    broken: ex.map(|e| e.broken).unwrap_or(false),
                    connected: ex.map(|e| e.connected).unwrap_or(false),
                    url,
                    in_use: false,
                }
            })
            .collect();
        p.wake_count = p.wake_count.wrapping_add(1);
        let entries = p
            .entries
            .iter()
            .map(|e| ProxyEntryData {
                url: e.url.clone(),
                last_used: e.last_used,
                error_count: e.error_count,
                score: e.score,
                broken: e.broken,
                connected: e.connected,
                sources: e.sources.clone(),
            })
            .collect();
        (
            DbOp::SetConfig {
                enabled,
                min_rest_hours: p.min_rest_secs / 3600,
            },
            DbOp::ReplaceProxies { entries },
        )
    };
    db_send(config_op);
    db_send(replace_op);
}

pub fn merge(_project_path: &Path, proxies: Vec<String>) {
    let arc = pool();
    let mut p = arc.lock().unwrap();
    for url in proxies {
        p.add_with_source(url, None);
    }
    p.wake_count = p.wake_count.wrapping_add(1);
}

pub fn set_min_rest_hours(h: u64) {
    let arc = pool();
    let mut p = arc.lock().unwrap();
    p.min_rest_secs = h * 3600;
    db_send(DbOp::SetConfig {
        enabled: p.enabled,
        min_rest_hours: h,
    });
}

pub fn get_min_rest_hours() -> u64 {
    pool().lock().unwrap().min_rest_secs / 3600
}

pub fn get_list_sources() -> Vec<ProxyListSource> {
    pool().lock().unwrap().list_sources.clone()
}

pub fn get_source_stats() -> HashMap<String, SourceStats> {
    pool().lock().unwrap().source_stats.clone()
}

pub fn set_list_sources(_project_path: &Path, sources: Vec<ProxyListSource>) {
    let arc = pool();
    let mut p = arc.lock().unwrap();
    p.list_sources = sources.clone();
    db_send(DbOp::ReplaceListSources { sources });
}

pub fn parse_proxy_list(text: &str) -> Vec<String> {
    parse_proxy_list_with_prefix(text, "")
}

pub fn parse_proxy_list_with_prefix(text: &str, prefix: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            if let Some(after) = l
                .strip_prefix("socks5://")
                .or_else(|| l.strip_prefix("socks4://"))
                .or_else(|| l.strip_prefix(concat!("http", "://")))
                .or_else(|| l.strip_prefix("https://"))
                .or_else(|| l.strip_prefix("auto://"))
            {
                valid_host_port(after).then(|| l.to_string())
            } else if !l.contains("://") && !l.contains('<') && !l.contains(' ') {
                let pfx = if prefix.is_empty() { "auto://" } else { prefix };
                valid_host_port(l).then(|| format!("{pfx}{l}"))
            } else {
                None
            }
        })
        .collect()
}

fn valid_host_port(s: &str) -> bool {
    let Some((host, port)) = s.rsplit_once(':') else {
        return false;
    };
    if host.is_empty()
        || host.chars().any(char::is_whitespace)
        || host.contains('<')
        || host.contains('>')
    {
        return false;
    }
    matches!(port.parse::<u16>(), Ok(p) if p > 0)
}

fn do_fetch_and_merge(source: ProxyListSource) {
    let Ok(resp) = ureq::get(&source.url).call() else {
        return;
    };
    let Ok(text) = resp.into_string() else { return };
    let fetched = parse_proxy_list_with_prefix(&text, &source.prefix);
    let sid = source_id_for_url(&source.url);
    let arc = pool();
    let mut p = arc.lock().unwrap();

    if let Some(s) = p.list_sources.iter_mut().find(|s| s.url == source.url) {
        let now = Utc::now();
        s.last_fetched = Some(now);
        db_send(DbOp::UpdateListSourceFetched {
            url: source.url.clone(),
            fetched: now,
        });
    }

    // Build dedup set first (O(n)) to avoid O(n²) linear scan in add_with_source.
    // The set borrows from p.entries, so we drop it before mutating entries.
    let fetched_set: std::collections::HashSet<String> = fetched.iter().cloned().collect();
    let actually_new: Vec<String> = fetched
        .into_iter()
        .filter(|u| !p.entries.iter().any(|e| &e.url == u))
        .collect();

    // A proxy re-appearing in the list may be alive again — give it a fresh start.
    for e in p
        .entries
        .iter_mut()
        .filter(|e| fetched_set.contains(&e.url) && e.broken)
    {
        e.broken = false;
        e.error_count = 0;
        e.score = 0;
        db_send(DbOp::UpdateProxy {
            url: e.url.clone(),
            last_used: e.last_used,
            error_count: 0,
            score: 0,
            broken: false,
            connected: e.connected,
        });
    }

    if !actually_new.is_empty() {
        let st = p.source_stats.entry(sid.clone()).or_default();
        st.imported += actually_new.len() as u32;
        let stats_snap = st.clone();
        db_send(DbOp::SetSourceStats {
            source_id: sid.clone(),
            stats: stats_snap,
        });
        for url in actually_new {
            db_send(DbOp::InsertProxy { url: url.clone() });
            db_send(DbOp::AddProxySource {
                url: url.clone(),
                source_id: sid.clone(),
            });
            p.entries.push(ProxyEntry {
                url,
                in_use: false,
                last_used: None,
                sources: vec![sid.clone()],
                error_count: 0,
                score: 0,
                broken: false,
                connected: false,
            });
        }
    }
    p.wake_count = p.wake_count.wrapping_add(1);
}

pub fn fetch_list_source(source: ProxyListSource, _project_path: PathBuf) {
    std::thread::spawn(move || do_fetch_and_merge(source));
}

pub fn check_auto_fetch(_project_path: &Path) {
    let overdue: Vec<ProxyListSource> = {
        let arc = pool();
        let p = arc.lock().unwrap();
        if !p.enabled {
            return;
        }
        let now = Utc::now();
        p.list_sources
            .iter()
            .filter(|s| s.enabled)
            .filter(|s| {
                s.last_fetched
                    .map_or(true, |t| (now - t).num_minutes() >= s.interval_mins as i64)
            })
            .cloned()
            .collect()
    };
    if overdue.is_empty() {
        return;
    }
    // Optimistic: mark fetched now so next frame doesn't re-spawn
    {
        let arc = pool();
        let mut p = arc.lock().unwrap();
        let now = Utc::now();
        for s in &overdue {
            if let Some(src) = p.list_sources.iter_mut().find(|ls| ls.url == s.url) {
                src.last_fetched = Some(now);
                db_send(DbOp::UpdateListSourceFetched {
                    url: s.url.clone(),
                    fetched: now,
                });
            }
        }
    }
    for source in overdue {
        std::thread::spawn(move || do_fetch_and_merge(source));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    fn entry(url: &str, sources: &[&str]) -> ProxyEntry {
        ProxyEntry {
            url: url.to_string(),
            in_use: false,
            last_used: None,
            sources: sources.iter().map(|s| s.to_string()).collect(),
            error_count: 0,
            score: 0,
            broken: false,
            connected: false,
        }
    }

    fn enabled_pool(entries: Vec<ProxyEntry>) -> ProxyPool {
        let mut p = ProxyPool::new();
        p.enabled = true;
        p.entries = entries;
        p
    }

    #[test]
    fn source_stats_rate_defaults_to_one_and_computes_ratio() {
        assert_eq!(SourceStats::default().rate(), 1.0);
        let st = SourceStats {
            success: 3,
            errors: 1,
            ..Default::default()
        };
        assert!((st.rate() - 0.75).abs() < 1e-6);
    }

    #[test]
    fn parse_proxy_list_accepts_schemes_bare_hosts_and_skips_noise() {
        let text = "\
# comment
1.2.3.4:8080
socks5://5.6.7.8:1080
http://9.10.11.12:3128
auto://13.14.15.16:8000
bad line here
http://<script>:80
:80
1.2.3.4:0
1.2.3.4:abc
http://user:pass@1.2.3.4
";
        let list = parse_proxy_list(text);
        assert_eq!(
            list,
            vec![
                "auto://1.2.3.4:8080",
                "socks5://5.6.7.8:1080",
                "http://9.10.11.12:3128",
                "auto://13.14.15.16:8000",
            ]
        );
    }

    #[test]
    fn parse_proxy_list_with_prefix_applies_custom_scheme_to_bare_hosts() {
        let list = parse_proxy_list_with_prefix("1.2.3.4:8080\nsocks4://5.6.7.8:1080\n", "http://");
        assert_eq!(list, vec!["http://1.2.3.4:8080", "socks4://5.6.7.8:1080"]);
    }

    #[test]
    fn source_id_for_url_is_deterministic_and_distinct() {
        let a = source_id_for_url("https://example.com/list.txt");
        let a2 = source_id_for_url("https://example.com/list.txt");
        let b = source_id_for_url("https://example.com/other.txt");
        assert_eq!(a, a2);
        assert!(a.starts_with("example.com_"));
        assert_ne!(a, b);
    }

    #[test]
    fn request_without_enabled_or_entries_returns_no_proxy() {
        let mut p = ProxyPool::new();
        assert!(matches!(p.request(), ProxyRequest::NoProxy));
        p.enabled = true;
        assert!(matches!(p.request(), ProxyRequest::NoProxy));
    }

    #[test]
    fn request_picks_highest_rate_and_marks_in_use() {
        let mut p = enabled_pool(vec![entry("a", &["src-a"]), entry("b", &["src-b"])]);
        p.source_stats.insert(
            "src-a".into(),
            SourceStats {
                success: 1,
                errors: 1,
                ..Default::default()
            },
        );
        p.source_stats.insert(
            "src-b".into(),
            SourceStats {
                success: 9,
                errors: 1,
                ..Default::default()
            },
        );
        match p.request() {
            ProxyRequest::Proxy(url) => assert_eq!(url, "b"),
            _ => panic!("expected proxy"),
        }
        let b = p.entries.iter().find(|e| e.url == "b").unwrap();
        assert!(b.in_use);
        assert!(b.last_used.is_some());
        let a = p.entries.iter().find(|e| e.url == "a").unwrap();
        assert!(!a.in_use);
    }

    #[test]
    fn request_prefers_older_last_used_on_rate_tie() {
        let mut older = entry("older", &["src"]);
        older.last_used = Some(Utc::now() - ChronoDuration::days(5));
        let mut newer = entry("newer", &["src"]);
        newer.last_used = Some(Utc::now() - ChronoDuration::days(2));
        let mut p = enabled_pool(vec![newer, older]);
        p.min_rest_secs = 0;
        match p.request() {
            ProxyRequest::Proxy(url) => assert_eq!(url, "older"),
            _ => panic!("expected proxy"),
        }
    }

    #[test]
    fn request_skips_in_use_broken_and_resting_entries() {
        let mut busy = entry("busy", &["src"]);
        busy.in_use = true;
        let mut broken = entry("broken", &["src"]);
        broken.broken = true;
        let mut resting = entry("resting", &["src"]);
        resting.last_used = Some(Utc::now());
        let mut p = enabled_pool(vec![busy, broken, resting]);
        p.min_rest_secs = 86_400;
        assert!(matches!(p.request(), ProxyRequest::AllInUse));
    }

    #[test]
    fn request_returns_no_proxy_when_all_entries_are_broken() {
        let mut a = entry("a", &["src"]);
        a.broken = true;
        let mut b = entry("b", &["src"]);
        b.broken = true;
        let mut p = enabled_pool(vec![a, b]);
        assert!(matches!(p.request(), ProxyRequest::NoProxy));
    }

    #[test]
    fn release_clears_in_use_and_stamps_last_used() {
        let mut p = enabled_pool(vec![entry("a", &["src"])]);
        let _ = p.request();
        assert!(p.entries[0].in_use);
        let wakes = p.wake_count;
        p.release("a");
        assert!(!p.entries[0].in_use);
        assert!(p.entries[0].last_used.is_some());
        assert!(p.wake_count > wakes);
    }

    #[test]
    fn report_error_marks_broken_after_five_errors_and_clamps_score() {
        let mut p = enabled_pool(vec![entry("a", &["src"])]);
        for _ in 0..12 {
            p.report_error("a");
        }
        let e = &p.entries[0];
        assert!(e.broken);
        assert_eq!(e.error_count, 12);
        assert_eq!(e.score, PROXY_MIN_SCORE);
        let st = p.source_stats.get("src").unwrap();
        assert_eq!(st.errors, 12);
        assert_eq!(st.broken, 1);
    }

    #[test]
    fn report_success_marks_connected_and_increments_stats() {
        let mut p = enabled_pool(vec![entry("a", &["src"])]);
        p.report_success("a");
        p.report_success("a");
        assert!(p.entries[0].connected);
        let st = p.source_stats.get("src").unwrap();
        assert_eq!(st.success, 2);
    }

    #[test]
    fn add_with_source_deduplicates_url_and_adds_new_source() {
        let mut p = ProxyPool::new();
        p.add_with_source("1.2.3.4:8080".into(), Some("src-a"));
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.source_stats["src-a"].imported, 1);
        assert_eq!(p.wake_count, 1);

        p.add_with_source("1.2.3.4:8080".into(), Some("src-a"));
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.source_stats["src-a"].imported, 1);
        assert_eq!(p.entries[0].sources, vec!["src-a"]);

        p.add_with_source("1.2.3.4:8080".into(), Some("src-b"));
        assert_eq!(p.entries[0].sources.len(), 2);
        assert_eq!(p.source_stats["src-b"].imported, 1);
    }

    #[test]
    fn resolve_auto_rewrites_matching_entry() {
        let mut p = enabled_pool(vec![entry("auto://1.2.3.4:80", &[])]);
        p.resolve_auto("auto://1.2.3.4:80", "http://1.2.3.4:80");
        assert_eq!(p.entries[0].url, "http://1.2.3.4:80");
        p.resolve_auto("auto://missing", "http://x:1");
        assert_eq!(p.entries.len(), 1);
    }
}
