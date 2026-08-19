use super::*;
use crate::plugins;

impl App {
    pub(super) fn sources_panel(&mut self, ctx: &egui::Context) {
        let sources = self.sources.clone();

        let mut do_create_source = false;
        let mut do_save_source: Option<Uuid> = None;
        let mut do_delete_source: Option<Uuid> = None;
        // (plugin_name, path) — resolved after panel
        let mut do_import: Option<(String, std::path::PathBuf)> = None;

        SidePanel::left("sources_list_panel").default_width(200.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Sources");
                if ui.small_button("+").clicked() {
                    self.add_source = Some(AddSource::default());
                    self.selected_source = None;
                    self.request_name_focus = true;
                }
            });
            ui.separator();
            for s in &sources {
                let sel = self.selected_source == Some(s.id);
                if ui.selectable_label(sel, &s.name).clicked() {
                    self.selected_source = Some(s.id);
                    self.last_selected_source = None;
                    self.add_source = None;
                }
            }
        });

        // Sync editor fields when selection changes
        if self.selected_source != self.last_selected_source {
            self.last_selected_source = self.selected_source;
            if let Some(sid) = self.selected_source {
                if let Some(s) = self.sources.iter().find(|s| s.id == sid) {
                    self.edit_name = s.name.clone();
                    self.edit_source_id = s.source_id.clone().unwrap_or_default();
                }
            }
        }

        CentralPanel::default().show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                if let Some(state) = self.add_source.as_mut() {
                    ui.heading("Add Source");
                    ui.separator();
                    ui.label("Name:");
                    let name_r = ui.text_edit_singleline(&mut state.name);
                    if self.request_name_focus { name_r.request_focus(); self.request_name_focus = false; }
                    ui.label("Source ID (external identifier):");
                    ui.text_edit_singleline(&mut state.source_id);
                    ui.separator();
                    let save_kb = self.keybinds.save.clone();
                    let mut do_cancel_add = false;
                    ui.horizontal(|ui| {
                        let create = ui.button("Create").clicked()
                            || (ui.input(|i| save_kb.matches(i)) && !state.name.is_empty());
                        if create && !state.name.is_empty() { do_create_source = true; }
                        if ui.button("Cancel").clicked() { do_cancel_add = true; }
                    });
                    if do_cancel_add { self.add_source = None; }
                } else if let Some(sid) = self.selected_source {
                    if let Some(s) = sources.iter().find(|s| s.id == sid) {
                        ui.heading(format!("Source: {}", s.name));
                        ui.separator();
                        ui.label("Name:");
                        ui.text_edit_singleline(&mut self.edit_name);
                        ui.label("Source ID:");
                        ui.text_edit_singleline(&mut self.edit_source_id);
                        if let Some(t) = s.last_synced {
                            ui.label(format!("Last synced: {}", fmt_time(&t)));
                        }
                        if ctx.input(|i| self.keybinds.save.matches(i)) {
                            do_save_source = Some(sid);
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked() { do_save_source = Some(sid); }
                            if ui.button("🗑 Delete").clicked() { do_delete_source = Some(sid); }
                        });
                    }
                } else {
                    ui.weak("Select a source or use + to add.");
                }

                ui.add_space(12.0);
                ui.separator();
                ui.strong("Plugins");
                ui.add_space(4.0);

                for plugin in plugins::all() {
                    let pname = plugin.name().to_string();
                    let exts: Vec<String> = plugin.file_extensions().iter().map(|s| s.to_string()).collect();
                    let desc = plugin.description().to_string();
                    let readme = plugin.readme().to_string();

                    ui.group(|ui| {
                        // two columns: left = plugin info + import, right = README
                        ui.columns(2, |cols| {
                            let ui = &mut cols[0];
                            ui.strong(&pname);
                            if !desc.is_empty() { ui.weak(&desc); }
                            ui.label(egui::RichText::new(
                                format!("Extensions: {}", exts.join(", "))
                            ).small().weak());
                            ui.add_space(4.0);
                            if ui.button("Import…").clicked() {
                                let mut d = rfd::FileDialog::new();
                                for ext in &exts { d = d.add_filter(ext, &[ext.as_str()]); }
                                if let Some(path) = d.pick_file() {
                                    do_import = Some((pname.clone(), path));
                                }
                            }

                            if !readme.is_empty() {
                                let ui = &mut cols[1];
                                ScrollArea::vertical()
                                    .max_height(300.0)
                                    .id_salt(format!("readme_{pname}"))
                                    .show(ui, |ui| {
                                        egui_commonmark::CommonMarkViewer::new()
                                            .show(ui, &mut self.md_cache, &readme);
                                    });
                            }
                        });
                    });
                    ui.add_space(4.0);
                }

                if !self.import_msg.is_empty() {
                    ui.label(egui::RichText::new(&self.import_msg).weak());
                }
            });
        });

        // ── Deferred actions ──────────────────────────────────────────────────
        if do_create_source {
            let state = self.add_source.take().unwrap();
            let s = SourceDoc {
                id: Uuid::new_v4(),
                name: state.name,
                source_id: if state.source_id.is_empty() { None } else { Some(state.source_id) },
                last_synced: None,
                default_folder: None,
            };
            let new_id = s.id;
            s.push_into(&self.db).ok();
            self.reload();
            self.selected_source = Some(new_id);
            self.last_selected_source = None;
        }
        if let Some(id) = do_save_source {
            let name = self.edit_name.clone();
            let sid = self.edit_source_id.clone();
            let docs = SourceDoc::all(&self.db).query().unwrap_or_default();
            for mut doc in docs {
                if doc.contents.id == id {
                    doc.contents.name = name;
                    doc.contents.source_id = if sid.is_empty() { None } else { Some(sid) };
                    doc.update(&self.db).ok();
                    break;
                }
            }
            self.reload();
        }
        if let Some(id) = do_delete_source {
            let docs = SourceDoc::all(&self.db).query().unwrap_or_default();
            for doc in docs {
                if doc.contents.id == id { doc.delete(&self.db).ok(); break; }
            }
            self.selected_source = None;
            self.reload();
        }
        if let Some((pname, path)) = do_import {
            let found = plugins::all().into_iter().find(|p| p.name() == pname);
            match found {
                Some(plugin) => match plugin.import(&path) {
                    Ok(data) => {
                        let (ev, co) = self.import_from_plugin(data);
                        self.import_msg = format!("Imported: {ev} events, {co} connections");
                    }
                    Err(e) => self.import_msg = format!("Import error: {e}"),
                },
                None => self.import_msg = format!("Plugin '{pname}' not found"),
            }
        }
    }
}
