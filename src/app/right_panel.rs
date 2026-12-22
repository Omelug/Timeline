use super::*;

fn link_regex() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\[([^\]]+)\]\((event|tag)://([^\)]+)\)").unwrap())
}

impl App {
    pub(super) fn right_panel(&mut self, ctx: &egui::Context) {
        if self.selected != self.last_selected {
            self.last_selected = self.selected.clone();
            match &self.selected {
                Some(Selected::Event(id)) => {
                    if let Some(e) = self.events.iter().find(|e| &e.info.id == id) {
                        self.edit_name = e.info.name.clone();
                        self.edit_desc = e.info.description.clone();
                        if let Some(t) = e.time {
                            self.edit_date = t.date_naive();
                            self.edit_hour = t.hour();
                            self.edit_minute = t.minute();
                        } else {
                            self.edit_date = chrono::Utc::now().date_naive();
                            self.edit_hour = 0;
                            self.edit_minute = 0;
                        }
                    }
                }
                Some(Selected::Connection(id)) => {
                    if let Some(c) = self.connections.iter().find(|c| &c.info.id == id) {
                        self.edit_name = c.info.name.clone();
                        self.edit_desc = c.info.description.clone();
                        self.edit_conn_type = Some(c.connection_type);
                    }
                }
                None => {}
            }
            self.after_search.clear();
            self.after_cursor = None;
            self.before_search.clear();
            self.before_cursor = None;
            self.conn_event_search.clear();
            self.conn_ev_cursor = None;
            self.event_source_search.clear();
            self.ev_src_cursor = None;
            self.desc_search.clear();
            self.desc_search_open = false;
            self.edit_tag_input.clear();
            self.tag_input_cursor = None;
        }
        let mut do_create_event = false;
        let mut do_create_conn = false;
        let mut do_cancel = false;
        let mut do_save_conn: Option<Uuid> = None;
        let mut do_save_event: Option<Uuid> = None;
        let mut do_add_tag_event: Option<(Uuid, String)> = None;
        let mut do_add_tag_conn: Option<(Uuid, String)> = None;
        let mut do_delete_event: Option<Uuid> = None;
        let mut do_delete_conn: Option<Uuid> = None;
        let mut do_add_source_to_event: Option<(Uuid, Uuid)> = None;
        let mut do_delete_multi = false;

        // Keep the right panel's width driven only by the user's resize drag.
        // Content (markdown tables, long labels, short/empty editors) must never
        // be able to grow or shrink the panel. When not dragging, force the
        // persisted PanelState back to the stored width before SidePanel reads it.
        let panel_id = egui::Id::new("right_panel");
        let resize_id = panel_id.with("__resize");
        let was_dragged = ctx.read_response(resize_id).is_some_and(|r| r.dragged());
        let is_resizing = ctx.is_being_dragged(resize_id) || was_dragged;
        if !is_resizing {
            if let Some(mut state) = egui::containers::panel::PanelState::load(ctx, panel_id) {
                if (state.rect.width() - self.right_panel_width).abs() > 0.5 {
                    state.rect.min.x = state.rect.max.x - self.right_panel_width;
                    ctx.data_mut(|d| d.insert_persisted(panel_id, state));
                }
            }
        }

        let panel_response = SidePanel::right("right_panel")
            .default_width(self.right_panel_width)
            .show(ctx, |ui| {
            // Horizontal scrolling must be enabled even though the panel itself
            // never scrolls sideways: with only vertical scrolling egui's
            // ScrollArea expands to fit overflowing content (e.g. markdown
            // tables), which then expands the whole SidePanel and its persisted
            // width. With both axes enabled, `auto_shrink([false, true])`
            // keeps the width fixed and clips/scrolls wide content instead.
            ScrollArea::both().auto_shrink([false, true]).show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                if self.add_event.is_some() {
                    ui.heading("Add Event");
                    ui.separator();
                    let state = self.add_event.as_mut().unwrap();
                    ui.label("Name:");
                    let name_r = ui.text_edit_singleline(&mut state.name);
                    if self.request_name_focus { name_r.request_focus(); self.request_name_focus = false; }
                    ui.separator();
                    ui.checkbox(&mut state.use_time, "Set specific time");
                    if state.use_time {
                        ui.horizontal(|ui| {
                            ui.add(DatePickerButton::new(&mut state.date).id_salt("add_ev_date"));
                            ui.add(egui::DragValue::new(&mut state.hour).range(0u32..=23u32).suffix("h"));
                            ui.label(":");
                            ui.add(egui::DragValue::new(&mut state.minute).range(0u32..=59u32).suffix("m"));
                        });
                    }
                    ui.separator();
                    ui.label("Description (markdown):");
                    ui.text_edit_multiline(&mut state.description);
                    ui.separator();
                    let save_kb = self.keybinds.save.clone();
                    ui.horizontal(|ui| {
                        let create = ui.button("Create").clicked()
                            || (ui.input(|i| save_kb.matches(i)) && !state.name.is_empty());
                        if create && !state.name.is_empty() { do_create_event = true; }
                        if ui.button("Cancel").clicked() { do_cancel = true; }
                    });

                } else if self.add_conn.is_some() {
                    ui.heading("Add Connection");
                    ui.separator();

                    let conn_types = self.conn_types.clone();
                    let all_events: Vec<(Uuid, String)> = {
                        let mut evs: Vec<&EventDoc> = self.events.iter().collect();
                        evs.sort_by_key(|e| (e.time.is_none(), e.time));
                        evs.iter().map(|e| (e.info.id, e.info.name.clone())).collect()
                    };

                    let state = self.add_conn.as_mut().unwrap();
                    ui.label("Name:");
                    let name_r = ui.text_edit_singleline(&mut state.name);
                    if self.request_name_focus { name_r.request_focus(); self.request_name_focus = false; }
                    ui.label("Type:");
                    for ct in &conn_types {
                        if ui.selectable_label(state.type_id == Some(ct.id), &ct.name).clicked() {
                            state.type_id = Some(ct.id);
                        }
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("Events:").strong());
                    let ev_ids: Vec<Uuid> = state.event_ids.iter().copied().collect();
                    for eid in &ev_ids {
                        ui.horizontal(|ui| {
                            let ename = all_events.iter().find(|(id, _)| id == eid)
                                .map(|(_, n)| n.as_str()).unwrap_or("?");
                            ui.label(ename);
                            if ui.small_button("-").clicked() { state.event_ids.remove(eid); }
                        });
                    }
                    let q = state.event_search.to_lowercase();
                    let avail: Vec<_> = all_events.iter()
                        .filter(|(eid, n)| !state.event_ids.contains(eid) && (q.is_empty() || n.to_lowercase().contains(&q)))
                        .collect();
                    let no_match = !q.is_empty() && avail.is_empty();
                    let fill = if no_match { egui::Color32::from_rgba_unmultiplied(180, 0, 0, 80) } else { egui::Color32::TRANSPARENT };
                    let te = egui::Frame::none().fill(fill).show(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut state.event_search)
                            .hint_text("search events…").desired_width(180.0))
                    }).inner;
                    if te.changed() { state.ev_cursor = None; }
                    if te.has_focus() && !avail.is_empty() {
                        let n = avail.len();
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                            state.ev_cursor = Some(state.ev_cursor.map_or(0, |c| (c+1).min(n-1)));
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                            state.ev_cursor = Some(state.ev_cursor.map_or(0, |c| c.saturating_sub(1)));
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            if let Some((eid, _)) = state.ev_cursor.and_then(|c| avail.get(c)) {
                                state.event_ids.insert(*eid);
                                state.ev_cursor = None;
                            }
                        }
                    }
                    let cur = state.ev_cursor;
                    egui::ScrollArea::vertical().max_height(120.0).id_salt("add_conn_ev_list").show(ui, |ui| {
                        for (i, (eid, ename)) in avail.iter().enumerate() {
                            let eid = *eid;
                            if ui.selectable_label(cur == Some(i), ename.as_str()).clicked() {
                                state.event_ids.insert(eid);
                                state.ev_cursor = None;
                            }
                        }
                    });
                    ui.separator();
                    ui.label("Description (markdown):");
                    ui.text_edit_multiline(&mut state.description);
                    ui.separator();
                    let save_kb = self.keybinds.save.clone();
                    ui.horizontal(|ui| {
                        let create = ui.button("Create").clicked()
                            || (ui.input(|i| save_kb.matches(i)) && !state.name.is_empty() && state.type_id.is_some());
                        if create && !state.name.is_empty() && state.type_id.is_some() { do_create_conn = true; }
                        if ui.button("Cancel").clicked() { do_cancel = true; }
                    });

                } else if self.show_views {
                    ui.heading("Views");
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.new_view_name)
                            .hint_text("View name…").desired_width(160.0));
                        if ui.button("Save current").clicked() && !self.new_view_name.is_empty() {
                            let view = SavedViewDoc {
                                id: Uuid::new_v4(),
                                name: std::mem::take(&mut self.new_view_name),
                                filter: self.filter.clone(),
                            };
                            self.store.save_saved_view(&view);
                            self.reload();
                        }
                    });
                    ui.separator();
                    let views = self.saved_views.clone();
                    for view in &views {
                        ui.horizontal(|ui| {
                            let is_active = self.active_view_id == Some(view.id);
                            if ui.selectable_label(is_active, &view.name).clicked() {
                                if !is_active {
                                    self.filter = view.filter.clone();
                                    self.prev_filter = self.filter.clone();
                                    self.active_view_id = Some(view.id);
                                }
                            }
                            if ui.small_button("🗑").clicked() {
                                self.store.delete_saved_view(view.id);
                                if self.active_view_id == Some(view.id) {
                                    self.active_view_id = None;
                                }
                                self.reload();
                            }
                        });
                    }

                } else if !self.extra_selected.is_empty() {
                    let n_ev   = self.selected.iter().chain(self.extra_selected.iter())
                        .filter(|s| matches!(s, Selected::Event(_))).count();
                    let n_conn = self.selected.iter().chain(self.extra_selected.iter())
                        .filter(|s| matches!(s, Selected::Connection(_))).count();
                    let total  = n_ev + n_conn;
                    ui.heading(format!("{total} selected"));
                    ui.separator();
                    if n_ev   > 0 { ui.label(format!("Events: {n_ev}")); }
                    if n_conn > 0 { ui.label(format!("Connections: {n_conn}")); }
                    ui.add_space(8.0);
                    if ui.button("🗑 Delete all").clicked()
                        || ctx.input(|i| self.keybinds.delete.matches(i))
                    {
                        do_delete_multi = true;
                    }
                    ui.add_space(4.0);
                    if ui.small_button("Clear selection").clicked() {
                        self.selected = None;
                        self.extra_selected.clear();
                    }
                } else {
                    match self.selected.clone() {
                        Some(Selected::Event(id)) => {
                            self.show_event_editor(ui, ctx, id, &mut do_save_event, &mut do_delete_event, &mut do_add_tag_event, &mut do_add_source_to_event);
                        }
                        Some(Selected::Connection(id)) => {
                            self.show_connection_editor(ui, ctx, id, &mut do_save_conn, &mut do_delete_conn, &mut do_add_tag_conn);
                        }
                        None => {
                            ui.weak("Select an item or use + to add.");
                        }
                    }
                }
            });
        });
        if is_resizing {
            self.right_panel_width = panel_response.response.rect.width();
        }

        // ── Apply deferred actions ─────────────────────────────────────────
        if do_create_event {
            let state = self.add_event.take().unwrap();
            let time = state.use_time.then(|| {
                state.date.and_hms_opt(state.hour, state.minute, 0).unwrap().and_utc()
            });
            self.create_event(state.name, state.description, time);
            self.add_event = Some(AddEvent::default());
        }
        if do_create_conn {
            let state = self.add_conn.take().unwrap();
            let type_id = state.type_id;
            if let Some(tid) = type_id {
                self.create_connection_with(state.name, state.description, tid, state.event_ids);
            }
            let next_type = type_id.or_else(|| self.conn_types.first().map(|t| t.id));
            self.add_conn = Some(AddConnection::new(next_type));
        }
        if do_cancel {
            self.add_event = None;
            self.add_conn = None;
            self.add_source = None;
        }
        if let Some(id) = do_save_event {
            let name = self.edit_name.clone();
            let desc = self.edit_desc.clone();
            self.update_event(id, |ev| { ev.info.name = name; ev.info.description = desc; });
        }
        if let Some(id) = do_save_conn {
            let name = self.edit_name.clone();
            let desc = self.edit_desc.clone();
            let typ = self.edit_conn_type;
            self.update_connection(id, |conn| {
                conn.info.name = name;
                conn.info.description = desc;
                if let Some(t) = typ { conn.connection_type = t; }
            });
        }
        if let Some((eid, tag_name)) = do_add_tag_event {
            let tid = self.find_or_create_tag(&tag_name);
            if tid != Uuid::nil() {
                self.update_event(eid, |ev| { ev.info.tags.insert(tid); });
            }
        }
        if let Some((cid, tag_name)) = do_add_tag_conn {
            let tid = self.find_or_create_tag(&tag_name);
            if tid != Uuid::nil() {
                self.update_connection(cid, |conn| { conn.info.tags.insert(tid); });
            }
        }
        if let Some((eid, sid)) = do_add_source_to_event {
            self.update_event(eid, |ev| { ev.sources.insert(sid); });
        }
        if let Some(id) = do_delete_event { self.delete_event_id(id); }
        if let Some(id) = do_delete_conn  { self.delete_connection_id(id); }
        if do_delete_multi { self.delete_selected(); }
    }

    fn show_event_editor(
        &mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: Uuid,
        do_save: &mut Option<Uuid>, do_delete: &mut Option<Uuid>,
        do_add_tag: &mut Option<(Uuid, String)>, do_add_source: &mut Option<(Uuid, Uuid)>,
    ) {
        let e = self.events.iter().find(|e| e.info.id == id).cloned();
        if let Some(e) = e {
            ui.heading(format!("Event: {}", e.info.name));
            ui.separator();
            ui.label("Name:");
            ui.text_edit_singleline(&mut self.edit_name);
            egui::CollapsingHeader::new("📝 Description").default_open(false).show(ui, |ui| {
                ui.text_edit_multiline(&mut self.edit_desc);
            });
            if ctx.input(|i| self.keybinds.save.matches(i))   { *do_save = Some(id); }
            if ctx.input(|i| self.keybinds.delete.matches(i)) { *do_delete = Some(id); }
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() { *do_save = Some(id); }
                if ui.button("🗑 Delete").clicked() { *do_delete = Some(id); }
            });
            ui.separator();

            ui.collapsing("📡 Sources", |ui| {
                let src_ids: Vec<Uuid> = e.sources.iter().copied().collect();
                let all_srcs = self.sources.clone();
                for sid in &src_ids {
                    ui.horizontal(|ui| {
                        let sname = all_srcs.iter().find(|s| s.id == *sid)
                            .map(|s| s.name.as_str()).unwrap_or("?");
                        ui.label(sname);
                        if ui.small_button("-").clicked() {
                            self.update_event(id, |ev| { ev.sources.remove(sid); });
                        }
                    });
                }
                let q = self.event_source_search.to_lowercase();
                let avail: Vec<_> = all_srcs.iter()
                    .filter(|s| !e.sources.contains(&s.id) && (q.is_empty() || s.name.to_lowercase().contains(&q)))
                    .collect();
                let no_match = !q.is_empty() && avail.is_empty();
                let fill = if no_match { egui::Color32::from_rgba_unmultiplied(180, 0, 0, 80) } else { egui::Color32::TRANSPARENT };
                let te = egui::Frame::none().fill(fill).show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.event_source_search)
                        .hint_text("search sources…").desired_width(180.0))
                }).inner;
                if te.changed() { self.ev_src_cursor = None; }
                if te.has_focus() && !avail.is_empty() {
                    let n = avail.len();
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                        self.ev_src_cursor = Some(self.ev_src_cursor.map_or(0, |c| (c+1).min(n-1)));
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                        self.ev_src_cursor = Some(self.ev_src_cursor.map_or(0, |c| c.saturating_sub(1)));
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        if let Some(src) = self.ev_src_cursor.and_then(|c| avail.get(c)) {
                            *do_add_source = Some((id, src.id));
                            self.ev_src_cursor = None;
                        }
                    }
                }
                let cur = self.ev_src_cursor;
                for (i, src) in avail.iter().enumerate() {
                    if ui.selectable_label(cur == Some(i), &src.name).clicked() {
                        *do_add_source = Some((id, src.id));
                        self.ev_src_cursor = None;
                    }
                }
            });

            ui.collapsing("⏱ Time", |ui| {
                if let Some(t) = e.time {
                    ui.label(egui::RichText::new(fmt_time(&t)).monospace());
                }
                ui.horizontal(|ui| {
                    ui.add(DatePickerButton::new(&mut self.edit_date).id_salt("ev_date"));
                    ui.add(egui::DragValue::new(&mut self.edit_hour).range(0u32..=23u32).suffix("h"));
                    ui.label(":");
                    ui.add(egui::DragValue::new(&mut self.edit_minute).range(0u32..=59u32).suffix("m"));
                });
                ui.horizontal(|ui| {
                    if ui.button("Set time").clicked() {
                        let ndt = self.edit_date.and_hms_opt(self.edit_hour, self.edit_minute, 0).unwrap();
                        self.update_event(id, |ev| { ev.time = Some(ndt.and_utc()); });
                    }
                    if e.time.is_some() && ui.button("Clear").clicked() {
                        self.update_event(id, |ev| { ev.time = None; });
                    }
                });
            });

            ui.collapsing("🔗 Ordering", |ui| {
                let all_other: Vec<(Uuid, String)> = {
                    let mut evs: Vec<&EventDoc> = self.events.iter().filter(|ev| ev.info.id != id).collect();
                    evs.sort_by_key(|e| (e.time.is_none(), e.time));
                    evs.iter().map(|ev| (ev.info.id, ev.info.name.clone())).collect()
                };

                ui.label(egui::RichText::new("Comes after:").strong());
                let after_ids: Vec<Uuid> = e.after.iter().copied().collect();
                for aid in &after_ids {
                    ui.horizontal(|ui| {
                        let name = all_other.iter().find(|(i, _)| i == aid).map(|(_, n)| n.as_str()).unwrap_or("?");
                        ui.label(name);
                        if ui.small_button("-").clicked() { self.update_event(id, |ev| { ev.after.remove(aid); }); }
                    });
                }
                {
                    let q = self.after_search.to_lowercase();
                    let avail: Vec<_> = all_other.iter()
                        .filter(|(eid, n)| !e.after.contains(eid) && (q.is_empty() || n.to_lowercase().contains(&q)))
                        .collect();
                    let no_match = !q.is_empty() && avail.is_empty();
                    let fill = if no_match { egui::Color32::from_rgba_unmultiplied(180, 0, 0, 80) } else { egui::Color32::TRANSPARENT };
                    let te = egui::Frame::none().fill(fill).show(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.after_search).hint_text("search events…").desired_width(180.0))
                    }).inner;
                    if te.changed() { self.after_cursor = None; }
                    if te.has_focus() && !avail.is_empty() {
                        let n = avail.len();
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) { self.after_cursor = Some(self.after_cursor.map_or(0, |c| (c+1).min(n-1))); }
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) { self.after_cursor = Some(self.after_cursor.map_or(0, |c| c.saturating_sub(1))); }
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            if let Some((eid, _)) = self.after_cursor.and_then(|c| avail.get(c)) {
                                let eid = *eid;
                                self.update_event(id, |ev| { ev.after.insert(eid); });
                                self.after_cursor = None;
                            }
                        }
                    }
                    let cur = self.after_cursor;
                    egui::ScrollArea::vertical().max_height(80.0).id_salt("after_list").show(ui, |ui| {
                        for (i, (eid, en)) in avail.iter().enumerate() {
                            let eid = *eid;
                            if ui.selectable_label(cur == Some(i), en.as_str()).clicked() {
                                self.update_event(id, |ev| { ev.after.insert(eid); });
                                self.after_cursor = None;
                            }
                        }
                    });
                }

                ui.add_space(4.0);
                ui.label(egui::RichText::new("Comes before:").strong());
                let before_ids: Vec<Uuid> = e.before.iter().copied().collect();
                for bid in &before_ids {
                    ui.horizontal(|ui| {
                        let name = all_other.iter().find(|(i, _)| i == bid).map(|(_, n)| n.as_str()).unwrap_or("?");
                        ui.label(name);
                        if ui.small_button("-").clicked() { self.update_event(id, |ev| { ev.before.remove(bid); }); }
                    });
                }
                {
                    let q = self.before_search.to_lowercase();
                    let avail: Vec<_> = all_other.iter()
                        .filter(|(eid, n)| !e.before.contains(eid) && (q.is_empty() || n.to_lowercase().contains(&q)))
                        .collect();
                    let no_match = !q.is_empty() && avail.is_empty();
                    let fill = if no_match { egui::Color32::from_rgba_unmultiplied(180, 0, 0, 80) } else { egui::Color32::TRANSPARENT };
                    let te = egui::Frame::none().fill(fill).show(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.before_search).hint_text("search events…").desired_width(180.0))
                    }).inner;
                    if te.changed() { self.before_cursor = None; }
                    if te.has_focus() && !avail.is_empty() {
                        let n = avail.len();
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) { self.before_cursor = Some(self.before_cursor.map_or(0, |c| (c+1).min(n-1))); }
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) { self.before_cursor = Some(self.before_cursor.map_or(0, |c| c.saturating_sub(1))); }
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            if let Some((eid, _)) = self.before_cursor.and_then(|c| avail.get(c)) {
                                let eid = *eid;
                                self.update_event(id, |ev| { ev.before.insert(eid); });
                                self.before_cursor = None;
                            }
                        }
                    }
                    let cur = self.before_cursor;
                    egui::ScrollArea::vertical().max_height(80.0).id_salt("before_list").show(ui, |ui| {
                        for (i, (eid, en)) in avail.iter().enumerate() {
                            let eid = *eid;
                            if ui.selectable_label(cur == Some(i), en.as_str()).clicked() {
                                self.update_event(id, |ev| { ev.before.insert(eid); });
                                self.before_cursor = None;
                            }
                        }
                    });
                }
            });

            ui.collapsing("🏷 Tags", |ui| {
                let all_tags = self.tags.clone();
                let mut tag_display: Vec<(Uuid, String)> = e.info.tags.iter().copied()
                    .filter_map(|tid| all_tags.iter().find(|t| t.id == tid)
                        .map(|t| (tid, t.full_name(&all_tags))))
                    .collect();
                tag_display.sort_by(|a, b| a.1.cmp(&b.1));
                for (tid, tname) in &tag_display {
                    ui.horizontal(|ui| {
                        ui.label(tname);
                        if ui.small_button("-").clicked() {
                            self.update_event(id, |ev| { ev.info.tags.remove(tid); });
                        }
                    });
                }
                let (te, btn_clicked) = ui.horizontal(|ui| {
                    let te = ui.add(egui::TextEdit::singleline(&mut self.edit_tag_input)
                        .hint_text("tag or a::b::c").desired_width(140.0));
                    (te, ui.small_button("+").clicked())
                }).inner;
                if te.changed() { self.tag_input_cursor = None; }
                let suggestions: Vec<String> = if !self.edit_tag_input.is_empty() {
                    let q = self.edit_tag_input.to_lowercase();
                    all_tags.iter()
                        .filter(|t| !e.info.tags.contains(&t.id) && t.full_name(&all_tags).to_lowercase().contains(&q))
                        .map(|t| t.full_name(&all_tags)).collect()
                } else { vec![] };
                let n = suggestions.len();
                if self.tag_input_cursor.is_some_and(|c| c >= n) { self.tag_input_cursor = None; }
                if te.has_focus() && n > 0 {
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                        self.tag_input_cursor = Some(self.tag_input_cursor.map_or(0, |c| (c+1).min(n-1)));
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                        self.tag_input_cursor = Some(self.tag_input_cursor.map_or(0, |c| c.saturating_sub(1)));
                    }
                }
                let enter = te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (enter || btn_clicked) && !self.edit_tag_input.is_empty() {
                    let chosen = self.tag_input_cursor
                        .and_then(|c| suggestions.get(c).cloned())
                        .unwrap_or_else(|| std::mem::take(&mut self.edit_tag_input));
                    self.edit_tag_input.clear();
                    self.tag_input_cursor = None;
                    *do_add_tag = Some((id, chosen));
                }
                if n > 0 {
                    let cur = self.tag_input_cursor;
                    egui::ScrollArea::vertical().max_height(80.0).id_salt("tag_suggest_ev").show(ui, |ui| {
                        for (i, fname) in suggestions.iter().enumerate() {
                            if ui.selectable_label(cur == Some(i), fname.as_str()).clicked() {
                                *do_add_tag = Some((id, fname.clone()));
                                self.edit_tag_input.clear();
                                self.tag_input_cursor = None;
                            }
                        }
                    });
                }
            });

            ui.separator();
            ui.label(egui::RichText::new("Preview:").weak().small());
            let desc = e.info.description.clone();
            self.show_markdown_with_links(ui, &desc);
        }
    }

    fn show_connection_editor(
        &mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: Uuid,
        do_save: &mut Option<Uuid>, do_delete: &mut Option<Uuid>,
        do_add_tag: &mut Option<(Uuid, String)>,
    ) {
        let c = self.connections.iter().find(|c| c.info.id == id).cloned();
        if let Some(c) = c {
            ui.heading(format!("Connection: {}", c.info.name));
            ui.separator();
            ui.label("Name:");
            ui.text_edit_singleline(&mut self.edit_name);
            ui.label("Type:");
            let conn_types = self.conn_types.clone();
            for ct in &conn_types {
                let r = ui.selectable_label(self.edit_conn_type == Some(ct.id), &ct.name);
                if r.clicked() || (r.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter))) {
                    self.edit_conn_type = Some(ct.id);
                }
            }
            egui::CollapsingHeader::new("📝 Description").default_open(false).show(ui, |ui| {
                ui.text_edit_multiline(&mut self.edit_desc);
            });
            if ctx.input(|i| self.keybinds.save.matches(i))   { *do_save = Some(id); }
            if ctx.input(|i| self.keybinds.delete.matches(i)) { *do_delete = Some(id); }
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() { *do_save = Some(id); }
                if ui.button("🗑 Delete").clicked() { *do_delete = Some(id); }
            });

            ui.separator();
            ui.label(egui::RichText::new("Events in connection:").strong());
            let all_events: Vec<(Uuid, String)> = {
                let mut evs: Vec<&EventDoc> = self.events.iter().collect();
                evs.sort_by_key(|e| (e.time.is_none(), e.time));
                evs.iter().map(|e| (e.info.id, e.info.name.clone())).collect()
            };
            let mut ev_ids: Vec<Uuid> = c.events.iter().copied().collect();
            ev_ids.sort_by(|a, b| {
                let ta = self.events.iter().find(|e| e.info.id == *a).and_then(|e| e.time);
                let tb = self.events.iter().find(|e| e.info.id == *b).and_then(|e| e.time);
                match (ta, tb) {
                    (Some(ta), Some(tb)) => ta.cmp(&tb),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
            });
            for eid in &ev_ids {
                ui.horizontal(|ui| {
                    let ename = all_events.iter().find(|(i, _)| i == eid).map(|(_, n)| n.as_str()).unwrap_or("?");
                    ui.label(ename);
                    if ui.small_button("-").clicked() {
                        self.update_connection(id, |conn| { conn.events.remove(eid); });
                    }
                });
            }
            {
                let q = self.conn_event_search.to_lowercase();
                let avail: Vec<_> = all_events.iter()
                    .filter(|(eid, n)| !c.events.contains(eid) && (q.is_empty() || n.to_lowercase().contains(&q)))
                    .collect();
                let no_match = !q.is_empty() && avail.is_empty();
                let fill = if no_match { egui::Color32::from_rgba_unmultiplied(180, 0, 0, 80) } else { egui::Color32::TRANSPARENT };
                let te = egui::Frame::none().fill(fill).show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.conn_event_search)
                        .hint_text("search events…").desired_width(180.0))
                }).inner;
                if te.changed() { self.conn_ev_cursor = None; }
                if te.has_focus() && !avail.is_empty() {
                    let n = avail.len();
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) { self.conn_ev_cursor = Some(self.conn_ev_cursor.map_or(0, |c| (c+1).min(n-1))); }
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) { self.conn_ev_cursor = Some(self.conn_ev_cursor.map_or(0, |c| c.saturating_sub(1))); }
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        if let Some((eid, _)) = self.conn_ev_cursor.and_then(|c| avail.get(c)) {
                            let eid = *eid;
                            self.update_connection(id, |conn| { conn.events.insert(eid); });
                            self.conn_ev_cursor = None;
                        }
                    }
                }
                let cur = self.conn_ev_cursor;
                egui::ScrollArea::vertical().max_height(120.0).id_salt("conn_ev_list").show(ui, |ui| {
                    for (i, (eid, ename)) in avail.iter().enumerate() {
                        let eid = *eid;
                        if ui.selectable_label(cur == Some(i), ename.as_str()).clicked() {
                            self.update_connection(id, |conn| { conn.events.insert(eid); });
                            self.conn_ev_cursor = None;
                        }
                    }
                });
            }

            ui.collapsing("🏷 Tags", |ui| {
                let cid = id;
                let all_tags = self.tags.clone();
                let mut tag_display: Vec<(Uuid, String)> = c.info.tags.iter().copied()
                    .filter_map(|tid| all_tags.iter().find(|t| t.id == tid)
                        .map(|t| (tid, t.full_name(&all_tags))))
                    .collect();
                tag_display.sort_by(|a, b| a.1.cmp(&b.1));
                for (tid, tname) in &tag_display {
                    ui.horizontal(|ui| {
                        ui.label(tname);
                        if ui.small_button("-").clicked() {
                            self.update_connection(cid, |conn| { conn.info.tags.remove(tid); });
                        }
                    });
                }
                let (te, btn_clicked) = ui.horizontal(|ui| {
                    let te = ui.add(egui::TextEdit::singleline(&mut self.edit_tag_input)
                        .hint_text("tag or a::b::c").desired_width(140.0));
                    (te, ui.small_button("+").clicked())
                }).inner;
                if te.changed() { self.tag_input_cursor = None; }
                let suggestions: Vec<String> = if !self.edit_tag_input.is_empty() {
                    let q = self.edit_tag_input.to_lowercase();
                    all_tags.iter()
                        .filter(|t| !c.info.tags.contains(&t.id) && t.full_name(&all_tags).to_lowercase().contains(&q))
                        .map(|t| t.full_name(&all_tags)).collect()
                } else { vec![] };
                let n = suggestions.len();
                if self.tag_input_cursor.is_some_and(|c| c >= n) { self.tag_input_cursor = None; }
                if te.has_focus() && n > 0 {
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                        self.tag_input_cursor = Some(self.tag_input_cursor.map_or(0, |c| (c+1).min(n-1)));
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                        self.tag_input_cursor = Some(self.tag_input_cursor.map_or(0, |c| c.saturating_sub(1)));
                    }
                }
                let enter = te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (enter || btn_clicked) && !self.edit_tag_input.is_empty() {
                    let chosen = self.tag_input_cursor
                        .and_then(|c| suggestions.get(c).cloned())
                        .unwrap_or_else(|| std::mem::take(&mut self.edit_tag_input));
                    self.edit_tag_input.clear();
                    self.tag_input_cursor = None;
                    *do_add_tag = Some((cid, chosen));
                }
                if n > 0 {
                    let cur = self.tag_input_cursor;
                    egui::ScrollArea::vertical().max_height(80.0).id_salt("tag_suggest_conn").show(ui, |ui| {
                        for (i, fname) in suggestions.iter().enumerate() {
                            if ui.selectable_label(cur == Some(i), fname.as_str()).clicked() {
                                *do_add_tag = Some((cid, fname.clone()));
                                self.edit_tag_input.clear();
                                self.tag_input_cursor = None;
                            }
                        }
                    });
                }
            });

            ui.separator();
            ui.label(egui::RichText::new("Preview:").weak().small());
            let desc = c.info.description.clone();
            self.show_markdown_with_links(ui, &desc);
        }
    }

    fn show_markdown_with_links(&mut self, ui: &mut egui::Ui, desc: &str) {
        // Toggle search bar with Ctrl+F
        if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F)) {
            self.desc_search_open = !self.desc_search_open;
            if !self.desc_search_open { self.desc_search.clear(); }
        }

        if self.desc_search_open {
            ui.horizontal(|ui| {
                let te = ui.add(egui::TextEdit::singleline(&mut self.desc_search)
                    .hint_text("search…").desired_width(160.0));
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.desc_search_open = false;
                    self.desc_search.clear();
                }
                // request focus when first opened
                if te.gained_focus() || (self.desc_search.is_empty() && !te.has_focus()) {
                    te.request_focus();
                }
                if !self.desc_search.is_empty() {
                    let q = self.desc_search.to_lowercase();
                    let count = desc.to_lowercase().matches(q.as_str()).count();
                    if count == 0 {
                        ui.colored_label(egui::Color32::RED, "no match");
                    } else {
                        ui.label(format!("{count} match{}", if count == 1 { "" } else { "es" }));
                    }
                }
            });
            if !self.desc_search.is_empty() {
                let q = self.desc_search.to_lowercase();
                let snippets: Vec<&str> = desc.lines()
                    .filter(|l| l.to_lowercase().contains(q.as_str()))
                    .collect();
                if !snippets.is_empty() {
                    let avail_w = ui.available_width().max(0.0);
                    egui::ScrollArea::vertical().max_height(120.0).id_salt("desc_search_results").show(ui, |ui| {
                        ui.scope(|ui| {
                            ui.set_max_width(avail_w);
                            for line in snippets {
                                ui.label(egui::RichText::new(line).small().weak());
                            }
                        });
                    });
                }
            }
            ui.separator();
        }

        let re = link_regex();
        // Render event:// and tag:// links as clickable buttons
        let mut nav_event: Option<String> = None;
        let mut nav_tag: Option<String> = None;
        if re.is_match(desc) {
            ui.horizontal_wrapped(|ui| {
                for cap in re.captures_iter(desc) {
                    let text = cap[1].to_string();
                    let target = cap[3].to_string();
                    match &cap[2] {
                        "event" => { if ui.link(&text).clicked() { nav_event = Some(target); } }
                        "tag"   => { if ui.link(format!("#{text}")).clicked() { nav_tag = Some(target); } }
                        _ => {}
                    }
                }
            });
        }
        // Strip special links from markdown so they don't open the OS browser
        let safe = re.replace_all(desc, "$1").to_string();
        // Constrain width so markdown tables can't force the panel wider than user set it
        let avail_w = ui.available_width().max(0.0);
        ui.scope(|ui| {
            ui.set_max_width(avail_w);
            CommonMarkViewer::new().show(ui, &mut self.md_cache, &safe);
        });

        if let Some(name) = nav_event {
            if let Some(ev) = self.events.iter().find(|e| e.info.name == name) {
                self.selected = Some(Selected::Event(ev.info.id));
                self.selected_source = None;
            }
        }
        if let Some(path) = nav_tag {
            self.filter.tag_query = path;
        }
    }
}
