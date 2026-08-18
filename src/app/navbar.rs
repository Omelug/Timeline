use super::*;

type EvRow = (Uuid, String, bool, bool, Option<[u8; 3]>, Option<[u8; 3]>);

impl App {
    pub(super) fn navbar(&mut self, ctx: &egui::Context) {
        let mut sorted_events = self.events.clone();
        sorted_events.sort_by_key(|e| (e.time.is_none(), e.time));
        let all_events: Vec<EvRow> = sorted_events.iter()
            .map(|e| {
                let tags = &self.tags;
                let mut styled: Vec<&TagDoc> = e.info.tags.iter()
                    .filter_map(|tid| tags.iter().find(|t| t.id == *tid))
                    .filter(|t| t.bg_color.is_some() || t.text_color.is_some())
                    .collect();
                styled.sort_by_key(|t| t.order);
                let (bg, tc) = styled.last()
                    .map(|t| (t.bg_color, t.text_color)).unwrap_or((None, None));
                (e.info.id, e.info.name.clone(),
                 e.is_unplaced(), self.conflict_ids.contains(&e.info.id), bg, tc)
            })
            .collect();

        let all_conns: Vec<(Uuid, String, bool)> = {
            let evs = &self.events;
            let tags = &self.tags;
            let filter = &self.filter;
            self.connections.iter()
                .filter(|c| {
                    if connection_visible(c, tags, filter) { return true; }
                    if filter.partial_conn_match && filter.show_connections {
                        return c.events.iter()
                            .filter(|eid| evs.iter().any(|e| &e.info.id == *eid && event_visible(e, tags, filter)))
                            .count() >= 2;
                    }
                    false
                })
                .map(|c| (c.info.id, c.info.name.clone(), c.events.len() < 2))
                .collect()
        };

        let sources: Vec<(Uuid, String)> = self.sources.iter()
            .map(|s| (s.id, s.name.clone())).collect();

        SidePanel::left("navbar").default_width(220.0).show(ctx, |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter.tag_query)
                .hint_text("tags: colors::(red|blue)").desired_width(f32::INFINITY));
            ui.add(egui::TextEdit::singleline(&mut self.filter.name_query)
                .hint_text("name…").desired_width(f32::INFINITY));
            ui.add(egui::TextEdit::singleline(&mut self.filter.desc_query)
                .hint_text("description…").desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                ui.toggle_value(&mut self.filter.show_events, "Events");
                ui.toggle_value(&mut self.filter.show_connections, "Conn.");
                if ui.selectable_label(self.filter.partial_conn_match, "partial").clicked() {
                    self.filter.partial_conn_match = !self.filter.partial_conn_match;
                }
            });
            ui.separator();

            ui.label(egui::RichText::new("Sources").strong());
            let all_shown = self.filter.source_ids.is_empty() && !self.all_sources_unchecked;
            let mut toggle: Option<(Uuid, bool)> = None;
            for (sid, sname) in &sources {
                let mut shown = all_shown || self.filter.source_ids.contains(sid);
                if ui.checkbox(&mut shown, sname).changed() { toggle = Some((*sid, shown)); }
            }
            if let Some((sid, shown)) = toggle {
                if shown {
                    self.all_sources_unchecked = false;
                    self.filter.source_ids.insert(sid);
                    if self.sources.iter().all(|s| self.filter.source_ids.contains(&s.id)) {
                        self.filter.source_ids.clear();
                    }
                } else if all_shown {
                    self.filter.source_ids = self.sources.iter()
                        .filter(|s| s.id != sid).map(|s| s.id).collect();
                    self.all_sources_unchecked = self.filter.source_ids.is_empty();
                } else {
                    self.filter.source_ids.remove(&sid);
                    self.all_sources_unchecked = self.filter.source_ids.is_empty();
                }
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.add_source_name)
                    .hint_text("New source…").desired_width(120.0));
                if ui.small_button("+").clicked() && !self.add_source_name.is_empty() {
                    let id = Uuid::new_v4();
                    let name = std::mem::take(&mut self.add_source_name);
                    SourceDoc { id, name, last_synced: None, default_folder: None }
                        .push_into(&self.db).ok();
                    self.reload();
                }
            });
            ui.separator();

            ScrollArea::vertical().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Events");
                    if ui.small_button("+").clicked() {
                        self.add_event = Some(AddEvent::default());
                        self.add_conn = None;
                        self.selected = None;
                        self.show_views = false;
                        self.request_name_focus = true;
                    }
                });
                for (id, name, is_unplaced, is_conflict, bg, tc) in &all_events {
                    let prefix = if *is_unplaced { "○ " } else { "● " };
                    let mut rich = egui::RichText::new(format!("{prefix}{name}"));
                    if *is_conflict {
                        rich = rich.background_color(egui::Color32::from_rgb(180, 40, 40))
                                   .color(egui::Color32::WHITE);
                    } else {
                        if let Some(c) = bg { rich = rich.background_color(egui::Color32::from_rgb(c[0], c[1], c[2])); }
                        if let Some(c) = tc { rich = rich.color(egui::Color32::from_rgb(c[0], c[1], c[2])); }
                    }
                    let sel = self.selected == Some(Selected::Event(*id));
                    let r = ui.selectable_label(sel, rich);
                    if r.clicked() || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        self.selected = Some(Selected::Event(*id));
                        self.add_event = None;
                        self.add_conn = None;
                        self.show_views = false;
                    }
                }

                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.strong("Connections");
                    if ui.small_button("+").clicked() {
                        self.add_conn = Some(AddConnection::new(self.conn_types.first().map(|t| t.id)));
                        self.add_event = None;
                        self.selected = None;
                        self.show_views = false;
                        self.request_name_focus = true;
                    }
                });
                for (id, name, is_sparse) in &all_conns {
                    let prefix = if *is_sparse { "⋯ " } else { "↔ " };
                    let sel = self.selected == Some(Selected::Connection(*id));
                    let r = ui.selectable_label(sel, format!("{prefix}{name}"));
                    if r.clicked() || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                        self.selected = Some(Selected::Connection(*id));
                        self.add_event = None;
                        self.add_conn = None;
                        self.show_views = false;
                    }
                }

                if !ctx.memory(|m| m.focused().is_some()) {
                    let down = ctx.input(|i| i.key_pressed(egui::Key::ArrowDown));
                    let up   = ctx.input(|i| i.key_pressed(egui::Key::ArrowUp));
                    if down || up {
                        match self.selected.clone() {
                            Some(Selected::Event(id)) => {
                                if let Some(pos) = all_events.iter().position(|(eid, ..)| *eid == id) {
                                    let next = if down { (pos + 1).min(all_events.len().saturating_sub(1)) }
                                               else   { pos.saturating_sub(1) };
                                    if next != pos {
                                        self.selected = Some(Selected::Event(all_events[next].0));
                                        self.last_selected = None;
                                    }
                                }
                            }
                            Some(Selected::Connection(id)) => {
                                if let Some(pos) = all_conns.iter().position(|(cid, ..)| *cid == id) {
                                    let next = if down { (pos + 1).min(all_conns.len().saturating_sub(1)) }
                                               else   { pos.saturating_sub(1) };
                                    if next != pos {
                                        self.selected = Some(Selected::Connection(all_conns[next].0));
                                        self.last_selected = None;
                                    }
                                }
                            }
                            None => {
                                if down {
                                    if let Some((id, ..)) = all_events.first() {
                                        self.selected = Some(Selected::Event(*id));
                                    }
                                }
                            }
                        }
                    }
                }
            });
        });
    }
}
