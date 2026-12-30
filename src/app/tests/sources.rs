use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

use super::{cleanup, temp_app};
use crate::app::{App, LANE_COLORS, Selected};
use crate::model::SourceDoc;

fn add_source(app: &mut App, name: &str) -> uuid::Uuid {
    let source = SourceDoc {
        id: uuid::Uuid::new_v4(),
        name: name.to_string(),
        source_id: None,
        last_synced: None,
        default_folder: None,
        tags: Default::default(),
    };
    let id = source.id;
    app.sources.push(source);
    id
}

fn run_key_frame(app: &mut App, ctx: &egui::Context, key: Key) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
        events: vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.navbar(ctx));
}

#[test]
fn source_colors_do_not_change_when_filter_changes() {
    let (mut app, dir) = temp_app();
    let s1 = add_source(&mut app, "Source 1");
    let s2 = add_source(&mut app, "Source 2");

    let before = app.source_color_map();
    app.filter.source_ids = [s2].into_iter().collect();
    let filtered_one = app.source_color_map();
    app.filter.source_ids = [s1, s2].into_iter().collect();
    let filtered_two = app.source_color_map();

    assert_eq!(before, filtered_one);
    assert_eq!(before, filtered_two);
    assert_eq!(before[&app.sources[0].id], LANE_COLORS[0]);
    assert_eq!(before[&s1], LANE_COLORS[1]);
    assert_eq!(before[&s2], LANE_COLORS[2]);

    cleanup(dir);
}

#[test]
fn arrow_keys_navigate_selected_event_instead_of_stale_source() {
    let (mut app, dir) = temp_app();
    let ev_a = app.create_event("A".into(), String::new(), None);
    let ev_b = app.create_event("B".into(), String::new(), None);
    let s0 = app.sources[0].id;

    let ctx = egui::Context::default();
    app.selected = Some(Selected::Event(ev_a));
    app.selected_source = Some(s0);

    run_key_frame(&mut app, &ctx, Key::ArrowDown);
    assert_eq!(app.selected, Some(Selected::Event(ev_b)));
    assert_eq!(app.selected_source, None);

    cleanup(dir);
}

#[test]
fn source_list_keyboard_navigation_and_space_toggle() {
    let (mut app, dir) = temp_app();
    let _event = app.create_event("Event".into(), String::new(), None);
    let s0 = app.sources[0].id;
    let s1 = add_source(&mut app, "Source 1");
    let s2 = add_source(&mut app, "Source 2");

    let ctx = egui::Context::default();
    app.selected_source = Some(s0);
    app.selected = None;

    run_key_frame(&mut app, &ctx, Key::ArrowDown);
    assert_eq!(app.selected_source, Some(s1));
    assert_eq!(app.selected, None);

    run_key_frame(&mut app, &ctx, Key::ArrowDown);
    assert_eq!(app.selected_source, Some(s2));
    assert_eq!(app.selected, None);

    // Space hides the selected source (all shown → explicit subset).
    run_key_frame(&mut app, &ctx, Key::Space);
    assert!(!app.filter.source_ids.is_empty());
    assert!(!app.filter.source_ids.contains(&s2));
    assert!(app.filter.source_ids.contains(&s0));
    assert!(app.filter.source_ids.contains(&s1));

    // Space again shows it, returning to "all shown".
    run_key_frame(&mut app, &ctx, Key::Space);
    assert!(app.filter.source_ids.is_empty());
    assert!(!app.all_sources_unchecked);

    // Up selects the adjacent source and keeps the event selection empty.
    run_key_frame(&mut app, &ctx, Key::ArrowUp);
    assert_eq!(app.selected_source, Some(s1));
    assert_eq!(app.selected, None);

    cleanup(dir);
}
