#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::PathBuf;

    use timeline::db;
    use timeline::snapshot::ProjectSnapshot;
    use timeline::store::BonsaiStore;

    fn usage() -> ! {
        eprintln!("Usage: timeline-export <project-dir> [output.json]");
        std::process::exit(2);
    }

    pub fn main() {
        let mut args = std::env::args_os().skip(1);
        let Some(project_dir) = args.next().map(PathBuf::from) else {
            usage();
        };
        if !project_dir.is_dir() {
            eprintln!(
                "error: project directory does not exist: {}",
                project_dir.display()
            );
            std::process::exit(1);
        }
        let output = args.next().map(PathBuf::from);

        let db = db::open_at(&project_dir).unwrap_or_else(|e| {
            eprintln!(
                "error: failed to open BonsaiDB project {}: {e}",
                project_dir.display()
            );
            std::process::exit(1);
        });
        let store = BonsaiStore::new(db);
        let project_name = project_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Timeline");
        let snapshot = ProjectSnapshot::from_store(&store, project_name);
        let json = serde_json::to_string_pretty(&snapshot).expect("serialize snapshot");

        match output {
            Some(path) => {
                if let Some(parent) = path.parent()
                    && let Err(e) = std::fs::create_dir_all(parent)
                {
                    eprintln!("error: cannot create output directory: {e}");
                    std::process::exit(1);
                }
                if let Err(e) = std::fs::write(&path, json) {
                    eprintln!("error: cannot write {}: {e}", path.display());
                    std::process::exit(1);
                }
            }
            None => println!("{json}"),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::main();
}

#[cfg(target_arch = "wasm32")]
fn main() {}
