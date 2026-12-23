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
        let mut do_merge_proxy = false;
        let mut do_toggle_enabled: Option<bool> = None;
        let mut do_set_min_rest: Option<u64> = None;
        let mut do_save_list_sources = false;
        let mut do_fetch_list_source: Option<usize> = None;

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

            if cur_panel == "proxy" { ScrollArea::vertical().id_salt("proxy_tab_scroll").show(ui, |ui| {
                // Only re-snapshot when pool changes (wake_count acts as version).
                // Lock is now near-instant on idle frames — no contention with worker threads.
                {
                    let arc = crate::proxy::pool();
                    let p = arc.lock().unwrap();
                    if p.wake_count != self.proxy_cache_version {
                        self.proxy_cache_version = p.wake_count;
                        self.proxy_cache_enabled = p.enabled;
                        self.proxy_cache_entries = std::sync::Arc::new(p.entries.iter()
                            .map(|e| (e.url.clone(), e.in_use, e.last_used, e.score, e.broken, e.connected))
                            .collect());
                        self.proxy_cache_stats = p.source_stats.clone();
                    }
                }
                // Clone from cache (no lock, no contention) — borrow checker needs owned values
                // alongside self.plugin_settings mutations below.
                let enabled = self.proxy_cache_enabled;
                let entries = std::sync::Arc::clone(&self.proxy_cache_entries); // O(1) — just refcount
                let source_stats = self.proxy_cache_stats.clone();

                // Init text area from current proxy list once
                if !self.plugin_settings.contains_key("_proxy::text") {
                    let text = entries.iter().map(|(u, _, _, _, _, _)| u.as_str()).collect::<Vec<_>>().join("\n");
                    self.plugin_settings.insert("_proxy::text".into(), text);
                }
                // Init min rest hours from pool once
                if !self.plugin_settings.contains_key("_proxy::min_rest_h") {
                    self.plugin_settings.insert("_proxy::min_rest_h".into(),
                        crate::proxy::get_min_rest_hours().to_string());
                }

                // Enable toggle
                let mut en = enabled;
                if ui.checkbox(&mut en, "Enable proxy rotation").changed() {
                    do_toggle_enabled = Some(en);
                }

                // Min rest time
                ui.horizontal(|ui| {
                    ui.label("Min rest between uses (hours):");
                    let h_str = self.plugin_settings.entry("_proxy::min_rest_h".into()).or_insert_with(|| "24".into());
                    let r = ui.add(egui::TextEdit::singleline(h_str).desired_width(50.0));
                    if r.lost_focus() {
                        if let Ok(h) = h_str.trim().parse::<u64>() {
                            do_set_min_rest = Some(h);
                        }
                    }
                });

                ui.add_space(4.0);

                // Status table
                if !entries.is_empty() {
                    let row_h = ui.text_style_height(&egui::TextStyle::Body)
                        + ui.spacing().item_spacing.y;
                    ScrollArea::vertical()
                        .max_height(160.0)
                        .id_salt("proxy_status_scroll")
                        .show_rows(ui, row_h, entries.len(), |ui, range| {
                            for idx in range {
                                let (url, in_use, last_used, score, broken, connected) = &entries[idx];
                                ui.horizontal(|ui| {
                                    ui.monospace(url);
                                    if *broken {
                                        ui.label(egui::RichText::new("broken").color(Color32::RED));
                                    } else if *in_use {
                                        ui.label(egui::RichText::new("in use").color(Color32::YELLOW));
                                    } else if *connected {
                                        ui.label(egui::RichText::new("ok").color(Color32::GREEN));
                                    } else if *score < 0 {
                                        ui.label(egui::RichText::new("failed").color(Color32::RED));
                                    } else {
                                        ui.label(egui::RichText::new("untested").weak());
                                    }
                                    let score_color = if *score < -5 { Color32::RED }
                                        else if *score < 0 { Color32::YELLOW }
                                        else { Color32::GRAY };
                                    ui.label(egui::RichText::new(format!("{score:+}")).color(score_color).small());
                                    let age = match last_used {
                                        None => "never".to_string(),
                                        Some(t) => t.format("%H:%M:%S").to_string(),
                                    };
                                    ui.label(egui::RichText::new(age).weak());
                                });
                            }
                        });
                    ui.separator();
                }

                // Proxy list editor (scoped borrow of plugin_settings)
                ui.label("Proxy list (one per line):");
                ui.weak(concat!(
                    "ip:port  socks5://ip:port  socks4://ip:port  http",
                    "://ip:port"
                ));
                {
                    let proxy_text = self.plugin_settings.entry("_proxy::text".into()).or_default();
                    // ponytail: TextEdit lays out all lines every frame — unusable above ~1000
                    // Short-circuit: if string is large we know it's >500 lines without counting.
                    let is_large = proxy_text.len() > 8_192
                        || proxy_text.bytes().filter(|&b| b == b'\n').take(501).count() > 500;
                    if is_large {
                        let line_count = proxy_text.bytes().filter(|&b| b == b'\n').count() + 1;
                        ui.label(format!("{line_count} proxies loaded"));
                        ui.horizontal(|ui| {
                            if ui.button("Save & apply").clicked() { do_save_proxy = true; }
                            if ui.button("Clear").clicked() { proxy_text.clear(); do_save_proxy = true; }
                            if ui.button("📂 Load (replace)").clicked() {
                                if let Some(path) = rfd::FileDialog::new().add_filter("txt", &["txt"]).pick_file() {
                                    if let Ok(text) = std::fs::read_to_string(&path) {
                                        *proxy_text = text;
                                        do_save_proxy = true;
                                    }
                                }
                            }
                            if ui.button("📂 Load (merge)").clicked() {
                                if let Some(path) = rfd::FileDialog::new().add_filter("txt", &["txt"]).pick_file() {
                                    if let Ok(text) = std::fs::read_to_string(&path) {
                                        proxy_text.push('\n');
                                        proxy_text.push_str(&text);
                                        do_merge_proxy = true;
                                    }
                                }
                            }
                        });
                    } else {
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
                        ui.horizontal(|ui| {
                            if ui.button("Save & apply").clicked() { do_save_proxy = true; }
                            if ui.button("Merge & apply").on_hover_text("Add new proxies without resetting existing ones").clicked() {
                                do_merge_proxy = true;
                            }
                        });
                    }
                } // proxy_text borrow released

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label("Proxy Lists");
                ui.weak("URLs pointing to a text file with one proxy per line — downloaded periodically and merged into the pool. Success rate = working / imported.");

                // Render list sources from draft (take to get &mut without borrow conflict)
                let mut draft = std::mem::take(&mut self.proxy_list_draft);
                let mut remove_idx: Option<usize> = None;
                for (i, src) in draft.iter_mut().enumerate() {
                    ui.add_space(4.0);
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut src.enabled, "").changed() { do_save_list_sources = true; }
                            ui.label("URL:");
                            if ui.add(egui::TextEdit::singleline(&mut src.url).desired_width(280.0)).lost_focus() {
                                do_save_list_sources = true;
                            }
                            ui.label("Prefix:");
                            if ui.add(egui::TextEdit::singleline(&mut src.prefix)
                                .hint_text("socks5://")
                                .desired_width(100.0))
                                .lost_focus()
                            { do_save_list_sources = true; }
                            ui.label("Every");
                            if ui.add(egui::DragValue::new(&mut src.interval_mins).range(1..=u64::MAX)).changed() {
                                do_save_list_sources = true;
                            }
                            ui.label("min");
                            let dl_btn = ui.add_enabled(src.enabled, egui::Button::new("Download"));
                            if dl_btn.on_hover_text("Download now (only when enabled)").clicked() {
                                do_fetch_list_source = Some(i);
                            }
                            if ui.button("✕").clicked() { remove_idx = Some(i); }
                        });
                        ui.horizontal(|ui| {
                            if let Some(t) = src.last_fetched {
                                ui.weak(format!("Last fetched: {}", t.format("%Y-%m-%d %H:%M:%S UTC")));
                            }
                            let sid = crate::proxy::source_id_for_url(&src.url);
                            if let Some(st) = source_stats.get(&sid) {
                                let total = st.success + st.errors;
                                if total > 0 {
                                    let rate = st.rate() * 100.0;
                                    let color = if rate >= 80.0 { Color32::GREEN }
                                        else if rate >= 50.0 { Color32::YELLOW }
                                        else { Color32::RED };
                                    ui.label(egui::RichText::new(
                                        format!("  {} ok / {} err ({:.0}%)", st.success, st.errors, rate)
                                    ).color(color).small());
                                } else if st.imported > 0 {
                                    ui.label(egui::RichText::new(
                                        format!("  {} imported, no attempts yet", st.imported)
                                    ).weak().small());
                                }
                            }
                        });
                    });
                }
                if let Some(i) = remove_idx { draft.remove(i); do_save_list_sources = true; }
                if ui.button("+ Add proxy list URL").clicked() {
                    draft.push(crate::proxy::ProxyListSource {
                        url: String::new(),
                        prefix: String::new(),
                        enabled: true,
                        interval_mins: 24 * 60,
                        last_fetched: None,
                    });
                    do_save_list_sources = true;
                }
                self.proxy_list_draft = draft;
            }); } else {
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
                                                CommonMarkViewer::new()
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

        if let Some(h) = do_set_min_rest {
            crate::proxy::set_min_rest_hours(h);
        }
        if let Some(en) = do_toggle_enabled {
            let urls: Vec<_> = {
                let arc = crate::proxy::pool();
                let p = arc.lock().unwrap();
                p.entries.iter().map(|e| e.url.clone()).collect()
            };
            crate::proxy::save(&self.project_path, en, urls);
        }
        if do_merge_proxy {
            let text = self.plugin_settings.get("_proxy::text").cloned().unwrap_or_default();
            let proxies = crate::proxy::parse_proxy_list(&text);
            crate::proxy::merge(&self.project_path, proxies);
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

        if do_save_list_sources {
            crate::proxy::set_list_sources(&self.project_path, self.proxy_list_draft.clone());
        }
        if let Some(i) = do_fetch_list_source {
            if let Some(src) = self.proxy_list_draft.get(i).cloned() {
                crate::proxy::fetch_list_source(src, self.project_path.clone());
            }
        }
    }
}
