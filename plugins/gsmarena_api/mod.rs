use crate::plugin::*;
use std::collections::HashMap;

pub mod db;
pub mod scraper;
pub use crate::plugins::spec_map;
pub mod worker;
#[cfg(test)]
mod tests;

pub struct GsmarenaPlugin;

impl SourcePlugin for GsmarenaPlugin {
    fn name(&self) -> &str { "GSMArena" }
    fn plugin_id(&self) -> &str { "gsmarena_api" }
    fn description(&self) -> &str { "Import phone models from GSMArena (native Rust scraper)" }
    fn readme(&self) -> &str { include_str!("README.md") }
    fn import_kind(&self) -> ImportKind { ImportKind::Url }

    fn render_url_ui(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        ctx: &PluginCtx,
    ) -> (Option<String>, bool) {
        let cur_tab = state.entry("gsmarena_api::_tab".into()).or_insert_with(|| "import".into()).clone();
        ui.horizontal(|ui| {
            for (key, label) in [("import", "Import"), ("settings", "Settings")] {
                if ui.selectable_label(cur_tab == key, label).clicked() {
                    state.insert("gsmarena_api::_tab".into(), key.into());
                }
            }
        });
        ui.separator();

        match cur_tab.as_str() {
            "settings" => self.render_settings_tab(ui, state, ctx),
            _ => self.render_import_tab(ui, state, ctx),
        }

        (None, false)
    }

    fn import_url(&self, _url: &str, _settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        Err("Use 'Import brand', 'Download all', or cache import buttons to start a worker".into())
    }

    fn try_respawn(&self, name: &str, args: &str, ctx: &PluginCtx) -> bool {
        let v: serde_json::Value = serde_json::from_str(args).unwrap_or_default();
        match v["kind"].as_str() {
            Some("brand_import") => {
                let query = v["query"].as_str().unwrap_or("").to_string();
                if query.is_empty() { return false; }
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_brand_import(query, path, queue, h);
                })
            }
            Some("import_cache") => {
                let brand_id = v["brand_id"].as_str().unwrap_or("").to_string();
                let brand_name = v["brand_name"].as_str().unwrap_or("").to_string();
                if brand_id.is_empty() { return false; }
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_import_from_cache(brand_id, brand_name, path, queue, h);
                })
            }
            Some("download_brand") => {
                let brand_id = v["brand_id"].as_str().unwrap_or("").to_string();
                let brand_name = v["brand_name"].as_str().unwrap_or("").to_string();
                if brand_id.is_empty() { return false; }
                let path = ctx.project_path.to_path_buf();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_download_brand(brand_id, brand_name, path, h);
                })
            }
            Some("download_all") => {
                let path = ctx.project_path.to_path_buf();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_download_all(path, h);
                })
            }
            _ => false,
        }
    }
}

impl GsmarenaPlugin {
    fn render_import_tab(&self, ui: &mut egui::Ui, state: &mut HashMap<String, String>, ctx: &PluginCtx) {
        let brand_input = state.entry("gsmarena_api::_brand".into()).or_default();
        ui.label("Brand name (e.g. Samsung, Apple):");
        let resp = ui.text_edit_singleline(brand_input);
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let brand_val = brand_input.clone();

        ui.horizontal(|ui| {
            if (ui.button("Import brand").clicked() || enter) && !brand_val.is_empty() {
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                let query = brand_val.clone();
                ctx.workers.spawn(
                    format!("gsmarena::import::{}", query.to_lowercase()), "gsmarena_api",
                    serde_json::json!({ "kind": "brand_import", "query": query }).to_string(),
                    move |h| worker::run_brand_import(query, path, queue, h),
                );
            }
            if ui.button("Download all").clicked() {
                let path = ctx.project_path.to_path_buf();
                ctx.workers.spawn(
                    "gsmarena::download_all", "gsmarena_api",
                    serde_json::json!({ "kind": "download_all" }).to_string(),
                    move |h| worker::run_download_all(path, h),
                );
            }
        });

        let refresh = ui.small_button("⟳").on_hover_text("Refresh brand list").clicked();
        if refresh || !state.contains_key("gsmarena_api::_brands_json") {
            if let Ok(pdb) = db::PluginDb::open_ro(ctx.project_path) {
                #[derive(serde::Serialize, serde::Deserialize)]
                struct BC { name: String, id: String, phones: usize, details: usize }
                let list: Vec<BC> = pdb.get_brands().unwrap_or_default().into_iter().map(|b| BC {
                    phones: pdb.phone_count_for_brand(&b.id) as usize,
                    details: pdb.detail_count_for_brand(&b.id) as usize,
                    name: b.name, id: b.id,
                }).collect();
                state.insert("gsmarena_api::_brands_json".into(), serde_json::to_string(&list).unwrap_or_default());
            }
        }
        #[derive(serde::Serialize, serde::Deserialize, Clone)]
        struct BrandCache { name: String, id: String, phones: usize, details: usize }
        let brands: Vec<BrandCache> = state.get("gsmarena_api::_brands_json")
            .and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        if !brands.is_empty() {
            ui.add_space(8.0);
            ui.collapsing(format!("Cached brands ({})", brands.len()), |ui| {
                egui::ScrollArea::vertical().max_height(200.0).id_salt("gsmarena_brands").show(ui, |ui| {
                    egui::Grid::new("brands_grid").num_columns(4).spacing([8.0, 2.0]).show(ui, |ui| {
                        for brand in &brands {
                            ui.label(&brand.name);
                            ui.label(egui::RichText::new(
                                if brand.details > 0 { format!("{} phones, {} with details", brand.phones, brand.details) }
                                else { format!("{} phones", brand.phones) }
                            ).small().weak());
                            let bid = brand.id.clone();
                            let bname = brand.name.clone();
                            if ui.small_button("⬇ Download").clicked() {
                                let path = ctx.project_path.to_path_buf();
                                ctx.workers.spawn(
                                    format!("gsmarena::download::{}", bid.to_lowercase()), "gsmarena_api",
                                    serde_json::json!({ "kind": "download_brand", "brand_id": bid, "brand_name": bname }).to_string(),
                                    move |h| worker::run_download_brand(bid, bname, path, h),
                                );
                            }
                            let bid = brand.id.clone();
                            let bname = brand.name.clone();
                            if ui.small_button("Import →").clicked() {
                                let path = ctx.project_path.to_path_buf();
                                let queue = ctx.import_queue.clone();
                                ctx.workers.spawn(
                                    format!("gsmarena::cache::{}", bid.to_lowercase()), "gsmarena_api",
                                    serde_json::json!({ "kind": "import_cache", "brand_id": bid, "brand_name": bname }).to_string(),
                                    move |h| worker::run_import_from_cache(bid, bname, path, queue, h),
                                );
                            }
                            ui.end_row();
                        }
                    });
                });
            });
        }
    }

    fn render_settings_tab(&self, ui: &mut egui::Ui, state: &mut HashMap<String, String>, ctx: &PluginCtx) {
        let mut save_to_db = false;
        egui::Grid::new("gsmarena_cfg").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label("Brand list TTL (days, 0=never, -1=always refresh):");
            let v = state.entry("gsmarena_api::brands_ttl".into()).or_insert_with(|| {
                db::PluginDb::open_ro(ctx.project_path).ok().and_then(|d| d.get_setting("brands_ttl_days")).unwrap_or_else(|| "7".into())
            });
            if ui.text_edit_singleline(v).lost_focus() { save_to_db = true; }
            ui.end_row();

            ui.label("Phone list TTL (days, 0=never, -1=always refresh):");
            let v = state.entry("gsmarena_api::phones_ttl".into()).or_insert_with(|| {
                db::PluginDb::open_ro(ctx.project_path).ok().and_then(|d| d.get_setting("phones_ttl_days")).unwrap_or_else(|| "0".into())
            });
            if ui.text_edit_singleline(v).lost_focus() { save_to_db = true; }
            ui.end_row();

            ui.label("Detail TTL (days, 0=never, -1=always refresh):");
            let v = state.entry("gsmarena_api::details_ttl".into()).or_insert_with(|| {
                db::PluginDb::open_ro(ctx.project_path).ok().and_then(|d| d.get_setting("details_ttl_days")).unwrap_or_else(|| "0".into())
            });
            if ui.text_edit_singleline(v).lost_focus() { save_to_db = true; }
            ui.end_row();

            ui.label("Fetch phone details (slow, ~1 req/phone):");
            let fetch_details = state.entry("gsmarena_api::fetch_details".into()).or_insert_with(|| {
                db::PluginDb::open_ro(ctx.project_path).ok().and_then(|d| d.get_setting("fetch_details")).unwrap_or_else(|| "true".into())
            });
            let mut checked = fetch_details.as_str() != "false";
            if ui.checkbox(&mut checked, "").changed() {
                *fetch_details = if checked { "true".into() } else { "false".into() };
                save_to_db = true;
            }
            ui.end_row();

            ui.label("Download delay between requests (seconds):");
            let v = state.entry("gsmarena_api::download_delay_secs".into()).or_insert_with(|| {
                db::PluginDb::open_ro(ctx.project_path).ok().and_then(|d| d.get_setting("download_delay_secs")).unwrap_or_else(|| "3".into())
            });
            if ui.text_edit_singleline(v).lost_focus() { save_to_db = true; }
            ui.end_row();

            ui.label("Pause worker on rate limit:");
            let pause_on_rl = state.entry("gsmarena_api::pause_on_ratelimit".into()).or_insert_with(|| {
                db::PluginDb::open_ro(ctx.project_path).ok().and_then(|d| d.get_setting("pause_on_ratelimit")).unwrap_or_else(|| "true".into())
            });
            let mut parl = pause_on_rl.as_str() != "false";
            if ui.checkbox(&mut parl, "").changed() {
                *pause_on_rl = if parl { "true".into() } else { "false".into() };
                save_to_db = true;
            }
            ui.end_row();
        });

        if save_to_db {
            if let Ok(pdb) = db::PluginDb::open(ctx.project_path) {
                for (key, setting_key) in [
                    ("gsmarena_api::brands_ttl", "brands_ttl_days"),
                    ("gsmarena_api::phones_ttl", "phones_ttl_days"),
                    ("gsmarena_api::details_ttl", "details_ttl_days"),
                    ("gsmarena_api::fetch_details", "fetch_details"),
                    ("gsmarena_api::download_delay_secs", "download_delay_secs"),
                    ("gsmarena_api::pause_on_ratelimit", "pause_on_ratelimit"),
                ] {
                    if let Some(v) = state.get(key) {
                        pdb.set_setting(setting_key, v).ok();
                    }
                }
            }
        }
    }
}
