use std::sync::{Arc, Mutex};
use std::sync::mpsc;
use uuid::Uuid;
use chrono::{DateTime, Utc};
use serde::{Serialize, Deserialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorkerStatus {
    Running,
    Paused(String),  // pause reason shown in workers panel
    Done,
    Error(String),
    Cancelled,
}

impl WorkerStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Running | Self::Paused(_))
    }
}

pub enum WorkerCmd { Pause, Resume, Cancel }

struct WorkerUpdate {
    status: Option<WorkerStatus>,
    message: Option<String>,
    log_entry: Option<String>,
}

pub struct WorkerHandle {
    cmd_rx: mpsc::Receiver<WorkerCmd>,
    update_tx: mpsc::Sender<WorkerUpdate>,
}

impl WorkerHandle {
    /// Pause this worker immediately. Returns true if cancelled.
    pub fn self_pause(&self, msg: impl Into<String>) -> bool {
        let msg = msg.into();
        self.send(WorkerUpdate { status: None, message: Some(msg.clone()), log_entry: None });
        self.block_until_resume(msg)
    }

    /// Like self_pause but also wakes when `should_wake()` returns true (polled every 500ms).
    /// Returns true if cancelled.
    pub fn self_pause_with_wakeup(&self, msg: impl Into<String>, should_wake: impl Fn() -> bool) -> bool {
        let msg = msg.into();
        self.send(WorkerUpdate { status: Some(WorkerStatus::Paused(msg.clone())), message: Some(msg.clone()), log_entry: Some(format!("Paused: {msg}")) });
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            match self.cmd_rx.try_recv() {
                Ok(WorkerCmd::Cancel) => {
                    self.send(WorkerUpdate { status: Some(WorkerStatus::Cancelled), message: None, log_entry: Some("Cancelled".into()) });
                    return true;
                }
                Ok(WorkerCmd::Resume) => {
                    self.send(WorkerUpdate { status: Some(WorkerStatus::Running), message: None, log_entry: Some("Resumed".into()) });
                    return false;
                }
                _ => {}
            }
            if should_wake() {
                self.send(WorkerUpdate { status: Some(WorkerStatus::Running), message: None, log_entry: Some("Resumed (auto)".into()) });
                return false;
            }
        }
    }

    /// Check for commands (non-blocking). Returns true if cancelled.
    pub fn poll(&self) -> bool {
        match self.cmd_rx.try_recv() {
            Ok(WorkerCmd::Cancel) => {
                self.send(WorkerUpdate { status: Some(WorkerStatus::Cancelled), message: None, log_entry: Some("Cancelled".into()) });
                true
            }
            Ok(WorkerCmd::Pause) => self.block_until_resume("Paused by user".into()),
            _ => false,
        }
    }

    pub fn block_until_resume(&self, reason: String) -> bool {
        self.send(WorkerUpdate { status: Some(WorkerStatus::Paused(reason.clone())), message: None, log_entry: Some(format!("Paused: {reason}")) });
        loop {
            match self.cmd_rx.recv() {
                Ok(WorkerCmd::Resume) => {
                    self.send(WorkerUpdate { status: Some(WorkerStatus::Running), message: None, log_entry: Some("Resumed".into()) });
                    return false;
                }
                Ok(WorkerCmd::Cancel) | Err(_) => {
                    self.send(WorkerUpdate { status: Some(WorkerStatus::Cancelled), message: None, log_entry: Some("Cancelled".into()) });
                    return true;
                }
                _ => {}
            }
        }
    }

    /// Update the current status line AND append to the log.
    pub fn message(&self, msg: impl Into<String>) {
        let s = msg.into();
        self.send(WorkerUpdate { status: None, message: Some(s.clone()), log_entry: Some(s) });
    }

    /// Append to the log only (does not update the status line).
    pub fn log(&self, entry: impl Into<String>) {
        self.send(WorkerUpdate { status: None, message: None, log_entry: Some(entry.into()) });
    }

    pub fn error(&self, msg: impl Into<String>) {
        let s = msg.into();
        self.send(WorkerUpdate { status: Some(WorkerStatus::Error(s.clone())), message: None, log_entry: Some(format!("ERROR: {s}")) });
    }

    pub fn done(&self) {
        self.send(WorkerUpdate { status: Some(WorkerStatus::Done), message: None, log_entry: Some("Done".into()) });
    }

    fn send(&self, u: WorkerUpdate) {
        self.update_tx.send(u).ok();
    }
}

const MAX_LOG: usize = 500;

#[derive(Clone, Serialize, Deserialize)]
pub struct WorkerInfo {
    pub id: Uuid,
    pub name: String,
    pub plugin_id: String,
    pub status: WorkerStatus,
    pub message: String,
    pub created_at: DateTime<Utc>,
    pub spawn_args: String,
    pub log: Vec<String>,
}

struct WorkerEntry {
    info: WorkerInfo,
    cmd_tx: mpsc::SyncSender<WorkerCmd>,
    update_rx: mpsc::Receiver<WorkerUpdate>,
}

struct WorkerRegistryInner {
    entries: Vec<WorkerEntry>,
    /// When true, next spawn() wraps the closure to block until first Resume.
    start_paused: bool,
}

#[derive(Clone)]
pub struct WorkerRegistry(Arc<Mutex<WorkerRegistryInner>>);

impl Default for WorkerRegistry {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(WorkerRegistryInner { entries: Vec::new(), start_paused: false })))
    }
}

impl WorkerRegistry {
    /// Set whether the next spawn calls start paused (used during restore).
    pub fn set_start_paused(&self, v: bool) {
        self.0.lock().unwrap().start_paused = v;
    }

    /// Spawn a worker. Returns false if a running/paused worker with the same name exists.
    /// If `set_start_paused(true)` was called, the thread blocks until Resume before running `f`.
    pub fn spawn(
        &self,
        name: impl Into<String>,
        plugin_id: impl Into<String>,
        spawn_args: impl Into<String>,
        f: impl FnOnce(WorkerHandle) + Send + 'static,
    ) -> bool {
        let name = name.into();
        let plugin_id = plugin_id.into();
        let spawn_args = spawn_args.into();

        let mut inner = self.0.lock().unwrap();
        if inner.entries.iter().any(|e| e.info.name == name && e.info.status.is_active()) {
            return false;
        }

        let start_paused = inner.start_paused;
        let (cmd_tx, cmd_rx) = mpsc::sync_channel(8);
        let (update_tx, update_rx) = mpsc::channel();
        let handle = WorkerHandle { cmd_rx, update_tx };

        let info = WorkerInfo {
            id: Uuid::new_v4(),
            name,
            plugin_id,
            status: WorkerStatus::Running,
            message: String::new(),
            created_at: Utc::now(),
            spawn_args,
            log: Vec::new(),
        };
        inner.entries.push(WorkerEntry { info, cmd_tx, update_rx });
        std::thread::spawn(move || {
            if start_paused && handle.block_until_resume("Restored after restart".into()) {
                return;
            }
            f(handle);
        });
        true
    }

    pub fn send_cmd(&self, id: Uuid, cmd: WorkerCmd) {
        let inner = self.0.lock().unwrap();
        if let Some(e) = inner.entries.iter().find(|e| e.info.id == id) {
            e.cmd_tx.try_send(cmd).ok();
        }
    }

    /// Drain pending status updates from all workers. Call each egui frame.
    pub fn poll(&self) {
        let mut inner = self.0.lock().unwrap();
        for entry in inner.entries.iter_mut() {
            while let Ok(u) = entry.update_rx.try_recv() {
                if let Some(s) = u.status { entry.info.status = s; }
                if let Some(m) = u.message { entry.info.message = m; }
                if let Some(e) = u.log_entry {
                    let now = chrono::Utc::now().format("%H:%M:%S").to_string();
                    entry.info.log.push(format!("[{now}] {e}"));
                    if entry.info.log.len() > MAX_LOG {
                        entry.info.log.remove(0);
                    }
                }
            }
        }
    }

    pub fn infos(&self) -> Vec<WorkerInfo> {
        self.0.lock().unwrap().entries.iter().map(|e| e.info.clone()).collect()
    }

    pub fn active_infos(&self) -> Vec<WorkerInfo> {
        self.0.lock().unwrap().entries.iter()
            .filter(|e| e.info.status.is_active())
            .map(|e| e.info.clone())
            .collect()
    }

    pub fn remove_done(&self) {
        self.0.lock().unwrap().entries.retain(|e| e.info.status.is_active());
    }
}
