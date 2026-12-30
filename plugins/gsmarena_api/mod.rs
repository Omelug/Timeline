use crate::plugin::*;
use std::collections::HashMap;

pub mod db;
pub mod scraper;
pub use crate::plugins::spec_map;
pub mod codename_map;
#[cfg(test)]
mod tests;
pub mod worker;

pub struct GsmarenaPlugin;

impl SourcePlugin for GsmarenaPlugin {
    fn name(&self) -> &str {
        "GSMArena"
    }
    fn plugin_id(&self) -> &str {
        "gsmarena_api"
    }
    fn description(&self) -> &str {
        "Import phone models from GSMArena (native Rust scraper)"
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
            .entry("gsmarena_api::_tab".into())
            .or_insert_with(|| "import".into())
            .clone();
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

    fn import_url(
        &self,
        _url: &str,
        _settings: &HashMap<String, String>,
    ) -> Result<Vec<ImportData>, String> {
        Err("Use 'Import brand', 'Download all', or cache import buttons to start a worker".into())
    }

    fn try_respawn(&self, name: &str, args: &str, ctx: &PluginCtx) -> bool {
        let v: serde_json::Value = serde_json::from_str(args).unwrap_or_default();
        match v["kind"].as_str() {
            Some("brand_import") => {
                let query = v["query"].as_str().unwrap_or("").to_string();
                if query.is_empty() {
                    return false;
                }
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_brand_import(query, path, queue, h);
                })
            }
            Some("import_cache") => {
                let brand_id = v["brand_id"].as_str().unwrap_or("").to_string();
                let brand_name = v["brand_name"].as_str().unwrap_or("").to_string();
                if brand_id.is_empty() {
                    return false;
                }
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_import_from_cache(brand_id, brand_name, path, queue, h);
                })
            }
            Some("download_brand") => {
                let brand_id = v["brand_id"].as_str().unwrap_or("").to_string();
                let brand_name = v["brand_name"].as_str().unwrap_or("").to_string();
                if brand_id.is_empty() {
                    return false;
                }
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
            Some("url_import") => {
                let url = v["url"].as_str().unwrap_or("").to_string();
                if url.is_empty() {
                    return false;
                }
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_url_import(url, path, queue, h);
                })
            }
            Some("update_codenames") => {
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                ctx.workers.spawn(name, "gsmarena_api", args, move |h| {
                    worker::run_update_codenames(path, queue, h);
                })
            }
            _ => false,
        }
    }
}

impl GsmarenaPlugin {
    fn render_import_tab(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        ctx: &PluginCtx,
    ) {
        let brand_input = state.entry("gsmarena_api::_brand".into()).or_default();
        ui.label("Brand name (e.g. Samsung, Apple):");
        let resp = ui.text_edit_singleline(brand_input);
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let brand_val = brand_input.clone();

        ui.horizontal(|ui| {
            let import_btn = ui.button("Import brand")
                .on_hover_text("Fetch phone list + specs for the brand, then import all models as timeline events. Variants (Wi-Fi / LTE / etc.) become separate events.");
            if (import_btn.clicked() || enter) && !brand_val.is_empty() {
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                let query = brand_val.clone();
                ctx.workers.spawn(
                    format!("gsmarena::import::{}", query.to_lowercase()), "gsmarena_api",
                    serde_json::json!({ "kind": "brand_import", "query": query }).to_string(),
                    move |h| worker::run_brand_import(query, path, queue, h),
                );
            }
            ui.button("Download all")
                .on_hover_text("Cache phone listings for every brand (no specs/details). Use 'Import →' or 'Import brand' afterwards to bring models into the timeline.")
                .clicked().then(|| {
                    let path = ctx.project_path.to_path_buf();
                    ctx.workers.spawn(
                        "gsmarena::download_all", "gsmarena_api",
                        serde_json::json!({ "kind": "download_all" }).to_string(),
                        move |h| worker::run_download_all(path, h),
                    );
                });
        });

        ui.add_space(6.0);
        ui.label("Or import a single device by URL:");
        let url_input = state.entry("gsmarena_api::_url".into()).or_default();
        ui.text_edit_singleline(url_input)
            .on_hover_text("Paste a GSMArena device URL, e.g. https://www.gsmarena.com/samsung_galaxy_tab_a_10_1_(2016)-8090.php\nVariants shown in the page's swiper (Wi-Fi / LTE / etc.) are imported as separate events.");
        let _url_enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let url_val = url_input.clone();
        ui.button("Import from URL")
            .on_hover_text("Fetch specs for this exact device + its variants, then import them as timeline events. Only this model is imported — not the whole brand.")
            .clicked().then(|| {
                if !url_val.is_empty() {
                    let path = ctx.project_path.to_path_buf();
                    let queue = ctx.import_queue.clone();
                    ctx.workers.spawn(
                        format!("gsmarena::url_import::{}", url_val.len()), "gsmarena_api",
                        serde_json::json!({ "kind": "url_import", "url": url_val }).to_string(),
                        move |h| worker::run_url_import(url_val, path, queue, h),
                    );
                }
            });

        let refresh = ui
            .small_button("⟳")
            .on_hover_text("Refresh brand list")
            .clicked();
        if refresh || !state.contains_key("gsmarena_api::_brands_json") {
            if let Ok(pdb) = db::PluginDb::open_ro(ctx.project_path) {
                #[derive(serde::Serialize, serde::Deserialize)]
                struct BC {
                    name: String,
                    id: String,
                    phones: usize,
                    details: usize,
                }
                let counts = pdb.get_brand_counts().unwrap_or_default();
                let list: Vec<BC> = pdb
                    .get_brands()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|b| {
                        let (phones, details) = counts.get(&b.id).copied().unwrap_or_default();
                        BC {
                            name: b.name,
                            id: b.id,
                            phones,
                            details,
                        }
                    })
                    .collect();
                state.insert(
                    "gsmarena_api::_brands_json".into(),
                    serde_json::to_string(&list).unwrap_or_default(),
                );
            }
        }
        #[derive(serde::Serialize, serde::Deserialize, Clone)]
        struct BrandCache {
            name: String,
            id: String,
            phones: usize,
            details: usize,
        }
        let brands: Vec<BrandCache> = state
            .get("gsmarena_api::_brands_json")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        ui.add_space(4.0);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.small_button("Update codename list")
                .on_hover_text("Fetches the latest MobileModels-csv data and re-imports all cached brands so existing timeline events get updated codename tags.")
                .clicked()
            {
                let path = ctx.project_path.to_path_buf();
                let queue = ctx.import_queue.clone();
                ctx.workers.spawn(
                    "gsmarena::update_codenames", "gsmarena_api",
                    serde_json::json!({ "kind": "update_codenames" }).to_string(),
                    move |h| worker::run_update_codenames(path, queue, h),
                );
            }
        });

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
                            ui.small_button("⬇ Download")
                                .on_hover_text("Download phone list + specs for this brand into local cache (no import yet). Set Details TTL = -1 in Settings to force a full re-fetch including variants.")
                                .clicked().then(|| {
                                    let path = ctx.project_path.to_path_buf();
                                    ctx.workers.spawn(
                                        format!("gsmarena::download::{}", bid.to_lowercase()), "gsmarena_api",
                                        serde_json::json!({ "kind": "download_brand", "brand_id": bid, "brand_name": bname }).to_string(),
                                        move |h| worker::run_download_brand(bid, bname, path, h),
                                    );
                                });
                            let bid = brand.id.clone();
                            let bname = brand.name.clone();
                            ui.small_button("Import →")
                                .on_hover_text("Import all cached phones for this brand into the timeline. Each model (and its variants) becomes a separate event. Run ⬇ Download first to refresh specs.")
                                .clicked().then(|| {
                                    let path = ctx.project_path.to_path_buf();
                                    let queue = ctx.import_queue.clone();
                                    ctx.workers.spawn(
                                        format!("gsmarena::cache::{}", bid.to_lowercase()), "gsmarena_api",
                                        serde_json::json!({ "kind": "import_cache", "brand_id": bid, "brand_name": bname }).to_string(),
                                        move |h| worker::run_import_from_cache(bid, bname, path, queue, h),
                                    );
                                });
                            ui.end_row();
                        }
                    });
                });
            });
        }
    }

    fn render_settings_tab(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        ctx: &PluginCtx,
    ) {
        let mut save_to_db = false;
        egui::Grid::new("gsmarena_cfg")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.label("Brand list TTL (days, 0=never, -1=always refresh):");
                let v = state
                    .entry("gsmarena_api::brands_ttl".into())
                    .or_insert_with(|| {
                        db::PluginDb::open_ro(ctx.project_path)
                            .ok()
                            .and_then(|d| d.get_setting("brands_ttl_days"))
                            .unwrap_or_else(|| "7".into())
                    });
                if ui.text_edit_singleline(v).lost_focus() {
                    save_to_db = true;
                }
                ui.end_row();

                ui.label("Phone list TTL (days, 0=never, -1=always refresh):");
                let v = state
                    .entry("gsmarena_api::phones_ttl".into())
                    .or_insert_with(|| {
                        db::PluginDb::open_ro(ctx.project_path)
                            .ok()
                            .and_then(|d| d.get_setting("phones_ttl_days"))
                            .unwrap_or_else(|| "0".into())
                    });
                if ui.text_edit_singleline(v).lost_focus() {
                    save_to_db = true;
                }
                ui.end_row();

                ui.label("Detail TTL (days, 0=never, -1=always refresh):");
                let v = state
                    .entry("gsmarena_api::details_ttl".into())
                    .or_insert_with(|| {
                        db::PluginDb::open_ro(ctx.project_path)
                            .ok()
                            .and_then(|d| d.get_setting("details_ttl_days"))
                            .unwrap_or_else(|| "0".into())
                    });
                if ui.text_edit_singleline(v).lost_focus() {
                    save_to_db = true;
                }
                ui.end_row();

                ui.label("Fetch phone details (slow, ~1 req/phone):");
                let fetch_details = state
                    .entry("gsmarena_api::fetch_details".into())
                    .or_insert_with(|| {
                        db::PluginDb::open_ro(ctx.project_path)
                            .ok()
                            .and_then(|d| d.get_setting("fetch_details"))
                            .unwrap_or_else(|| "true".into())
                    });
                let mut checked = fetch_details.as_str() != "false";
                if ui.checkbox(&mut checked, "").changed() {
                    *fetch_details = if checked {
                        "true".into()
                    } else {
                        "false".into()
                    };
                    save_to_db = true;
                }
                ui.end_row();

                ui.label("Download delay between requests (seconds):");
                let v = state
                    .entry("gsmarena_api::download_delay_secs".into())
                    .or_insert_with(|| {
                        db::PluginDb::open_ro(ctx.project_path)
                            .ok()
                            .and_then(|d| d.get_setting("download_delay_secs"))
                            .unwrap_or_else(|| "3".into())
                    });
                if ui.text_edit_singleline(v).lost_focus() {
                    save_to_db = true;
                }
                ui.end_row();

                ui.label("Pause worker on rate limit:");
                let pause_on_rl = state
                    .entry("gsmarena_api::pause_on_ratelimit".into())
                    .or_insert_with(|| {
                        db::PluginDb::open_ro(ctx.project_path)
                            .ok()
                            .and_then(|d| d.get_setting("pause_on_ratelimit"))
                            .unwrap_or_else(|| "true".into())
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
