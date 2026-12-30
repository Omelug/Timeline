use crate::plugin::{ViewAction, ViewDrawCtx, ViewPlugin};
use egui::{Color32, FontId};

pub struct AukreWatchersPlugin;

impl ViewPlugin for AukreWatchersPlugin {
    fn name(&self) -> &str {
        "Aukro Watchers"
    }

    fn axis_width(&self, filter: &crate::model::FilterState) -> f32 {
        if filter.show_watchers_axis { 46.0 } else { 0.0 }
    }

    fn draw_row(&self, painter: &egui::Painter, ctx: ViewDrawCtx) -> Option<ViewAction> {
        if ctx.axis_w == 0.0 {
            return None;
        }

        let desc = &ctx.ev.info.description;
        let watchers = parse_field(desc, "**Sledující:** ");
        let bidders = parse_field(desc, "**Příhozy:** ");

        // Show watchers with eye icon, bidders with hammer; color by activity
        if let Some(w) = watchers {
            let color = if w >= 10 {
                Color32::from_rgb(60, 220, 100)
            } else if w > 0 {
                Color32::from_rgb(220, 180, 40)
            } else {
                Color32::from_gray(130)
            };
            painter.text(
                egui::pos2(ctx.axis_x + 2.0, ctx.node_pos.y - 7.0),
                egui::Align2::LEFT_TOP,
                format!("w{w}"),
                FontId::proportional(10.5),
                color,
            );
        }
        if let Some(b) = bidders {
            let color = if b >= 5 {
                Color32::from_rgb(255, 140, 20)
            } else if b > 0 {
                Color32::from_rgb(220, 160, 60)
            } else {
                Color32::from_gray(130)
            };
            painter.text(
                egui::pos2(ctx.axis_x + ctx.axis_w - 2.0, ctx.node_pos.y - 7.0),
                egui::Align2::RIGHT_TOP,
                format!("b{b}"),
                FontId::proportional(10.5),
                color,
            );
        }

        None
    }
}

fn parse_field(desc: &str, marker: &str) -> Option<i64> {
    let start = desc.find(marker)? + marker.len();
    desc[start..].split_whitespace().next()?.parse().ok()
}
