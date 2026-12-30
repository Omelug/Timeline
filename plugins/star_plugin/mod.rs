use crate::plugin::{ViewAction, ViewDrawCtx, ViewPlugin};
use egui::{Color32, FontId};

pub struct StarPlugin;

impl ViewPlugin for StarPlugin {
    fn name(&self) -> &str {
        "Star"
    }

    fn axis_width(&self, filter: &crate::model::FilterState) -> f32 {
        if filter.show_star_axis { 24.0 } else { 0.0 }
    }

    fn draw_row(&self, painter: &egui::Painter, ctx: ViewDrawCtx) -> Option<ViewAction> {
        // Only active in vertical mode (axis_x is 0 when disabled)
        if ctx.axis_w == 0.0 {
            return None;
        }

        let star_id = find_root_tag(ctx.tags, "star");
        let useless_id = find_root_tag(ctx.tags, "useless");

        let is_starred = star_id.is_some_and(|id| ctx.ev.info.tags.contains(&id));
        let is_useless = useless_id.is_some_and(|id| ctx.ev.info.tags.contains(&id));

        // Star button — always visible
        let star_label = if is_starred { "★" } else { "☆" };
        let star_color = if is_starred {
            Color32::from_rgb(255, 200, 50)
        } else {
            Color32::from_gray(110)
        };
        let star_pos = egui::pos2(ctx.axis_x + 2.0, ctx.node_pos.y - 7.0);
        painter.text(
            star_pos,
            egui::Align2::LEFT_TOP,
            star_label,
            FontId::proportional(13.0),
            star_color,
        );
        let star_rect = egui::Rect::from_min_size(star_pos, egui::vec2(14.0, 14.0));

        if let Some(pos) = ctx.click {
            if star_rect.contains(pos) {
                return Some(ViewAction::ToggleTag {
                    event_id: ctx.ev.info.id,
                    tag_path: "star".into(),
                });
            }
        }

        // Useless button — only when event has the useless tag
        if is_useless {
            let useless_pos = egui::pos2(ctx.axis_x + 15.0, ctx.node_pos.y - 7.0);
            painter.text(
                useless_pos,
                egui::Align2::LEFT_TOP,
                "✕",
                FontId::proportional(11.0),
                Color32::from_gray(100),
            );
            let useless_rect = egui::Rect::from_min_size(useless_pos, egui::vec2(10.0, 14.0));
            if let Some(pos) = ctx.click {
                if useless_rect.contains(pos) {
                    return Some(ViewAction::RemoveTag {
                        event_id: ctx.ev.info.id,
                        tag_path: "useless".into(),
                    });
                }
            }
        }

        None
    }
}

/// Find a root-level tag UUID by name (prefix == []).
fn find_root_tag(tags: &[crate::model::TagDoc], name: &str) -> Option<uuid::Uuid> {
    tags.iter()
        .find(|t| t.name == name && t.prefix.is_empty())
        .map(|t| t.id)
}
