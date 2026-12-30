use crate::plugin::{ViewAction, ViewDrawCtx, ViewPlugin};
use egui::{Color32, FontId};

pub struct AukrePricePlugin;

impl ViewPlugin for AukrePricePlugin {
    fn name(&self) -> &str {
        "Aukro Price"
    }

    fn axis_width(&self, filter: &crate::model::FilterState) -> f32 {
        if filter.show_price_axis { 72.0 } else { 0.0 }
    }

    fn draw_row(&self, painter: &egui::Painter, ctx: ViewDrawCtx) -> Option<ViewAction> {
        if ctx.axis_w == 0.0 {
            return None;
        }

        let desc = &ctx.ev.info.description;
        let price = parse_price(desc);
        let shipping = parse_cheapest_shipping(desc);

        let (text, color) = match (price, shipping) {
            (Some(p), Some(s)) => (format!("{}+{} Kč", p, s), Color32::from_rgb(120, 200, 120)),
            (Some(p), None) => (format!("{} Kč", p), Color32::from_rgb(180, 180, 180)),
            _ => return None,
        };

        painter.text(
            egui::pos2(ctx.axis_x + ctx.axis_w - 2.0, ctx.node_pos.y - 7.0),
            egui::Align2::RIGHT_TOP,
            &text,
            FontId::proportional(10.5),
            color,
        );

        None
    }
}

fn parse_price(desc: &str) -> Option<i64> {
    let marker = "**Aktuální cena:** ";
    let start = desc.find(marker)? + marker.len();
    let rest = &desc[start..];
    let end = rest.find(" Kč")?;
    rest[..end].trim().parse().ok()
}

fn parse_cheapest_shipping(desc: &str) -> Option<i64> {
    // First "- <name>: <N> Kč" line after the Doprava header
    let header = "**Doprava**";
    let after = &desc[desc.find(header)?..];
    for line in after.lines() {
        let line = line.trim();
        if !line.starts_with("- ") {
            continue;
        }
        if let Some(colon) = line.rfind(": ") {
            let rest = &line[colon + 2..];
            if let Some(czk) = rest.strip_suffix(" Kč") {
                if let Ok(n) = czk.trim().parse::<i64>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(price: Option<i64>, shipping: &[(&str, i64)]) -> String {
        let mut s = String::new();
        if let Some(p) = price {
            s.push_str(&format!("**Aktuální cena:** {} Kč\n\n", p));
        }
        if !shipping.is_empty() {
            s.push_str("**Doprava** (od nejlevnější):\n");
            for (name, czk) in shipping {
                s.push_str(&format!("- {name}: {czk} Kč\n"));
            }
        }
        s
    }

    #[test]
    fn parse_price_basic() {
        assert_eq!(parse_price(&desc(Some(1500), &[])), Some(1500));
    }

    #[test]
    fn parse_price_missing() {
        assert_eq!(parse_price("žádná cena tady"), None);
    }

    #[test]
    fn parse_price_with_shipping() {
        let d = desc(Some(2000), &[("Zásilkovna", 49), ("Česká pošta", 89)]);
        assert_eq!(parse_price(&d), Some(2000));
        assert_eq!(parse_cheapest_shipping(&d), Some(49));
    }

    #[test]
    fn parse_cheapest_shipping_missing() {
        assert_eq!(parse_cheapest_shipping(&desc(Some(1000), &[])), None);
    }

    #[test]
    fn parse_cheapest_shipping_free() {
        let d = desc(Some(500), &[("Osobní odběr", 0), ("Zásilkovna", 59)]);
        assert_eq!(parse_cheapest_shipping(&d), Some(0));
    }

    #[test]
    fn parse_cheapest_shipping_single_option() {
        let d = desc(Some(300), &[("DPD", 99)]);
        assert_eq!(parse_cheapest_shipping(&d), Some(99));
    }
}
