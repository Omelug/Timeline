use super::*;

impl App {
    pub(super) fn connections_panel(&mut self, ctx: &egui::Context) {
        let mut do_edit: Option<Uuid> = None;
        let mut do_save: Option<Uuid> = None;
        let mut do_delete: Vec<Uuid> = Vec::new();
        let mut do_add = false;

        let ctrl = ctx.input(|i| i.modifiers.ctrl);
        let shift = ctx.input(|i| i.modifiers.shift);

        CentralPanel::default().show(ctx, |ui| {
            ui.heading("Connection Types");

            // ── Add form (before the list) ────────────────────────────────────
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.add_conn_type_name)
                        .hint_text("New type name…")
                        .desired_width(160.0),
                );
                let mut add_c = Color32::from_rgb(
                    self.add_conn_type_color[0],
                    self.add_conn_type_color[1],
                    self.add_conn_type_color[2],
                );
                ui.color_edit_button_srgba(&mut add_c);
                self.add_conn_type_color = [add_c.r(), add_c.g(), add_c.b()];
                if ui.button("+ Add").clicked() && !self.add_conn_type_name.is_empty() {
                    do_add = true;
                }
            });

            let sel_count = self.conn_type_panel_sel.count();
            if sel_count > 1 {
                ui.horizontal(|ui| {
                    ui.label(format!("{sel_count} selected"));
                    if ui.small_button("🗑 Delete all").clicked() {
                        do_delete = self.conn_type_panel_sel.all_selected().collect();
                    }
                    if ui.small_button("Clear").clicked() {
                        self.conn_type_panel_sel.clear();
                    }
                });
            }

            ui.separator();

            let types = self.conn_types.clone();
            let ordered_ids: Vec<Uuid> = types.iter().map(|ct| ct.id).collect();
            for ct in &types {
                let is_editing = self.conn_type_edit_id == Some(ct.id);
                let is_sel = self.conn_type_panel_sel.is_sel(ct.id);
                ui.horizontal(|ui| {
                    let c = ct.color;
                    ui.colored_label(Color32::from_rgb(c[0], c[1], c[2]), "■");
                    if ui.selectable_label(is_sel, &ct.name).clicked() {
                        self.conn_type_panel_sel
                            .click(ct.id, ctrl, shift, &ordered_ids);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("🗑").clicked() {
                            do_delete.push(ct.id);
                        }
                        if ui.selectable_label(is_editing, "Edit").clicked() {
                            if is_editing {
                                self.conn_type_edit_id = None;
                            } else {
                                do_edit = Some(ct.id);
                            }
                        }
                    });
                });
                if is_editing {
                    ui.indent("ct_edit", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Name:");
                            ui.text_edit_singleline(&mut self.conn_type_edit_name);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Color:");
                            let mut c32 = Color32::from_rgb(
                                self.conn_type_edit_color[0],
                                self.conn_type_edit_color[1],
                                self.conn_type_edit_color[2],
                            );
                            ui.color_edit_button_srgba(&mut c32);
                            self.conn_type_edit_color = [c32.r(), c32.g(), c32.b()];
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked() {
                                do_save = Some(ct.id);
                            }
                            if ui.button("Cancel").clicked() {
                                self.conn_type_edit_id = None;
                            }
                        });
                    });
                }
            }
        });

        if let Some(id) = do_edit {
            if let Some(ct) = self.conn_types.iter().find(|c| c.id == id) {
                self.conn_type_edit_id = Some(id);
                self.conn_type_edit_name = ct.name.clone();
                self.conn_type_edit_color = ct.color;
            }
        }
        if let Some(id) = do_save {
            let name = self.conn_type_edit_name.clone();
            let color = self.conn_type_edit_color;
            if let Some(mut doc) = self
                .store
                .load_conn_types()
                .into_iter()
                .find(|c| c.id == id)
            {
                doc.name = name;
                doc.color = color;
                self.store.save_conn_type(&doc);
            }
            self.conn_type_edit_id = None;
            self.reload();
        }
        if !do_delete.is_empty() {
            let ids: HashSet<Uuid> = do_delete.into_iter().collect();
            for id in ids {
                if self.conn_type_edit_id == Some(id) {
                    self.conn_type_edit_id = None;
                }
                self.store.delete_conn_type(id);
            }
            self.conn_type_panel_sel.clear();
            self.reload();
        }
        if do_add {
            let mut ct = ConnectionTypeDoc::new(std::mem::take(&mut self.add_conn_type_name));
            ct.color = self.add_conn_type_color;
            self.store.save_conn_type(&ct);
            self.reload();
        }
    }
}
