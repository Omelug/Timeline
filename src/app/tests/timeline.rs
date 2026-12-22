use egui::{vec2, Pos2, RawInput, Rect};

use super::{cleanup, temp_app};
use chrono::DateTime;

fn run_timeline_frame(app: &mut super::super::App, ctx: &egui::Context) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.timeline_panel(ctx));
}

#[test]
fn timeline_panel_rebuilds_cache_after_events_change() {
    let (mut app, dir) = temp_app();
    let ctx = egui::Context::default();

    let t1 = DateTime::from_timestamp(1_700_000_000, 0);
    app.create_event("First".into(), String::new(), t1);
    run_timeline_frame(&mut app, &ctx);
    assert_eq!(app.timeline_cache_event_indices.len(), 1);
    assert_eq!(
        app.timeline_cache_version,
        app.data_version,
        "cache version should track data version"
    );

    let t2 = DateTime::from_timestamp(1_700_100_000, 0);
    let id2 = app.create_event("Second".into(), String::new(), t2);
    let first_id = app.events()[0].info.id;
    let type_id = app.conn_types()[0].id;
    app.create_connection_with(
        "Arc".into(),
        String::new(),
        type_id,
        std::collections::HashSet::from([first_id, id2]),
    );
    run_timeline_frame(&mut app, &ctx);
    assert_eq!(app.timeline_cache_event_indices.len(), 2);
    assert_eq!(app.timeline_cache_conn_indices.len(), 1);

    app.clear_test_data();
    run_timeline_frame(&mut app, &ctx);
    assert!(app.timeline_cache_event_indices.is_empty());
    assert!(app.timeline_cache_conn_indices.is_empty());
    cleanup(dir);
}
