//! Standalone scheduler for the Aukro Phones plugin.
//!
//! Runs hourly scans and daily full rescans without the GUI app.
//! Usage: aukro-scheduler --project <path> [--hourly | --daily | --daemon]
//!
//!   --hourly   Run one incremental scan and exit.
//!   --daily    Run one full rescan (price update of all active listings) and exit.
//!   --daemon   Loop forever: hourly scan every hour, full rescan once per day.

#[cfg(not(target_arch = "wasm32"))]
mod native {

    use chrono::Utc;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use timeline::app::importer;
    use timeline::db;
    use timeline::plugin::ImportQueue;
    use timeline::store::BonsaiStore;
    use timeline::workers::WorkerRegistry;

    fn usage() -> ! {
        eprintln!("Usage: aukro-scheduler --project <path> [--hourly | --daily | --daemon]");
        eprintln!("  --hourly   One incremental scan then exit");
        eprintln!("  --daily    One full rescan (price updates) then exit");
        eprintln!("  --daemon   Loop: hourly scan + daily full rescan, forever");
        std::process::exit(2);
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Mode {
        Hourly,
        Daily,
        Daemon,
    }

    pub fn main() {
        let mut args = std::env::args_os().skip(1);
        let mut project_path: Option<PathBuf> = None;
        let mut mode = Mode::Hourly;

        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--project") => {
                    project_path = args.next().map(PathBuf::from);
                }
                Some("--hourly") => {
                    mode = Mode::Hourly;
                }
                Some("--daily") => {
                    mode = Mode::Daily;
                }
                Some("--daemon") => {
                    mode = Mode::Daemon;
                }
                Some(other) if other.starts_with("--") => {
                    eprintln!("Unknown flag: {other}");
                    usage();
                }
                // Allow positional project path as first arg
                Some(_) if project_path.is_none() => {
                    project_path = Some(PathBuf::from(&arg));
                }
                _ => {}
            }
        }

        let project_path = project_path.unwrap_or_else(|| {
            eprintln!("Error: --project path is required");
            usage();
        });
        if !project_path.is_dir() {
            eprintln!(
                "Error: project directory not found: {}",
                project_path.display()
            );
            std::process::exit(1);
        }

        match mode {
            Mode::Hourly => {
                eprintln!("[aukro-scheduler] hourly scan: {}", project_path.display());
                if let Err(e) = run_once(&project_path, RunKind::Hourly) {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
            Mode::Daily => {
                eprintln!("[aukro-scheduler] full rescan: {}", project_path.display());
                if let Err(e) = run_once(&project_path, RunKind::Daily) {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
            Mode::Daemon => {
                eprintln!("[aukro-scheduler] daemon mode: {}", project_path.display());
                daemon_loop(&project_path);
            }
        }
    }

    #[derive(Clone, Copy)]
    enum RunKind {
        Hourly,
        Daily,
    }

    /// Run one scan, wait for the worker to finish, apply imports to BonsaiDB.
    fn run_once(project_path: &PathBuf, kind: RunKind) -> Result<(), String> {
        let queue: ImportQueue = Arc::new(Mutex::new(vec![]));
        let workers = WorkerRegistry::default();
        let path = project_path.clone();
        let q = queue.clone();

        use timeline::plugins::aukro_phones::client::DEFAULT_CATEGORY_URL;
        let cat = DEFAULT_CATEGORY_URL.to_string();

        let (name, args_json, spawn_fn): (
            &str,
            String,
            Box<dyn FnOnce(timeline::workers::WorkerHandle) + Send>,
        ) = match kind {
            RunKind::Hourly => (
                "aukro:scan_now",
                serde_json::json!({"kind": "scan_now", "category_url": &cat}).to_string(),
                Box::new(move |h| {
                    use timeline::plugins::aukro_phones::worker;
                    worker::run_scan_now(path, q, cat, h);
                }),
            ),
            RunKind::Daily => (
                "aukro:full_rescan",
                serde_json::json!({"kind": "full_rescan", "category_url": &cat}).to_string(),
                Box::new(move |h| {
                    use timeline::plugins::aukro_phones::worker;
                    worker::run_full_rescan(path, q, cat, h);
                }),
            ),
        };

        workers.spawn(name, "aukro_phones", args_json, spawn_fn);

        // Wait for worker to finish
        loop {
            std::thread::sleep(Duration::from_millis(500));
            workers.poll();
            let any_active = workers.infos().iter().any(|w| w.status.is_active());
            if !any_active {
                break;
            }
        }

        // Log worker output to stderr
        for info in workers.infos() {
            for entry in &info.log {
                eprintln!("[aukro-scheduler] {entry}");
            }
            if let timeline::workers::WorkerStatus::Error(ref e) = info.status {
                return Err(e.clone());
            }
        }

        // Apply all queued imports to BonsaiDB
        let items: Vec<_> = queue.lock().unwrap().drain(..).collect();
        if items.is_empty() {
            eprintln!("[aukro-scheduler] no new data");
            return Ok(());
        }

        let db = db::open_at(project_path).map_err(|e| format!("BonsaiDB open: {e}"))?;
        let store = BonsaiStore::new(db);
        let mut total_added = 0usize;
        for (plugin_id, data) in items {
            let (added, _) = importer::apply_import(&store, data, Some(&plugin_id));
            total_added += added;
        }
        eprintln!("[aukro-scheduler] {total_added} events added/updated");
        Ok(())
    }

    const HOURLY_SECS: u64 = 3600;
    const DAILY_SECS: u64 = 86400;

    fn daemon_loop(project_path: &PathBuf) {
        let mut last_daily = 0i64; // unix ts of last full rescan

        loop {
            let now = Utc::now().timestamp();

            // Hourly incremental scan
            eprintln!(
                "[aukro-scheduler] {} starting hourly scan",
                Utc::now().format("%Y-%m-%d %H:%M UTC")
            );
            if let Err(e) = run_once(project_path, RunKind::Hourly) {
                eprintln!("[aukro-scheduler] hourly scan error: {e}");
            }

            // Daily full rescan
            if now - last_daily >= DAILY_SECS as i64 {
                eprintln!(
                    "[aukro-scheduler] {} starting daily full rescan",
                    Utc::now().format("%Y-%m-%d %H:%M UTC")
                );
                if let Err(e) = run_once(project_path, RunKind::Daily) {
                    eprintln!("[aukro-scheduler] daily rescan error: {e}");
                } else {
                    last_daily = Utc::now().timestamp();
                }
            }

            eprintln!(
                "[aukro-scheduler] sleeping {}s until next scan…",
                HOURLY_SECS
            );
            std::thread::sleep(Duration::from_secs(HOURLY_SECS));
        }
    }
} // mod native

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}
