use super::*;

impl App {
    pub(super) fn sources_panel(&mut self, ctx: &egui::Context) {
        let sources = self.sources.clone();

        let mut do_create_source = false;
        let mut do_save_source: Option<Uuid> = None;
        let mut do_delete_source: Option<Uuid> = None;
        let mut do_add_source_tag: Option<(Uuid, String)> = None;
        let mut do_remove_source_tag: Option<(Uuid, Uuid)> = None;
        let mut toggle_source: Option<Uuid> = None;

        // Sync editor fields when selection changes
        if self.selected_source != self.last_selected_source {
            self.last_selected_source = self.selected_source;
            if let Some(sid) = self.selected_source {
                if let Some(s) = self.sources.iter().find(|s| s.id == sid) {
                    self.edit_name = s.name.clone();
                    self.edit_source_id = s.source_id.clone().unwrap_or_default();
                    self.edit_tag_input.clear();
                }
            }
        }

        CentralPanel::default().show(ctx, |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Sources");
                    if ui.small_button("+").clicked() {
                        self.add_source = Some(AddSource::default());
                        self.selected_source = None;
                        self.request_name_focus = true;
                    }
                });

                if let Some(state) = self.add_source.as_mut() {
                    ui.label("Name:");
                    let name_r = ui.text_edit_singleline(&mut state.name);
                    if self.request_name_focus { name_r.request_focus(); self.request_name_focus = false; }
                    ui.label("Source ID (external identifier):");
                    ui.text_edit_singleline(&mut state.source_id);
                    let save_kb = self.keybinds.save.clone();
                    let mut do_cancel_add = false;
                    ui.horizontal(|ui| {
                        let create = ui.button("Create").clicked()
                            || (ui.input(|i| save_kb.matches(i)) && !state.name.is_empty());
                        if create && !state.name.is_empty() { do_create_source = true; }
                        if ui.button("Cancel").clicked() { do_cancel_add = true; }
                    });
                    if do_cancel_add { self.add_source = None; }
                    ui.separator();
                }

                for s in &sources {
                    let is_open = self.selected_source == Some(s.id);
                    let resp = egui::CollapsingHeader::new(&s.name)
                        .id_salt(s.id)
                        .default_open(false)
                        .open(Some(is_open))
                        .show(ui, |ui| {
                            ui.label("Name:");
                            ui.text_edit_singleline(&mut self.edit_name);
                            ui.label("Source ID:");
                            ui.text_edit_singleline(&mut self.edit_source_id);
                            if let Some(t) = s.last_synced {
                                ui.label(format!("Last synced: {}", fmt_time(&t)));
                            }
                            if ctx.input(|i| self.keybinds.save.matches(i)) {
                                do_save_source = Some(s.id);
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Save").clicked() { do_save_source = Some(s.id); }
                                if ui.button("🗑 Delete").clicked() { do_delete_source = Some(s.id); }
                            });

                            ui.add_space(8.0);
                            ui.collapsing("🏷 Tags", |ui| {
                                let all_tags = self.tags.clone();
                                for tid in s.tags.iter().copied() {
                                    ui.horizontal(|ui| {
                                        let tname = all_tags.iter().find(|t| t.id == tid)
                                            .map(|t| t.full_name(&all_tags)).unwrap_or_else(|| "?".into());
                                        ui.label(&tname);
                                        if ui.small_button("-").clicked() {
                                            do_remove_source_tag = Some((s.id, tid));
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    let te = ui.add(egui::TextEdit::singleline(&mut self.edit_tag_input)
                                        .hint_text("tag::path").desired_width(140.0));
                                    let confirm = ui.small_button("+").clicked()
                                        || (te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                                    if confirm && !self.edit_tag_input.is_empty() {
                                        do_add_source_tag = Some((s.id, std::mem::take(&mut self.edit_tag_input)));
                                    }
                                });
                                if !self.edit_tag_input.is_empty() {
                                    let q = self.edit_tag_input.to_lowercase();
                                    let suggestions: Vec<_> = all_tags.iter()
                                        .filter(|t| !s.tags.contains(&t.id) && t.full_name(&all_tags).to_lowercase().contains(&q))
                                        .map(|t| t.full_name(&all_tags)).collect();
                                    if !suggestions.is_empty() {
                                        ui.horizontal_wrapped(|ui| {
                                            for fname in suggestions {
                                                if ui.small_button(&fname).clicked() {
                                                    do_add_source_tag = Some((s.id, fname));
                                                    self.edit_tag_input.clear();
                                                }
                                            }
                                        });
                                    }
                                }
                            });
                        });
                    if resp.header_response.clicked() {
                        toggle_source = Some(s.id);
                    }
                }

            });
        });

        // ── Deferred actions ──────────────────────────────────────────────────
        if let Some(id) = toggle_source {
            if self.selected_source == Some(id) {
                self.selected_source = None;
            } else {
                self.selected_source = Some(id);
                self.last_selected_source = None;
            }
        }
        if do_create_source {
            let state = self.add_source.take().unwrap();
            let s = SourceDoc {
                id: Uuid::new_v4(),
                name: state.name,
                source_id: if state.source_id.is_empty() { None } else { Some(state.source_id) },
                last_synced: None,
                default_folder: None,
                tags: HashSet::new(),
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
        if let Some((sid, tag_path)) = do_add_source_tag {
            let tid = self.find_or_create_tag(&tag_path);
            if tid != Uuid::nil() {
                let docs = SourceDoc::all(&self.db).query().unwrap_or_default();
                for mut doc in docs {
                    if doc.contents.id == sid {
                        doc.contents.tags.insert(tid);
                        doc.update(&self.db).ok();
                        break;
                    }
                }
                self.reload();
            }
        }
        if let Some((sid, tid)) = do_remove_source_tag {
            let docs = SourceDoc::all(&self.db).query().unwrap_or_default();
            for mut doc in docs {
                if doc.contents.id == sid {
                    doc.contents.tags.remove(&tid);
                    doc.update(&self.db).ok();
                    break;
                }
            }
            self.reload();
        }
    }
}
