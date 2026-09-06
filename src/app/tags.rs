use super::*;
use std::collections::HashMap;

const MAX_RENDERED: usize = 300;

impl App {
    pub(super) fn tags_panel(&mut self, ctx: &egui::Context) {
        let ctrl  = ctx.input(|i| i.modifiers.ctrl);
        let shift = ctx.input(|i| i.modifiers.shift);
        let no_focus = !ctx.memory(|m| m.focused().is_some());

        let mut sorted_tags = self.tags.clone();
        sorted_tags.sort_by_key(|t| t.order);

        // O(n) id→tag map so full_name is O(depth) per tag instead of O(n×depth)
        let tag_by_id: HashMap<Uuid, &TagDoc> = sorted_tags.iter().map(|t| (t.id, t)).collect();
        let full_names: HashMap<Uuid, String> = sorted_tags.iter().map(|t| {
            let mut parts: Vec<&str> = t.prefix.iter()
                .filter_map(|pid| tag_by_id.get(pid).map(|p| p.name.as_str()))
                .collect();
            parts.push(&t.name);
            (t.id, parts.join("::"))
        }).collect();

        let query = self.tag_search.to_lowercase();
        let visible: Vec<&TagDoc> = sorted_tags.iter()
            .filter(|t| query.is_empty() || full_names[&t.id].to_lowercase().contains(&query))
            .collect();
        let total_visible = visible.len();
        let ordered_ids: Vec<Uuid> = visible.iter().map(|t| t.id).collect();

        // Precompute counts O(events + connections)
        let mut tag_event_counts: HashMap<Uuid, usize> = HashMap::new();
        let mut tag_conn_counts: HashMap<Uuid, usize> = HashMap::new();
        for e in &self.events      { for id in &e.info.tags { *tag_event_counts.entry(*id).or_default() += 1; } }
        for c in &self.connections { for id in &c.info.tags { *tag_conn_counts.entry(*id).or_default() += 1; } }

        let mut do_edit: Option<Uuid> = None;
        let mut do_save: Option<Uuid> = None;
        let mut do_cancel = false;
        let mut do_move_up: Option<Uuid> = None;
        let mut do_move_down: Option<Uuid> = None;
        let mut do_delete: Vec<Uuid> = Vec::new();

        if no_focus && ctrl && ctx.input(|i| i.key_pressed(egui::Key::A)) {
            if let Some(&first) = ordered_ids.first() {
                self.tag_panel_sel.primary = Some(first);
                self.tag_panel_sel.extra = ordered_ids[1..].iter().copied().collect();
            }
        }
        if no_focus && self.tag_panel_sel.count() > 0
            && ctx.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
        {
            do_delete = self.tag_panel_sel.all_selected().collect();
        }

        CentralPanel::default().show(ctx, |ui| {
            ui.heading("Tags");
            ui.label(egui::RichText::new("Ordered lowest → highest priority. Bottom tag wins.").weak().small());
            ui.add(egui::TextEdit::singleline(&mut self.tag_search)
                .hint_text("Search…").desired_width(300.0));

            let sel_count = self.tag_panel_sel.count();
            if sel_count > 0 {
                ui.horizontal(|ui| {
                    ui.label(format!("{sel_count} selected"));
                    if ui.small_button("🗑 Delete").clicked() {
                        do_delete = self.tag_panel_sel.all_selected().collect();
                    }
                    if ui.small_button("Clear").clicked() { self.tag_panel_sel.clear(); }
                });
            }
            ui.separator();

            let capped = &visible[..total_visible.min(MAX_RENDERED)];

            ScrollArea::vertical().show(ui, |ui| {
                for tag in capped {
                    let full = &full_names[&tag.id];
                    let event_count = *tag_event_counts.get(&tag.id).unwrap_or(&0);
                    let conn_count  = *tag_conn_counts.get(&tag.id).unwrap_or(&0);
                    let is_editing = self.tag_edit_id == Some(tag.id);
                    let is_sel = self.tag_panel_sel.is_sel(tag.id);

                    ui.horizontal(|ui| {
                        let bg = tag.bg_color.map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                            .unwrap_or(Color32::TRANSPARENT);
                        let tc = tag.text_color.map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                            .unwrap_or(Color32::WHITE);
                        let mut rich = egui::RichText::new(full.as_str());
                        if tag.bg_color.is_some() { rich = rich.background_color(bg); }
                        if tag.text_color.is_some() { rich = rich.color(tc); }
                        let resp = ui.selectable_label(is_sel, rich);
                        if resp.clicked() {
                            self.tag_panel_sel.click(tag.id, ctrl, shift, &ordered_ids);
                        }
                        if resp.double_clicked() {
                            self.filter.tag_query = full.clone();
                            self.active_tab = Tab::File;
                        }
                        ui.weak(format!("({event_count}E {conn_count}C)"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.selectable_label(is_editing, "Style").clicked() {
                                if is_editing { do_cancel = true; } else { do_edit = Some(tag.id); }
                            }
                            if ui.small_button("🗑").clicked() { do_delete.push(tag.id); }
                            if ui.small_button("▼").clicked() { do_move_down = Some(tag.id); }
                            if ui.small_button("▲").clicked() { do_move_up = Some(tag.id); }
                        });
                    });

                    if is_editing {
                        ui.indent("tag_edit", |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.tag_edit_use_bg, "Background:");
                                if self.tag_edit_use_bg {
                                    let mut c32 = Color32::from_rgb(
                                        self.tag_edit_bg[0], self.tag_edit_bg[1], self.tag_edit_bg[2]);
                                    ui.color_edit_button_srgba(&mut c32);
                                    self.tag_edit_bg = [c32.r(), c32.g(), c32.b()];
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.tag_edit_use_text, "Text:");
                                if self.tag_edit_use_text {
                                    let mut c32 = Color32::from_rgb(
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

                if total_visible > MAX_RENDERED {
                    ui.separator();
                    ui.weak(format!("Showing {MAX_RENDERED} of {total_visible} — refine search to see more"));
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
        if !do_delete.is_empty() {
            let ids: HashSet<Uuid> = do_delete.into_iter().collect();
            let docs = TagDoc::all(&self.db).query().unwrap_or_default();
            for doc in docs {
                if ids.contains(&doc.contents.id) { doc.delete(&self.db).ok(); }
            }
            self.tag_panel_sel.clear();
            self.reload();
        }
    }
}
