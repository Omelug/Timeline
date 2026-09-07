use std::sync::{Arc, Mutex, OnceLock};
use std::sync::mpsc::{self, SyncSender};
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Row, AnyConnection};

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
        if total == 0 { 1.0 } else { self.success as f32 / total as f32 }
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

fn bool_true() -> bool { true }
fn default_interval() -> u64 { 24 * 60 }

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
    use std::hash::{Hash, Hasher};
    use std::collections::hash_map::DefaultHasher;
    let domain = url.split("//").nth(1).unwrap_or(url).split('/').next().unwrap_or(url);
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    format!("{}_{:08x}", domain, h.finish() as u32)
}

impl ProxyPool {
    fn new() -> Self {
        Self {
            entries: Vec::new(), enabled: false, min_rest_secs: 86_400,
            wake_count: 0, list_sources: Vec::new(), source_stats: HashMap::new(),
        }
    }

    pub fn request(&mut self) -> ProxyRequest {
        if !self.enabled || self.entries.is_empty() { return ProxyRequest::NoProxy; }
        let now = Utc::now();
        let min_rest = chrono::Duration::seconds(self.min_rest_secs as i64);
        let stats = &self.source_stats;
        let idx = self.entries.iter().enumerate()
            .filter(|(_, e)| !e.in_use && !e.broken)
            .filter(|(_, e)| match e.last_used {
                None => true,
                Some(t) => now - t >= min_rest,
            })
            .max_by(|(_, a), (_, b)| {
                let rate = |e: &ProxyEntry| -> i32 {
                    e.sources.iter()
                        .map(|s| (stats.get(s).map_or(1.0_f32, |st| st.rate()) * 1000.0) as i32)
                        .max().unwrap_or(1000)
                };
                rate(a).cmp(&rate(b)).then_with(|| b.last_used.cmp(&a.last_used))
            })
            .map(|(i, _)| i);
        match idx {
            None => ProxyRequest::AllInUse,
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
                url: e.url.clone(), last_used: e.last_used,
                error_count: e.error_count, score: e.score,
                broken: e.broken, connected: e.connected,
            });
        }
    }

    pub fn report_error(&mut self, url: &str) {
        let Some(e) = self.entries.iter_mut().find(|e| e.url == url) else { return };
        e.error_count += 1;
        e.score = (e.score - 1).max(-10);
        let just_broken = e.error_count >= 5 && !e.broken;
        if e.error_count >= 5 {
            e.broken = true;
            if e.error_count > 0 { e.error_count -= 1; }
        }
        db_send(DbOp::UpdateProxy {
            url: e.url.clone(), last_used: e.last_used,
            error_count: e.error_count, score: e.score,
            broken: e.broken, connected: e.connected,
        });
        let sources = e.sources.clone();
        for sid in &sources {
            let st = self.source_stats.entry(sid.clone()).or_default();
            st.errors += 1;
            if just_broken { st.broken += 1; }
            db_send(DbOp::SetSourceStats { source_id: sid.clone(), stats: st.clone() });
        }
        self.wake_count = self.wake_count.wrapping_add(1);
    }

    pub fn report_success(&mut self, url: &str) {
        let Some(e) = self.entries.iter_mut().find(|e| e.url == url) else { return };
        e.connected = true;
        db_send(DbOp::UpdateProxy {
            url: e.url.clone(), last_used: e.last_used,
            error_count: e.error_count, score: e.score,
            broken: e.broken, connected: e.connected,
        });
        let sources = e.sources.clone();
        for sid in &sources {
            let st = self.source_stats.entry(sid.clone()).or_default();
            st.success += 1;
            db_send(DbOp::SetSourceStats { source_id: sid.clone(), stats: st.clone() });
        }
    }

    fn add_with_source(&mut self, url: String, source_id: Option<&str>) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) {
            if let Some(sid) = source_id {
                if !e.sources.contains(&sid.to_string()) {
                    e.sources.push(sid.to_string());
                    let st = self.source_stats.entry(sid.to_string()).or_default();
                    st.imported += 1;
                    db_send(DbOp::SetSourceStats { source_id: sid.to_string(), stats: st.clone() });
                    db_send(DbOp::AddProxySource { url: e.url.clone(), source_id: sid.to_string() });
                }
            }
        } else {
            let sources: Vec<String> = source_id.map(|s| vec![s.to_string()]).unwrap_or_default();
            db_send(DbOp::InsertProxy { url: url.clone() });
            if let Some(sid) = source_id {
                let st = self.source_stats.entry(sid.to_string()).or_default();
                st.imported += 1;
                db_send(DbOp::SetSourceStats { source_id: sid.to_string(), stats: st.clone() });
                db_send(DbOp::AddProxySource { url: url.clone(), source_id: sid.to_string() });
            }
            self.entries.push(ProxyEntry {
                url, in_use: false, last_used: None,
                sources, error_count: 0, score: 0, broken: false, connected: false,
            });
        }
    }
}

// ── Static pool ───────────────────────────────────────────────────────────────

static POOL: OnceLock<Arc<Mutex<ProxyPool>>> = OnceLock::new();

pub fn pool() -> Arc<Mutex<ProxyPool>> {
    POOL.get_or_init(|| Arc::new(Mutex::new(ProxyPool::new()))).clone()
}

pub fn request() -> ProxyRequest          { pool().lock().unwrap().request() }
pub fn release(url: &str)                 { pool().lock().unwrap().release(url); }
pub fn report_error(url: &str)            { pool().lock().unwrap().report_error(url); }
pub fn report_success(url: &str)          { pool().lock().unwrap().report_success(url); }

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
    UpdateProxy { url: String, last_used: Option<DateTime<Utc>>, error_count: i32, score: i32, broken: bool, connected: bool },
    SetSourceStats { source_id: String, stats: SourceStats },
    InsertProxy { url: String },
    AddProxySource { url: String, source_id: String },
    UpdateListSourceFetched { url: String, fetched: DateTime<Utc> },
    ReplaceProxies { entries: Vec<ProxyEntryData> },
    ReplaceListSources { sources: Vec<ProxyListSource> },
    SetConfig { enabled: bool, min_rest_hours: u64 },
}

static DB_TX: OnceLock<SyncSender<DbOp>> = OnceLock::new();

fn db_send(op: DbOp) {
    if let Some(tx) = DB_TX.get() { tx.try_send(op).ok(); }
}

// ── DB writer thread ──────────────────────────────────────────────────────────

fn db_writer_loop(rx: mpsc::Receiver<DbOp>, db_path: PathBuf) {
    sqlx::any::install_default_drivers();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all().build().unwrap();
    let url = format!("sqlite:{}", db_path.display());
    let pool = rt.block_on(
        sqlx::any::AnyPoolOptions::new().max_connections(1).connect(&url)
    ).expect("proxy db writer");
    rt.block_on(async {
        sqlx::query("PRAGMA journal_mode=WAL").execute(&pool).await.ok();
        init_schema(&pool).await;
    });

    loop {
        let Ok(op) = rx.recv() else { break };
        let mut batch = vec![op];
        while let Ok(op) = rx.try_recv() { batch.push(op); }
        rt.block_on(async {
            if let Ok(mut tx) = pool.begin().await {
                for op in batch { apply_db_op(&mut *tx, op).await; }
                tx.commit().await.ok();
            }
        });
    }
}

async fn init_schema(pool: &sqlx::AnyPool) {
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

async fn apply_db_op(tx: &mut AnyConnection, op: DbOp) {
    match op {
        DbOp::UpdateProxy { url, last_used, error_count, score, broken, connected } => {
            let lu = last_used.map(|t| t.to_rfc3339());
            sqlx::query("UPDATE proxies SET last_used=?, error_count=?, score=?, broken=?, connected=? WHERE url=?")
                .bind(lu).bind(error_count as i64).bind(score as i64)
                .bind(broken as i64).bind(connected as i64).bind(url)
                .execute(&mut *tx).await.ok();
        }
        DbOp::SetSourceStats { source_id, stats } => {
            sqlx::query("INSERT OR REPLACE INTO source_stats (source_id, imported, success, errors, broken) VALUES (?,?,?,?,?)")
                .bind(source_id).bind(stats.imported as i64).bind(stats.success as i64)
                .bind(stats.errors as i64).bind(stats.broken as i64)
                .execute(&mut *tx).await.ok();
        }
        DbOp::InsertProxy { url } => {
            sqlx::query("INSERT OR IGNORE INTO proxies (url) VALUES (?)")
                .bind(url).execute(&mut *tx).await.ok();
        }
        DbOp::AddProxySource { url, source_id } => {
            sqlx::query("INSERT OR IGNORE INTO proxy_sources (url, source_id) VALUES (?,?)")
                .bind(url).bind(source_id).execute(&mut *tx).await.ok();
        }
        DbOp::UpdateListSourceFetched { url, fetched } => {
            sqlx::query("UPDATE list_sources SET last_fetched=? WHERE url=?")
                .bind(fetched.to_rfc3339()).bind(url).execute(&mut *tx).await.ok();
        }
        DbOp::ReplaceProxies { entries } => {
            sqlx::query("DELETE FROM proxy_sources").execute(&mut *tx).await.ok();
            sqlx::query("DELETE FROM proxies").execute(&mut *tx).await.ok();
            for e in entries {
                let lu = e.last_used.map(|t| t.to_rfc3339());
                sqlx::query("INSERT INTO proxies (url, last_used, error_count, score, broken, connected) VALUES (?,?,?,?,?,?)")
                    .bind(&e.url).bind(lu).bind(e.error_count as i64).bind(e.score as i64)
                    .bind(e.broken as i64).bind(e.connected as i64)
                    .execute(&mut *tx).await.ok();
                for src in &e.sources {
                    sqlx::query("INSERT OR IGNORE INTO proxy_sources (url, source_id) VALUES (?,?)")
                        .bind(&e.url).bind(src).execute(&mut *tx).await.ok();
                }
            }
        }
        DbOp::ReplaceListSources { sources } => {
            sqlx::query("DELETE FROM list_sources").execute(&mut *tx).await.ok();
            for ls in sources {
                let lf = ls.last_fetched.map(|t| t.to_rfc3339());
                sqlx::query("INSERT INTO list_sources (url, prefix, enabled, interval_mins, last_fetched) VALUES (?,?,?,?,?)")
                    .bind(&ls.url).bind(&ls.prefix).bind(ls.enabled as i64)
                    .bind(ls.interval_mins as i64).bind(lf)
                    .execute(&mut *tx).await.ok();
            }
        }
        DbOp::SetConfig { enabled, min_rest_hours } => {
            sqlx::query("UPDATE pool_config SET enabled=?, min_rest_hours=? WHERE id=1")
                .bind(enabled as i64).bind(min_rest_hours as i64)
                .execute(&mut *tx).await.ok();
        }
    }
}

// ── Load from DB ──────────────────────────────────────────────────────────────

pub fn load(project_path: &Path) {
    let db_path = project_path.join("proxy.sqlite");

    // Start writer thread once
    if DB_TX.get().is_none() {
        let (tx, rx) = mpsc::sync_channel(50_000);
        if DB_TX.set(tx).is_ok() {
            let path = db_path.clone();
            std::thread::Builder::new()
                .name("proxy-db".into())
                .spawn(move || db_writer_loop(rx, path))
                .expect("spawn proxy db writer");
        }
    }

    sqlx::any::install_default_drivers();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let url = format!("sqlite:{}", db_path.display());
    let db = rt.block_on(
        sqlx::any::AnyPoolOptions::new().max_connections(1).connect(&url)
    ).expect("proxy db load");

    rt.block_on(async {
        sqlx::query("PRAGMA journal_mode=WAL").execute(&db).await.ok();
        init_schema(&db).await;
        migrate_from_json_if_needed(project_path, &db).await;
    });

    let arc = pool();
    let mut p = arc.lock().unwrap();

    rt.block_on(async {
        let cfg = sqlx::query("SELECT enabled, min_rest_hours FROM pool_config WHERE id=1")
            .fetch_optional(&db).await.unwrap();
        if let Some(r) = cfg {
            p.enabled = r.get::<i64, _>("enabled") != 0;
            p.min_rest_secs = r.get::<i64, _>("min_rest_hours") as u64 * 3600;
        }

        let mut url_sources: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok(rows) = sqlx::query("SELECT url, source_id FROM proxy_sources").fetch_all(&db).await {
            for r in &rows {
                url_sources.entry(r.get::<String, _>("url")).or_default()
                    .push(r.get::<String, _>("source_id"));
            }
        }

        if let Ok(rows) = sqlx::query("SELECT url, last_used, error_count, score, broken, connected FROM proxies").fetch_all(&db).await {
            p.entries = rows.iter().map(|r| {
                let url: String = r.get("url");
                let sources = url_sources.get(&url).cloned().unwrap_or_default();
                ProxyEntry {
                    url, sources,
                    in_use: false,
                    last_used: r.get::<Option<String>, _>("last_used").and_then(|s| s.parse().ok()),
                    error_count: r.get::<i64, _>("error_count") as i32,
                    score: r.get::<i64, _>("score") as i32,
                    broken: r.get::<i64, _>("broken") != 0,
                    connected: r.get::<i64, _>("connected") != 0,
                }
            }).collect();
        }

        if let Ok(rows) = sqlx::query("SELECT source_id, imported, success, errors, broken FROM source_stats").fetch_all(&db).await {
            p.source_stats = rows.iter().map(|r| (
                r.get::<String, _>("source_id"),
                SourceStats {
                    imported: r.get::<i64, _>("imported") as u32,
                    success: r.get::<i64, _>("success") as u32,
                    errors: r.get::<i64, _>("errors") as u32,
                    broken: r.get::<i64, _>("broken") as u32,
                },
            )).collect();
        }

        if let Ok(rows) = sqlx::query("SELECT url, prefix, enabled, interval_mins, last_fetched FROM list_sources").fetch_all(&db).await {
            p.list_sources = rows.iter().map(|r| ProxyListSource {
                url: r.get("url"),
                prefix: r.get("prefix"),
                enabled: r.get::<i64, _>("enabled") != 0,
                interval_mins: r.get::<i64, _>("interval_mins") as u64,
                last_fetched: r.get::<Option<String>, _>("last_fetched").and_then(|s| s.parse().ok()),
            }).collect();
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
        p.entries = proxies.into_iter().map(|url| {
            let ex = p.entries.iter().find(|e| e.url == url);
            ProxyEntry {
                last_used: ex.and_then(|e| e.last_used),
                sources: ex.map(|e| e.sources.clone()).unwrap_or_default(),
                error_count: ex.map(|e| e.error_count).unwrap_or(0),
                score: ex.map(|e| e.score).unwrap_or(0),
                broken: ex.map(|e| e.broken).unwrap_or(false),
                connected: ex.map(|e| e.connected).unwrap_or(false),
                url, in_use: false,
            }
        }).collect();
        p.wake_count = p.wake_count.wrapping_add(1);
        let entries = p.entries.iter().map(|e| ProxyEntryData {
            url: e.url.clone(), last_used: e.last_used, error_count: e.error_count,
            score: e.score, broken: e.broken, connected: e.connected, sources: e.sources.clone(),
        }).collect();
        (
            DbOp::SetConfig { enabled, min_rest_hours: p.min_rest_secs / 3600 },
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
    db_send(DbOp::SetConfig { enabled: p.enabled, min_rest_hours: h });
}

pub fn get_min_rest_hours() -> u64 { pool().lock().unwrap().min_rest_secs / 3600 }

pub fn get_list_sources() -> Vec<ProxyListSource> { pool().lock().unwrap().list_sources.clone() }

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
            if let Some(after) = l.strip_prefix("socks5://")
                .or_else(|| l.strip_prefix("socks4://"))
                .or_else(|| l.strip_prefix("http://"))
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
    let Some(colon) = s.rfind(':') else { return false };
    matches!(s[colon + 1..].parse::<u16>(), Ok(p) if p > 0)
}

fn do_fetch_and_merge(source: ProxyListSource) {
    let Ok(resp) = ureq::get(&source.url).call() else { return };
    let Ok(text) = resp.into_string() else { return };
    let proxies = parse_proxy_list_with_prefix(&text, &source.prefix);
    let sid = source_id_for_url(&source.url);
    let arc = pool();
    let mut p = arc.lock().unwrap();
    if let Some(s) = p.list_sources.iter_mut().find(|s| s.url == source.url) {
        let now = Utc::now();
        s.last_fetched = Some(now);
        db_send(DbOp::UpdateListSourceFetched { url: source.url.clone(), fetched: now });
    }
    for url in proxies {
        p.add_with_source(url, Some(&sid));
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
        if !p.enabled { return; }
        let now = Utc::now();
        p.list_sources.iter()
            .filter(|s| s.enabled)
            .filter(|s| s.last_fetched.map_or(true, |t| (now - t).num_minutes() >= s.interval_mins as i64))
            .cloned().collect()
    };
    if overdue.is_empty() { return; }
    // Optimistic: mark fetched now so next frame doesn't re-spawn
    {
        let arc = pool();
        let mut p = arc.lock().unwrap();
        let now = Utc::now();
        for s in &overdue {
            if let Some(src) = p.list_sources.iter_mut().find(|ls| ls.url == s.url) {
                src.last_fetched = Some(now);
                db_send(DbOp::UpdateListSourceFetched { url: s.url.clone(), fetched: now });
            }
        }
    }
    for source in overdue {
        std::thread::spawn(move || do_fetch_and_merge(source));
    }
}

// ── JSON → SQLite migration (runs once on first start after upgrade) ──────────

#[derive(Serialize, Deserialize, Default)]
struct LegacyConfig {
    #[serde(default)]
    enabled: bool,
    #[serde(default = "legacy_min_rest")]
    min_rest_hours: u64,
    #[serde(default)]
    proxies: Vec<LegacyProxy>,
    #[serde(default)]
    list_sources: Vec<ProxyListSource>,
    #[serde(default)]
    source_stats: HashMap<String, SourceStats>,
}

#[derive(Serialize, Deserialize)]
struct LegacyProxy {
    url: String,
    #[serde(default)]
    last_used: Option<DateTime<Utc>>,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    error_count: i32,
    #[serde(default)]
    score: i32,
    #[serde(default)]
    broken: bool,
    #[serde(default)]
    connected: bool,
}

fn legacy_min_rest() -> u64 { 24 }

async fn migrate_from_json_if_needed(project_path: &Path, db: &sqlx::AnyPool) {
    let count: i64 = sqlx::query("SELECT COUNT(*) as cnt FROM proxies")
        .fetch_one(db).await
        .map(|r| r.get::<i64, _>("cnt"))
        .unwrap_or(0);
    if count > 0 { return; }

    let json_path = project_path.join("proxy.json");
    let Ok(s) = std::fs::read_to_string(&json_path) else { return };
    let Ok(cfg) = serde_json::from_str::<LegacyConfig>(&s) else { return };

    if let Ok(mut tx) = db.begin().await {
        sqlx::query("UPDATE pool_config SET enabled=?, min_rest_hours=? WHERE id=1")
            .bind(cfg.enabled as i64).bind(cfg.min_rest_hours as i64)
            .execute(&mut *tx).await.ok();
        for e in &cfg.proxies {
            let lu = e.last_used.map(|t| t.to_rfc3339());
            sqlx::query("INSERT OR IGNORE INTO proxies (url, last_used, error_count, score, broken, connected) VALUES (?,?,?,?,?,?)")
                .bind(&e.url).bind(lu).bind(e.error_count as i64).bind(e.score as i64)
                .bind(e.broken as i64).bind(e.connected as i64)
                .execute(&mut *tx).await.ok();
            for src in &e.sources {
                sqlx::query("INSERT OR IGNORE INTO proxy_sources (url, source_id) VALUES (?,?)")
                    .bind(&e.url).bind(src).execute(&mut *tx).await.ok();
            }
        }
        for ls in &cfg.list_sources {
            let lf = ls.last_fetched.map(|t| t.to_rfc3339());
            sqlx::query("INSERT OR IGNORE INTO list_sources (url, prefix, enabled, interval_mins, last_fetched) VALUES (?,?,?,?,?)")
                .bind(&ls.url).bind(&ls.prefix).bind(ls.enabled as i64)
                .bind(ls.interval_mins as i64).bind(lf)
                .execute(&mut *tx).await.ok();
        }
        for (sid, st) in &cfg.source_stats {
            sqlx::query("INSERT OR IGNORE INTO source_stats (source_id, imported, success, errors, broken) VALUES (?,?,?,?,?)")
                .bind(sid).bind(st.imported as i64).bind(st.success as i64)
                .bind(st.errors as i64).bind(st.broken as i64)
                .execute(&mut *tx).await.ok();
        }
        tx.commit().await.ok();
    }
    std::fs::remove_file(&json_path).ok();
}
