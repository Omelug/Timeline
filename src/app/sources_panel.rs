use super::picker::{FormAction, create_cancel_buttons};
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
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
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
                        if self.request_name_focus {
                            name_r.request_focus();
                            self.request_name_focus = false;
                        }
                        ui.label("Source ID (external identifier):");
                        ui.text_edit_singleline(&mut state.source_id);
                        let save_kb = self.keybinds.save.clone();
                        match create_cancel_buttons(ui, &save_kb, !state.name.is_empty()) {
                            Some(FormAction::Create) => do_create_source = true,
                            Some(FormAction::Cancel) => self.add_source = None,
                            None => {}
                        }
                        ui.separator();
                    }

                    for s in &sources {
                        let is_open = self.selected_source == Some(s.id);
                        let icon = source_icon(s.source_id.as_deref());
                        let label = format!("{icon}{}", s.name);
                        let resp = egui::CollapsingHeader::new(&label)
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
                                    if ui.button("Save").clicked() {
                                        do_save_source = Some(s.id);
                                    }
                                    if ui.button("🗑 Delete").clicked() {
                                        do_delete_source = Some(s.id);
                                    }
                                });

                                ui.add_space(8.0);
                                ui.collapsing("🏷 Tags", |ui| {
                                    let all_tags = self.tags.clone();
                                    let tag_by_id: HashMap<Uuid, &TagDoc> =
                                        all_tags.iter().map(|t| (t.id, t)).collect();
                                    let full_names: HashMap<Uuid, String> = all_tags
                                        .iter()
                                        .map(|t| (t.id, t.full_name_with(&tag_by_id)))
                                        .collect();
                                    for tid in s.tags.iter().copied() {
                                        ui.horizontal(|ui| {
                                            let tname = full_names
                                                .get(&tid)
                                                .cloned()
                                                .unwrap_or_else(|| "?".into());
                                            ui.label(&tname);
                                            if ui.small_button("-").clicked() {
                                                do_remove_source_tag = Some((s.id, tid));
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        let te = ui.add(
                                            egui::TextEdit::singleline(&mut self.edit_tag_input)
                                                .hint_text("tag::path")
                                                .desired_width(140.0),
                                        );
                                        let confirm = ui.small_button("+").clicked()
                                            || (te.has_focus()
                                                && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                                        if confirm && !self.edit_tag_input.is_empty() {
                                            do_add_source_tag = Some((
                                                s.id,
                                                std::mem::take(&mut self.edit_tag_input),
                                            ));
                                        }
                                    });
                                    if !self.edit_tag_input.is_empty() {
                                        let q = self.edit_tag_input.to_lowercase();
                                        let suggestions: Vec<_> = all_tags
                                            .iter()
                                            .filter(|t| {
                                                !s.tags.contains(&t.id)
                                                    && full_names.get(&t.id).is_some_and(|n| {
                                                        n.to_lowercase().contains(&q)
                                                    })
                                            })
                                            .filter_map(|t| full_names.get(&t.id).cloned())
                                            .collect();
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
                source_id: if state.source_id.is_empty() {
                    None
                } else {
                    Some(state.source_id)
                },
                last_synced: None,
                default_folder: None,
                tags: HashSet::new(),
            };
            let new_id = s.id;
            self.store.save_source(&s);
            self.reload();
            self.selected_source = Some(new_id);
            self.last_selected_source = None;
        }
        if let Some(id) = do_save_source {
            let name = self.edit_name.clone();
            let sid = self.edit_source_id.clone();
            if let Some(mut doc) = self.store.load_sources().into_iter().find(|s| s.id == id) {
                doc.name = name;
                doc.source_id = if sid.is_empty() { None } else { Some(sid) };
                self.store.save_source(&doc);
            }
            self.reload();
        }
        if let Some(id) = do_delete_source {
            self.store.delete_source(id);
            self.selected_source = None;
            self.reload();
        }
        if let Some((sid, tag_path)) = do_add_source_tag {
            let tid = self.find_or_create_tag(&tag_path);
            if tid != Uuid::nil() {
                if let Some(mut doc) = self.store.load_sources().into_iter().find(|s| s.id == sid) {
                    doc.tags.insert(tid);
                    self.store.save_source(&doc);
                }
                self.reload();
            }
        }
        if let Some((sid, tid)) = do_remove_source_tag {
            if let Some(mut doc) = self.store.load_sources().into_iter().find(|s| s.id == sid) {
                doc.tags.remove(&tid);
                self.store.save_source(&doc);
            }
            self.reload();
        }
    }
}
