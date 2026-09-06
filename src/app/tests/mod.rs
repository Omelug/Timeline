use std::path::PathBuf;
use uuid::Uuid;

mod events;
mod connections;
mod ordering;
mod tags;
mod scenarios;

pub(super) fn temp_app() -> (super::App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("timeline_test_{}", Uuid::new_v4()));
    let app = super::App::open(dir.clone());
    (app, dir)
}

pub(super) fn cleanup(dir: PathBuf) { std::fs::remove_dir_all(dir).ok(); }
