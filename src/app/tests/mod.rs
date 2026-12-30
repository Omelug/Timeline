pub mod scenarios;
pub(super) mod test_panel;

#[cfg(test)]
mod connections;
#[cfg(test)]
mod description_search;
#[cfg(test)]
mod events;
#[cfg(test)]
mod imports;
#[cfg(test)]
mod ordering;
#[cfg(test)]
mod right_panel;
#[cfg(test)]
mod run_scenarios;
#[cfg(test)]
mod selection;
#[cfg(test)]
mod sources;
#[cfg(test)]
mod tags;
#[cfg(test)]
mod timeline;
#[cfg(test)]
mod view_plugins;
#[cfg(test)]
mod web_snapshot;

#[cfg(test)]
pub(super) fn temp_app() -> (super::App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("timeline_test_{}", uuid::Uuid::new_v4()));
    let app = super::App::open(dir.clone());
    (app, dir)
}

#[cfg(test)]
pub(super) fn cleanup(dir: std::path::PathBuf) {
    std::fs::remove_dir_all(dir).ok();
}
