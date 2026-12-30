use crate::plugin::*;
use std::collections::HashMap;

pub mod client;
pub mod db;
#[cfg(test)]
mod tests;
pub mod worker;

pub struct AurkoPhonesPlugin;

impl SourcePlugin for AurkoPhonesPlugin {
    fn name(&self) -> &str {
        "Aukro Phones"
    }
    fn plugin_id(&self) -> &str {
        "aukro_phones"
    }
    fn description(&self) -> &str {
        "Import phone auction listings from aukro.cz (hourly sync)"
    }
    fn readme(&self) -> &str {
        include_str!("README.md")
    }
    fn import_kind(&self) -> ImportKind {
        ImportKind::Url
    }

    fn render_url_ui(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        ctx: &PluginCtx,
    ) -> (Option<String>, bool) {
        let cur_tab = state
            .entry("aukro_phones::_tab".into())
            .or_insert_with(|| "scan".into())
            .clone();
        ui.horizontal(|ui| {
            for (key, label) in [("scan", "Scan"), ("settings", "Settings")] {
                if ui.selectable_label(cur_tab == key, label).clicked() {
                    state.insert("aukro_phones::_tab".into(), key.into());
                }
            }
        });
        ui.separator();

        match cur_tab.as_str() {
            "settings" => self.render_settings_tab(ui, state, ctx),
            _ => self.render_scan_tab(ui, state, ctx),
        }

        (None, false)
    }

    fn import_url(
        &self,
        _url: &str,
        _settings: &HashMap<String, String>,
    ) -> Result<Vec<ImportData>, String> {
        Err("Use 'Scan now' or start the daemon worker to fetch listings".into())
    }

    fn event_decorations(
        &self,
        ev: &crate::model::EventDoc,
        _tags: &[crate::model::TagDoc],
        now: chrono::DateTime<chrono::Utc>,
    ) -> Vec<crate::plugin::EventDecoration> {
        // Strike through circles for ended auctions
        if ev.time.is_some_and(|t| t < now) {
            vec![crate::plugin::EventDecoration::Strikethrough {
                color: egui::Color32::from_rgba_unmultiplied(200, 80, 80, 180),
            }]
        } else {
            vec![]
        }
    }

    fn node_style(
        &self,
        ev: &crate::model::EventDoc,
        _tags: &[crate::model::TagDoc],
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<crate::plugin::NodeStyle> {
        // Ended auctions = red, active with many bids = slightly larger
        let bid_count = parse_bid_count_from_desc(&ev.info.description);
        if ev.time.is_some_and(|t| t < now) {
            Some(crate::plugin::NodeStyle {
                fill: Some(egui::Color32::from_rgb(180, 60, 60)),
                radius_scale: 1.0,
            })
        } else if bid_count >= 5 {
            Some(crate::plugin::NodeStyle {
                fill: None,
                radius_scale: 1.2,
            })
        } else {
            None
        }
    }

    fn try_respawn(&self, name: &str, args: &str, ctx: &PluginCtx) -> bool {
        let v: serde_json::Value = serde_json::from_str(args).unwrap_or_default();
        let cat = v["category_url"]
            .as_str()
            .unwrap_or(client::DEFAULT_CATEGORY_URL)
            .to_string();
        match v["kind"].as_str() {
            Some("hourly_scan") => {
                let (path, queue) = (ctx.project_path.to_path_buf(), ctx.import_queue.clone());
                ctx.workers.spawn(name, "aukro_phones", args, move |h| {
                    worker::run_hourly_scan(path, queue, cat, h);
                })
            }
            Some("full_rescan") => {
                let (path, queue) = (ctx.project_path.to_path_buf(), ctx.import_queue.clone());
                ctx.workers.spawn(name, "aukro_phones", args, move |h| {
                    worker::run_full_rescan(path, queue, cat, h);
                })
            }
            Some("scan_now") => {
                let (path, queue) = (ctx.project_path.to_path_buf(), ctx.import_queue.clone());
                ctx.workers.spawn(name, "aukro_phones", args, move |h| {
                    worker::run_scan_now(path, queue, cat, h);
                })
            }
            _ => false,
        }
    }
}

fn parse_bid_count_from_desc(desc: &str) -> i64 {
    let marker = "**Příhozy:** ";
    let start = match desc.find(marker) {
        Some(i) => i + marker.len(),
        None => return 0,
    };
    desc[start..]
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

impl AurkoPhonesPlugin {
    fn render_scan_tab(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        ctx: &PluginCtx,
    ) {
        // Status info from db
        let (listing_count, active_count, last_scan) =
            if let Ok(db) = db::ListingDb::open_ro(ctx.project_path) {
                let total = db.listing_count();
                let active = db.active_listing_count();
                let last = db
                    .get_setting("last_seen_id")
                    .map(|_| {
                        db.get_setting("last_full_scan_ts")
                            .and_then(|s| s.parse::<i64>().ok())
                            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                            .map(|dt: chrono::DateTime<chrono::Utc>| {
                                dt.format("%d. %m. %Y %H:%M UTC").to_string()
                            })
                            .unwrap_or_else(|| "never".into())
                    })
                    .unwrap_or_else(|| "never".into());
                (total, active, last)
            } else {
                (0, 0, "not synced yet".into())
            };

        egui::Grid::new("aukro_status")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label("Total listings:");
                ui.label(egui::RichText::new(listing_count.to_string()).weak());
                ui.end_row();
                ui.label("Active listings:");
                ui.label(egui::RichText::new(active_count.to_string()).weak());
                ui.end_row();
                ui.label("Last full rescan:");
                ui.label(egui::RichText::new(&last_scan).weak());
                ui.end_row();
            });

        let cat_url = state
            .get("aukro_phones::category_url")
            .cloned()
            .unwrap_or_else(|| client::DEFAULT_CATEGORY_URL.to_string());

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Scan now").clicked() {
                let (path, queue, cat) = (
                    ctx.project_path.to_path_buf(),
                    ctx.import_queue.clone(),
                    cat_url.clone(),
                );
                let args =
                    serde_json::json!({"kind": "scan_now", "category_url": &cat}).to_string();
                ctx.workers
                    .spawn("aukro:scan_now", "aukro_phones", args, move |h| {
                        worker::run_scan_now(path, queue, cat, h)
                    });
            }
            if ui
                .button("Full rescan")
                .on_hover_text("Recheck all active listings for price updates")
                .clicked()
            {
                let (path, queue, cat) = (
                    ctx.project_path.to_path_buf(),
                    ctx.import_queue.clone(),
                    cat_url.clone(),
                );
                let args =
                    serde_json::json!({"kind": "full_rescan", "category_url": &cat}).to_string();
                ctx.workers
                    .spawn("aukro:full_rescan", "aukro_phones", args, move |h| {
                        worker::run_full_rescan(path, queue, cat, h)
                    });
            }
        });

        let start_hourly = !state.contains_key("aukro_phones::_hourly_started");
        let auto_key = "aukro_phones::auto_start";
        let auto_start = state
            .entry(auto_key.into())
            .or_insert_with(|| "false".into())
            .clone();

        ui.add_space(4.0);
        if auto_start == "true" && start_hourly {
            state.insert("aukro_phones::_hourly_started".into(), "1".into());
            let (path, queue, cat) = (
                ctx.project_path.to_path_buf(),
                ctx.import_queue.clone(),
                cat_url.clone(),
            );
            let args = serde_json::json!({"kind": "hourly_scan", "category_url": &cat}).to_string();
            ctx.workers
                .spawn("aukro:hourly", "aukro_phones", args, move |h| {
                    worker::run_hourly_scan(path, queue, cat, h)
                });
        }

        if ui
            .button(if auto_start == "true" {
                "⏸ Pause auto-sync"
            } else {
                "▶ Start auto-sync"
            })
            .clicked()
        {
            let next = if auto_start == "true" {
                "false"
            } else {
                "true"
            };
            state.insert(auto_key.into(), next.into());
        }
        ui.label(
            egui::RichText::new("Auto-sync runs hourly in the background")
                .small()
                .weak(),
        );
    }

    fn render_settings_tab(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        _ctx: &PluginCtx,
    ) {
        let url = state
            .entry("aukro_phones::category_url".into())
            .or_insert_with(|| client::DEFAULT_CATEGORY_URL.to_string());
        ui.label("Category URL:");
        ui.text_edit_singleline(url);
        ui.label(
            egui::RichText::new("e.g. https://aukro.cz/mobilni-telefony")
                .small()
                .weak(),
        );
        ui.add_space(8.0);
        ui.label("Scan interval: hourly (fixed)");
        ui.add_space(8.0);
        ui.label(egui::RichText::new(
            "To run the scheduler independently of the GUI, use:\n  aukro-scheduler --project <path> --daemon"
        ).small().weak());
    }
}
