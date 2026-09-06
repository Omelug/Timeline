use std::sync::{Arc, Mutex, OnceLock};
use std::path::Path;
use chrono::{DateTime, Utc};
use serde::{Serialize, Deserialize};

pub struct ProxyEntry {
    pub url: String,
    pub in_use: bool,
    pub last_used: Option<DateTime<Utc>>,
}

pub struct ProxyPool {
    pub entries: Vec<ProxyEntry>,
    pub enabled: bool,
    /// Incremented on release or pool change; workers poll this to auto-wake.
    pub wake_count: u64,
    /// Set whenever last_used changes; cleared by save_if_dirty.
    pub dirty: bool,
}

pub enum ProxyRequest {
    Proxy(String),
    NoProxy,   // pool disabled or empty
    AllInUse,  // enabled + has entries but all in use
}

impl ProxyPool {
    fn new() -> Self {
        Self { entries: Vec::new(), enabled: false, wake_count: 0, dirty: false }
    }

    /// Acquire the best available proxy: never-used first, then least recently used.
    /// Marks it in_use and records acquisition time.
    pub fn request(&mut self) -> ProxyRequest {
        if !self.enabled || self.entries.is_empty() { return ProxyRequest::NoProxy; }
        // None < Some(old) < Some(recent) → min_by_key gives never-used first, then LRU
        let idx = self.entries.iter().enumerate()
            .filter(|(_, e)| !e.in_use)
            .min_by_key(|(_, e)| e.last_used)
            .map(|(i, _)| i);
        match idx {
            None => ProxyRequest::AllInUse,
            Some(i) => {
                self.entries[i].in_use = true;
                self.entries[i].last_used = Some(Utc::now());
                self.dirty = true;
                ProxyRequest::Proxy(self.entries[i].url.clone())
            }
        }
    }

    pub fn release(&mut self, url: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) {
            e.in_use = false;
            e.last_used = Some(Utc::now());
            self.wake_count = self.wake_count.wrapping_add(1);
            self.dirty = true;
        }
    }

    /// Called by scraper after successfully connecting with a detected protocol.
    pub fn resolve_auto(&mut self, auto_url: &str, working_url: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.url == auto_url) {
            e.url = working_url.to_string();
        }
    }
}

static POOL: OnceLock<Arc<Mutex<ProxyPool>>> = OnceLock::new();

pub fn pool() -> Arc<Mutex<ProxyPool>> {
    POOL.get_or_init(|| Arc::new(Mutex::new(ProxyPool::new()))).clone()
}

pub fn request() -> ProxyRequest {
    let arc = pool();
    arc.lock().unwrap().request()
}

pub fn release(url: &str) {
    let arc = pool();
    arc.lock().unwrap().release(url);
}

// ── Serialization ─────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize)]
struct ProxyEntryConfig {
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_used: Option<DateTime<Utc>>,
}

#[derive(Serialize, Deserialize, Default)]
struct ProxyConfig {
    enabled: bool,
    proxies: Vec<ProxyEntryConfig>,
}

pub fn load(project_path: &Path) {
    let cfg: ProxyConfig = std::fs::read_to_string(project_path.join("proxy.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let arc = pool();
    let mut p = arc.lock().unwrap();
    p.enabled = cfg.enabled;
    p.entries = cfg.proxies.into_iter()
        .map(|e| ProxyEntry { url: e.url, in_use: false, last_used: e.last_used })
        .collect();
    p.wake_count = p.wake_count.wrapping_add(1);
    p.dirty = false;
}

/// Write to disk if last_used changed since last save. Called every egui frame.
pub fn save_if_dirty(project_path: &Path) {
    let arc = pool();
    let mut p = arc.lock().unwrap();
    if !p.dirty { return; }
    let cfg = ProxyConfig {
        enabled: p.enabled,
        proxies: p.entries.iter()
            .map(|e| ProxyEntryConfig { url: e.url.clone(), last_used: e.last_used })
            .collect(),
    };
    p.dirty = false;
    drop(p); // release lock before file I/O
    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
        std::fs::write(project_path.join("proxy.json"), json).ok();
    }
}

/// Save proxy list + enabled state (from UI). Preserves last_used for existing URLs.
pub fn save(project_path: &Path, enabled: bool, proxies: Vec<String>) {
    let arc = pool();
    let mut p = arc.lock().unwrap();
    p.enabled = enabled;
    let new_entries: Vec<ProxyEntry> = proxies.into_iter()
        .map(|url| {
            let last_used = p.entries.iter().find(|e| e.url == url).and_then(|e| e.last_used);
            ProxyEntry { url, in_use: false, last_used }
        })
        .collect();
    p.entries = new_entries;
    p.wake_count = p.wake_count.wrapping_add(1);
    let cfg = ProxyConfig {
        enabled,
        proxies: p.entries.iter()
            .map(|e| ProxyEntryConfig { url: e.url.clone(), last_used: e.last_used })
            .collect(),
    };
    drop(p);
    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
        std::fs::write(project_path.join("proxy.json"), json).ok();
    }
}

pub fn parse_proxy_list(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            if l.starts_with("socks5://") || l.starts_with("socks4://") || l.starts_with("http://") {
                Some(l.to_string())
            } else if !l.contains("://") && l.contains(':') {
                Some(format!("auto://{l}"))
            } else {
                None
            }
        })
        .collect()
}
