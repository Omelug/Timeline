use super::*;

impl App {
    pub(super) fn tags_panel(&mut self, ctx: &egui::Context) {
        let mut do_edit: Option<Uuid> = None;
        let mut do_save: Option<Uuid> = None;
        let mut do_cancel = false;
        let mut do_move_up: Option<Uuid> = None;
        let mut do_move_down: Option<Uuid> = None;

        CentralPanel::default().show(ctx, |ui| {
            ui.heading("Tags");
            ui.label(egui::RichText::new("List is ordered lowest → highest priority. Last (bottom) tag wins.").weak().small());
            ui.add(egui::TextEdit::singleline(&mut self.tag_search)
                .hint_text("Search…").desired_width(300.0));
            ui.separator();

            let query = self.tag_search.to_lowercase();
            let mut sorted_tags = self.tags.clone();
            sorted_tags.sort_by_key(|t| t.order);

            ScrollArea::vertical().show(ui, |ui| {
                for tag in &sorted_tags {
                    let full = tag.full_name(&sorted_tags);
                    if !query.is_empty() && !full.to_lowercase().contains(&query) { continue; }

                    let event_count = self.events.iter().filter(|e| e.info.tags.contains(&tag.id)).count();
                    let conn_count = self.connections.iter().filter(|c| c.info.tags.contains(&tag.id)).count();
                    let is_editing = self.tag_edit_id == Some(tag.id);

                    ui.horizontal(|ui| {
                        let bg = tag.bg_color.map(|c| egui::Color32::from_rgb(c[0], c[1], c[2]))
                            .unwrap_or(egui::Color32::TRANSPARENT);
                        let tc = tag.text_color.map(|c| egui::Color32::from_rgb(c[0], c[1], c[2]))
                            .unwrap_or(egui::Color32::WHITE);
                        let mut rich = egui::RichText::new(&full);
                        if tag.bg_color.is_some() { rich = rich.background_color(bg); }
                        if tag.text_color.is_some() { rich = rich.color(tc); }
                        if ui.selectable_label(false, rich).clicked() {
                            self.filter.tag_query = full.clone();
                            self.active_tab = Tab::File;
                        }
                        ui.weak(format!("({event_count}E {conn_count}C)"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.selectable_label(is_editing, "Style").clicked() {
                                if is_editing { do_cancel = true; } else { do_edit = Some(tag.id); }
                            }
                            if ui.small_button("↓").clicked() { do_move_down = Some(tag.id); }
                            if ui.small_button("↑").clicked() { do_move_up = Some(tag.id); }
                        });
                    });

                    if is_editing {
                        ui.indent("tag_edit", |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.tag_edit_use_bg, "Background:");
                                if self.tag_edit_use_bg {
                                    let mut c32 = egui::Color32::from_rgb(
                                        self.tag_edit_bg[0], self.tag_edit_bg[1], self.tag_edit_bg[2]);
                                    ui.color_edit_button_srgba(&mut c32);
                                    self.tag_edit_bg = [c32.r(), c32.g(), c32.b()];
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.tag_edit_use_text, "Text:");
                                if self.tag_edit_use_text {
                                    let mut c32 = egui::Color32::from_rgb(
                                        self.tag_edit_text[0], self.tag_edit_text[1], self.tag_edit_text[2]);
                                    ui.color_edit_button_srgba(&mut c32);
                                    self.tag_edit_text = [c32.r(), c32.g(), c32.b()];
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.button("Save").clicked() { do_save = Some(tag.id); }
                                if ui.button("Cancel").clicked() { do_cancel = true; }
                                if ui.button("Clear").clicked() {
                                    self.tag_edit_use_bg = false;
                                    self.tag_edit_use_text = false;
                                    do_save = Some(tag.id);
                                }
                            });
                        });
                    }
                }
            });
        });

        if let Some(id) = do_edit {
            if let Some(t) = self.tags.iter().find(|t| t.id == id) {
                self.tag_edit_id = Some(id);
                self.tag_edit_use_bg = t.bg_color.is_some();
                self.tag_edit_bg = t.bg_color.unwrap_or([80, 80, 80]);
                self.tag_edit_use_text = t.text_color.is_some();
                self.tag_edit_text = t.text_color.unwrap_or([220, 220, 220]);
            }
        }
        if do_cancel { self.tag_edit_id = None; }
        if let Some(id) = do_save {
            let bg = self.tag_edit_use_bg.then_some(self.tag_edit_bg);
            let tc = self.tag_edit_use_text.then_some(self.tag_edit_text);
            let docs = TagDoc::all(&self.db).query().unwrap_or_default();
            for mut doc in docs {
                if doc.contents.id == id {
                    doc.contents.bg_color = bg;
                    doc.contents.text_color = tc;
                    doc.update(&self.db).ok();
                    break;
                }
            }
            self.tag_edit_id = None;
            self.reload();
        }
        if let Some(id) = do_move_up   { self.reorder_tag(id, -1); }
        if let Some(id) = do_move_down { self.reorder_tag(id,  1); }
    }
}
