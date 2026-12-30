use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WorkerStatus {
    Running,
    Paused(String), // pause reason shown in workers panel
    Done,
    Error(String),
    Cancelled,
}

impl WorkerStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Running | Self::Paused(_))
    }
}

pub enum WorkerCmd {
    Pause,
    Resume,
    Cancel,
}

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
        self.send(WorkerUpdate {
            status: None,
            message: Some(msg.clone()),
            log_entry: None,
        });
        self.block_until_resume(msg)
    }

    /// Like self_pause but also wakes when `should_wake()` returns true (polled every 500ms).
    /// Returns true if cancelled.
    pub fn self_pause_with_wakeup(
        &self,
        msg: impl Into<String>,
        should_wake: impl Fn() -> bool,
    ) -> bool {
        let msg = msg.into();
        self.send(WorkerUpdate {
            status: Some(WorkerStatus::Paused(msg.clone())),
            message: Some(msg.clone()),
            log_entry: Some(format!("Paused: {msg}")),
        });
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            match self.cmd_rx.try_recv() {
                Ok(WorkerCmd::Cancel) => {
                    self.send(WorkerUpdate {
                        status: Some(WorkerStatus::Cancelled),
                        message: None,
                        log_entry: Some("Cancelled".into()),
                    });
                    return true;
                }
                Ok(WorkerCmd::Resume) => {
                    self.send(WorkerUpdate {
                        status: Some(WorkerStatus::Running),
                        message: None,
                        log_entry: Some("Resumed".into()),
                    });
                    return false;
                }
                _ => {}
            }
            if should_wake() {
                self.send(WorkerUpdate {
                    status: Some(WorkerStatus::Running),
                    message: None,
                    log_entry: Some("Resumed (auto)".into()),
                });
                return false;
            }
        }
    }

    /// Check for commands (non-blocking). Returns true if cancelled.
    pub fn poll(&self) -> bool {
        match self.cmd_rx.try_recv() {
            Ok(WorkerCmd::Cancel) => {
                self.send(WorkerUpdate {
                    status: Some(WorkerStatus::Cancelled),
                    message: None,
                    log_entry: Some("Cancelled".into()),
                });
                true
            }
            Ok(WorkerCmd::Pause) => self.block_until_resume("Paused by user".into()),
            _ => false,
        }
    }

    pub fn block_until_resume(&self, reason: String) -> bool {
        self.send(WorkerUpdate {
            status: Some(WorkerStatus::Paused(reason.clone())),
            message: None,
            log_entry: Some(format!("Paused: {reason}")),
        });
        loop {
            match self.cmd_rx.recv() {
                Ok(WorkerCmd::Resume) => {
                    self.send(WorkerUpdate {
                        status: Some(WorkerStatus::Running),
                        message: None,
                        log_entry: Some("Resumed".into()),
                    });
                    return false;
                }
                Ok(WorkerCmd::Cancel) | Err(_) => {
                    self.send(WorkerUpdate {
                        status: Some(WorkerStatus::Cancelled),
                        message: None,
                        log_entry: Some("Cancelled".into()),
                    });
                    return true;
                }
                _ => {}
            }
        }
    }

    /// Update the current status line AND append to the log.
    pub fn message(&self, msg: impl Into<String>) {
        let s = msg.into();
        self.send(WorkerUpdate {
            status: None,
            message: Some(s.clone()),
            log_entry: Some(s),
        });
    }

    /// Append to the log only (does not update the status line).
    pub fn log(&self, entry: impl Into<String>) {
        self.send(WorkerUpdate {
            status: None,
            message: None,
            log_entry: Some(entry.into()),
        });
    }

    pub fn error(&self, msg: impl Into<String>) {
        let s = msg.into();
        self.send(WorkerUpdate {
            status: Some(WorkerStatus::Error(s.clone())),
            message: None,
            log_entry: Some(format!("ERROR: {s}")),
        });
    }

    pub fn done(&self) {
        self.send(WorkerUpdate {
            status: Some(WorkerStatus::Done),
            message: None,
            log_entry: Some("Done".into()),
        });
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
        Self(Arc::new(Mutex::new(WorkerRegistryInner {
            entries: Vec::new(),
            start_paused: false,
        })))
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
        if inner
            .entries
            .iter()
            .any(|e| e.info.name == name && e.info.status.is_active())
        {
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
        inner.entries.push(WorkerEntry {
            info,
            cmd_tx,
            update_rx,
        });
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
                if let Some(s) = u.status {
                    entry.info.status = s;
                }
                if let Some(m) = u.message {
                    entry.info.message = m;
                }
                if let Some(e) = u.log_entry {
                    let now = Utc::now().format("%H:%M:%S").to_string();
                    entry.info.log.push(format!("[{now}] {e}"));
                }
            }
            let excess = entry.info.log.len().saturating_sub(MAX_LOG);
            if excess > 0 {
                entry.info.log.drain(0..excess);
            }
        }
    }

    pub fn infos(&self) -> Vec<WorkerInfo> {
        self.0
            .lock()
            .unwrap()
            .entries
            .iter()
            .map(|e| e.info.clone())
            .collect()
    }

    pub fn active_infos(&self) -> Vec<WorkerInfo> {
        self.0
            .lock()
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.info.status.is_active())
            .map(|e| e.info.clone())
            .collect()
    }

    pub fn remove_done(&self) {
        self.0
            .lock()
            .unwrap()
            .entries
            .retain(|e| e.info.status.is_active());
    }

    pub fn remove_one(&self, id: Uuid) {
        self.0.lock().unwrap().entries.retain(|e| e.info.id != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    fn wait_for(mut cond: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        cond()
    }

    #[test]
    fn worker_status_is_active_only_for_running_and_paused() {
        assert!(WorkerStatus::Running.is_active());
        assert!(WorkerStatus::Paused("x".into()).is_active());
        assert!(!WorkerStatus::Done.is_active());
        assert!(!WorkerStatus::Error("e".into()).is_active());
        assert!(!WorkerStatus::Cancelled.is_active());
    }

    #[test]
    fn duplicate_active_spawn_is_rejected_until_done_removed() {
        let reg = WorkerRegistry::default();
        let (tx, rx) = mpsc::channel::<()>();
        assert!(reg.spawn("job", "plugin", "", move |h| {
            let _ = rx.recv();
            h.done();
        }));
        assert!(!reg.spawn("job", "plugin", "", |_| {}));

        tx.send(()).unwrap();
        assert!(wait_for(|| {
            reg.poll();
            reg.infos()
                .iter()
                .any(|i| i.name == "job" && i.status == WorkerStatus::Done)
        }));
        assert!(reg.active_infos().is_empty());
        reg.remove_done();
        assert!(reg.infos().is_empty());
        assert!(reg.spawn("job", "plugin", "", |_| {}));
    }

    #[test]
    fn worker_updates_propagate_to_info_and_log() {
        let reg = WorkerRegistry::default();
        assert!(reg.spawn("job", "plugin", "args", |h| {
            h.message("hello");
            h.log("extra");
            h.error("boom");
        }));
        assert!(wait_for(|| {
            reg.poll();
            let infos = reg.infos();
            infos.first().is_some_and(|i| {
                i.status == WorkerStatus::Error("boom".into())
                    && i.message == "hello"
                    && i.plugin_id == "plugin"
                    && i.spawn_args == "args"
                    && i.log.iter().any(|l| l.contains("hello"))
                    && i.log.iter().any(|l| l.contains("extra"))
                    && i.log.iter().any(|l| l.contains("ERROR: boom"))
            })
        }));
    }

    #[test]
    fn poll_keeps_only_last_max_log_entries() {
        let reg = WorkerRegistry::default();
        assert!(reg.spawn("noisy", "plugin", "", |h| {
            for i in 0..MAX_LOG + 5 {
                h.log(i.to_string());
            }
            h.done();
        }));
        assert!(wait_for(|| {
            reg.poll();
            reg.infos()
                .iter()
                .any(|i| i.status == WorkerStatus::Done && i.log.len() == MAX_LOG)
        }));
        let logs = reg.infos()[0].log.clone();
        assert_eq!(logs.len(), MAX_LOG);
        // 505 log entries + "Done": the last 500 entries are kept.
        assert!(logs.first().unwrap().ends_with("] 6"));
        assert!(logs[MAX_LOG - 2].ends_with("] 504"));
        assert!(logs.last().unwrap().ends_with("] Done"));
    }

    #[test]
    fn start_paused_worker_waits_for_resume_command() {
        let reg = WorkerRegistry::default();
        let ran = Arc::new(AtomicBool::new(false));
        let ran_clone = ran.clone();
        reg.set_start_paused(true);
        assert!(reg.spawn("paused", "plugin", "", move |_| {
            ran_clone.store(true, Ordering::SeqCst);
        }));
        reg.set_start_paused(false);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!ran.load(Ordering::SeqCst));
        let id = reg.infos()[0].id;
        reg.send_cmd(id, WorkerCmd::Resume);
        assert!(wait_for(|| ran.load(Ordering::SeqCst)));
    }
}
