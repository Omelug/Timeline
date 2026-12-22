use super::{cleanup, temp_app};
use crate::app::{App, Selected};
use egui::{Pos2, RawInput, Rect, vec2};

fn run_right_panel_frame(app: &mut App, ctx: &egui::Context) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| app.right_panel(ctx));
}

fn persisted_panel_width(ctx: &egui::Context) -> f32 {
    egui::containers::panel::PanelState::load(ctx, egui::Id::new("right_panel"))
        .map(|s| s.rect.width())
        .unwrap_or(0.0)
}

#[test]
fn short_content_does_not_shrink_panel() {
    let (mut app, dir) = temp_app();
    app.selected = None;
    let ctx = egui::Context::default();
    for _ in 0..5 {
        run_right_panel_frame(&mut app, &ctx);
    }
    assert!(
        (app.right_panel_width - 320.0).abs() < 0.5,
        "stored width: {}",
        app.right_panel_width
    );
    assert!(
        (persisted_panel_width(&ctx) - 320.0).abs() < 0.5,
        "panel width: {}",
        persisted_panel_width(&ctx)
    );
    cleanup(dir);
}

#[test]
fn long_markdown_does_not_expand_panel() {
    let (mut app, dir) = temp_app();
    let long = "x".repeat(500);
    let desc = format!("| a | b |\n|---|---|\n| {long} | {long} |");
    let id = app.create_event("Event".into(), desc, None);
    app.selected = Some(Selected::Event(id));

    let ctx = egui::Context::default();
    for _ in 0..5 {
        run_right_panel_frame(&mut app, &ctx);
    }
    assert!(
        (app.right_panel_width - 320.0).abs() < 0.5,
        "stored width: {}",
        app.right_panel_width
    );
    assert!(
        (persisted_panel_width(&ctx) - 320.0).abs() < 0.5,
        "panel rect: {:?}, stored: {}",
        egui::containers::panel::PanelState::load(&ctx, egui::Id::new("right_panel"))
            .map(|s| s.rect),
        app.right_panel_width
    );
    cleanup(dir);
}

#[test]
fn stored_panel_width_is_preserved() {
    let (mut app, dir) = temp_app();
    app.right_panel_width = 480.0;
    app.selected = None;
    let ctx = egui::Context::default();
    for _ in 0..5 {
        run_right_panel_frame(&mut app, &ctx);
    }
    assert!((app.right_panel_width - 480.0).abs() < 0.5);
    assert!((persisted_panel_width(&ctx) - 480.0).abs() < 0.5);
    cleanup(dir);
}

#[test]
fn panel_is_restored_after_window_was_too_narrow() {
    let (mut app, dir) = temp_app();
    let ctx = egui::Context::default();
    // A narrow viewport clamps the rendered panel width, but must not overwrite
    // the user's stored width.
    let narrow = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 720.0))),
        ..Default::default()
    };
    let _ = ctx.run(narrow, |ctx| app.right_panel(ctx));
    assert!(
        (app.right_panel_width - 320.0).abs() < 0.5,
        "stored width: {}",
        app.right_panel_width
    );

    for _ in 0..5 {
        run_right_panel_frame(&mut app, &ctx);
    }
    assert!(
        (persisted_panel_width(&ctx) - 320.0).abs() < 0.5,
        "panel width: {}",
        persisted_panel_width(&ctx)
    );
    cleanup(dir);
}
