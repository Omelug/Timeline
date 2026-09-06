use super::*;
use crate::plugin::ImportKind;
use crate::plugins;
use crate::workers::WorkerCmd;

impl App {
    pub(super) fn plugins_panel(&mut self, ctx: &egui::Context) {
        let mut do_import_file: Option<String> = None;
        let mut do_import_url: Option<(String, String)> = None;
        let mut do_save_settings = false;
        let mut do_save_proxy = false;
        let mut do_toggle_enabled: Option<bool> = None;

        CentralPanel::default().show(ctx, |ui| {
            // Top-level tab: Plugins | Proxy
            let cur_panel = self.plugin_settings
                .entry("_panel::tab".into())
                .or_insert_with(|| "plugins".into())
                .clone();
            ui.horizontal(|ui| {
                for (key, label) in [("plugins", "Plugins"), ("proxy", "Proxy")] {
                    if ui.selectable_label(cur_panel == key, label).clicked() {
                        self.plugin_settings.insert("_panel::tab".into(), key.into());
                    }
                }
            });
            ui.separator();

            if cur_panel == "proxy" {
                // Snapshot pool state (no borrow into self later)
                let (enabled, entries) = {
                    let arc = crate::proxy::pool();
                    let p = arc.lock().unwrap();
                    (p.enabled,
                     p.entries.iter()
                         .map(|e| (e.url.clone(), e.in_use, e.last_used))
                         .collect::<Vec<(String, bool, Option<chrono::DateTime<chrono::Utc>>)>>())
                };

                // Init text area from current proxy list once
                if !self.plugin_settings.contains_key("_proxy::text") {
                    let text = entries.iter().map(|(u, _, _)| u.as_str()).collect::<Vec<_>>().join("\n");
                    self.plugin_settings.insert("_proxy::text".into(), text);
                }

                // Enable toggle
                let mut en = enabled;
                if ui.checkbox(&mut en, "Enable proxy rotation").changed() {
                    do_toggle_enabled = Some(en);
                }

                ui.add_space(4.0);

                // Status table
                if !entries.is_empty() {
                    ScrollArea::vertical()
                        .max_height(160.0)
                        .id_salt("proxy_status_scroll")
                        .show(ui, |ui| {
                            egui::Grid::new("proxy_status")
                                .num_columns(3)
                                .spacing([12.0, 2.0])
                                .show(ui, |ui| {
                                    for (url, in_use, last_used) in &entries {
                                        ui.monospace(url);
                                        if *in_use {
                                            ui.label(egui::RichText::new("in use").color(egui::Color32::YELLOW));
                                        } else {
                                            ui.label(egui::RichText::new("free").weak());
                                        }
                                        let age = match last_used {
                                            None => "never used".to_string(),
                                            Some(t) => {
                                                let secs = (chrono::Utc::now() - t).num_seconds().max(0);
                                                format!("{}s ago", secs)
                                            }
                                        };
                                        ui.label(egui::RichText::new(age).weak());
                                        ui.end_row();
                                    }
                                });
                        });
                    ui.separator();
                }

                // Proxy list editor (scoped borrow of plugin_settings)
                ui.label("Proxy list (one per line):");
                ui.weak("ip:port  socks5://ip:port  socks4://ip:port  http://ip:port");
                {
                    let proxy_text = self.plugin_settings.entry("_proxy::text".into()).or_default();
                    ScrollArea::vertical()
                        .max_height(180.0)
                        .id_salt("proxy_list_scroll")
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(proxy_text)
                                    .desired_rows(8)
                                    .desired_width(f32::INFINITY)
                                    .font(egui::TextStyle::Monospace),
                            );
                        });
                    if ui.button("Save & apply").clicked() {
                        do_save_proxy = true;
                    }
                } // proxy_text borrow released
            } else {
                // ── Plugin list ──────────────────────────────────────────────
                ScrollArea::vertical().show(ui, |ui| {
                    for plugin in plugins::all() {
                        let pid = plugin.plugin_id().to_string();
                        let pname = plugin.name().to_string();
                        let desc = plugin.description().to_string();
                        let readme = plugin.readme().to_string();

                        egui::CollapsingHeader::new(&pname)
                            .id_salt(&pid)
                            .default_open(false)
                            .show(ui, |ui| {
                                if !desc.is_empty() { ui.weak(&desc); ui.add_space(4.0); }

                                match plugin.import_kind() {
                                    ImportKind::File => {
                                        let exts: Vec<String> = plugin.file_extensions().iter().map(|s| s.to_string()).collect();
                                        ui.label(egui::RichText::new(format!("Extensions: {}", exts.join(", "))).small().weak());
                                        ui.add_space(4.0);
                                        if ui.button("Import…").clicked() {
                                            do_import_file = Some(pid.clone());
                                        }
                                    }
                                    ImportKind::Url => {
                                        let pctx = crate::plugin::PluginCtx {
                                            workers: &self.workers,
                                            project_path: &self.project_path,
                                            import_queue: &self.import_queue,
                                        };
                                        let (query, save) = plugin.render_url_ui(ui, &mut self.plugin_settings, &pctx);
                                        if let Some(q) = query { do_import_url = Some((pid.clone(), q)); }
                                        if save { do_save_settings = true; }
                                    }
                                }

                                if !readme.is_empty() {
                                    ui.add_space(8.0);
                                    ui.collapsing("Readme", |ui| {
                                        ScrollArea::vertical()
                                            .max_height(300.0)
                                            .id_salt(format!("readme_{pid}"))
                                            .show(ui, |ui| {
                                                egui_commonmark::CommonMarkViewer::new()
                                                    .show(ui, &mut self.md_cache, &readme);
                                            });
                                    });
                                }
                            });
                    }

                    if !self.import_msg.is_empty() {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(&self.import_msg).weak());
                    }
                });
            }
        });

        // ── Deferred actions ─────────────────────────────────────────────────

        if let Some(en) = do_toggle_enabled {
            let urls: Vec<_> = {
                let arc = crate::proxy::pool();
                let p = arc.lock().unwrap();
                p.entries.iter().map(|e| e.url.clone()).collect()
            };
            crate::proxy::save(&self.project_path, en, urls);
        }
        if do_save_proxy {
            let text = self.plugin_settings.get("_proxy::text").cloned().unwrap_or_default();
            let enabled = crate::proxy::pool().lock().unwrap().enabled;
            let proxies = crate::proxy::parse_proxy_list(&text);
            crate::proxy::save(&self.project_path, enabled, proxies);
            // Wake workers waiting for a free proxy
            for info in self.workers.infos() {
                if let crate::workers::WorkerStatus::Paused(ref r) = info.status {
                    if r.contains("No valid proxy") {
                        self.workers.send_cmd(info.id, WorkerCmd::Resume);
                    }
                }
            }
        }
        if let Some(pid) = do_import_file {
            let found = plugins::all().into_iter().find(|p| p.plugin_id() == pid.as_str());
            if let Some(plugin) = found {
                let exts: Vec<String> = plugin.file_extensions().iter().map(|s| s.to_string()).collect();
                let mut d = rfd::FileDialog::new();
                for ext in &exts { d = d.add_filter(ext, &[ext.as_str()]); }
                if let Some(path) = d.pick_file() {
                    match plugin.import(&path) {
                        Ok(data) => {
                            let (ev, co) = self.import_from_plugin(data, Some(&pid));
                            self.import_msg = format!("Imported: {ev} events, {co} connections");
                        }
                        Err(e) => self.import_msg = format!("Import error: {e}"),
                    }
                }
            }
        }
        if let Some((pid, query)) = do_import_url {
            let found = plugins::all().into_iter().find(|p| p.plugin_id() == pid.as_str());
            if let Some(plugin) = found {
                let settings = self.plugin_settings.clone();
                // ponytail: blocks UI during fetch (~1–5s); add threading if it becomes a problem
                match plugin.import_url(&query, &settings) {
                    Ok(all_data) => {
                        let (ev, co) = self.import_from_plugin_multi(all_data, &pid);
                        self.import_msg = format!("Imported: {ev} events, {co} connections");
                    }
                    Err(e) => self.import_msg = format!("Import error: {e}"),
                }
            }
        }
        if do_save_settings { self.save_plugin_settings(); }
    }
}
