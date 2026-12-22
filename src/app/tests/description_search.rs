use std::time::{Duration, Instant};

use crate::app::FILTER_DEBOUNCE;

use super::{cleanup, temp_app};

#[test]
fn description_query_commits_after_debounce() {
    let (mut app, dir) = temp_app();
    let ctx = egui::Context::default();
    app.desc_query_draft = "Samsung".to_string();
    app.desc_query_dirty_since = Some(Instant::now());

    app.apply_filter_debounce(&ctx);
    assert_eq!(app.filter.desc_query, "");
    assert!(app.desc_query_dirty_since.is_some());

    app.desc_query_dirty_since = Some(Instant::now() - FILTER_DEBOUNCE - Duration::from_millis(1));
    app.apply_filter_debounce(&ctx);
    assert_eq!(app.filter.desc_query, "Samsung");
    assert!(app.desc_query_dirty_since.is_none());

    cleanup(dir);
}
