use super::picker::{
    FormAction, create_cancel_buttons, pair_picker, sorted_event_choices, tag_editor,
};
use super::*;
use chrono::Timelike;

fn axis_enabled_by_name(filter: &FilterState, name: &str) -> bool {
    match name {
        "Star" => filter.show_star_axis,
        "Aukro Price" => filter.show_price_axis,
        "Aukro Watchers" => filter.show_watchers_axis,
        _ => false,
    }
}

fn axis_set_enabled_by_name(filter: &mut FilterState, name: &str, enabled: bool) {
    match name {
        "Star" => filter.show_star_axis = enabled,
        "Aukro Price" => filter.show_price_axis = enabled,
        "Aukro Watchers" => filter.show_watchers_axis = enabled,
        _ => {}
    }
}

fn link_regex() -> &'static regex::Regex {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"\[([^]]+)]\((event|tag)://([^)]+)\)").unwrap())
}

fn editor_action_buttons(
    ui: &mut egui::Ui,
    id: Uuid,
    do_save: &mut Option<Uuid>,
    do_delete: &mut Option<Uuid>,
) {
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            *do_save = Some(id);
        }
        if ui.button("🗑 Delete").clicked() {
            *do_delete = Some(id);
        }
    });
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
                    match create_cancel_buttons(ui, &save_kb, !state.name.is_empty()) {
                        Some(FormAction::Create) => do_create_event = true,
                        Some(FormAction::Cancel) => do_cancel = true,
                        None => {}
                    }

                } else if self.add_conn.is_some() {
                    ui.heading("Add Connection");
                    ui.separator();

                    let conn_types = self.conn_types.clone();
                    let all_events = sorted_event_choices(&self.events, None);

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
                    let candidates: Vec<(Uuid, String)> = all_events
                        .iter()
                        .filter(|(eid, _)| !state.event_ids.contains(eid))
                        .cloned()
                        .collect();
                    if let Some(chosen) = pair_picker(
                        ui,
                        &mut state.event_search,
                        &mut state.ev_cursor,
                        "search events…",
                        "add_conn_ev_list",
                        120.0,
                        &candidates,
                    ) {
                        state.event_ids.insert(chosen);
                    }
                    ui.separator();
                    ui.label("Description (markdown):");
                    ui.text_edit_multiline(&mut state.description);
                    ui.separator();
                    let save_kb = self.keybinds.save.clone();
                    let can_create = !state.name.is_empty() && state.type_id.is_some();
                    match create_cancel_buttons(ui, &save_kb, can_create) {
                        Some(FormAction::Create) => do_create_conn = true,
                        Some(FormAction::Cancel) => do_cancel = true,
                        None => {}
                    }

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
                    let mut do_save_view: Option<SavedViewDoc> = None;
                    let mut do_delete_view: Option<Uuid> = None;
                    for view in &views {
                        let is_active = self.active_view_id == Some(view.id);

                        ui.horizontal(|ui| {
                            if ui.selectable_label(is_active, &view.name).clicked() {
                                if !is_active {
                                    // flush previous draft
                                    if let (Some(prev_id), Some(f)) = (self.active_view_id, self.edit_view_filter.take()) {
                                        if let Some(prev_view) = views.iter().find(|v| v.id == prev_id) {
                                            let mut v = prev_view.clone();
                                            v.filter = f;
                                            do_save_view = Some(v);
                                        }
                                    }
                                    self.active_view_id = Some(view.id);
                                    self.edit_view_filter = Some(view.filter.clone());
                                    self.filter = view.filter.clone();
                                    self.prev_filter = self.filter.clone();
                                    // source_ids empty = all shown; never treat a view restore as "all hidden"
                                    self.all_sources_unchecked = false;
                                }
                            }
                            if ui.small_button("🗑").clicked() {
                                do_delete_view = Some(view.id);
                            }
                        });

                        if is_active {
                            if let Some(draft) = &mut self.edit_view_filter {
                                ui.indent(view.id, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.toggle_value(&mut draft.show_events, "Events");
                                        ui.toggle_value(&mut draft.show_connections, "Conn.");
                                        if ui.selectable_label(draft.partial_conn_match, "partial").clicked() {
                                            draft.partial_conn_match = !draft.partial_conn_match;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Layout:");
                                        if ui.selectable_label(!draft.graph_horizontal, "↕").on_hover_text("Vertical").clicked() { draft.graph_horizontal = false; }
                                        if ui.selectable_label( draft.graph_horizontal, "↔").on_hover_text("Horizontal").clicked() { draft.graph_horizontal = true; }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("Spacing:");
                                        if ui.selectable_label(draft.time_spacing == TimeSpacing::Constant,     "≡").on_hover_text("Constant").clicked()     { draft.time_spacing = TimeSpacing::Constant; }
                                        if ui.selectable_label(draft.time_spacing == TimeSpacing::Proportional, "∝").on_hover_text("Proportional to time").clicked() { draft.time_spacing = TimeSpacing::Proportional; }
                                        if ui.selectable_label(draft.time_spacing == TimeSpacing::Spread,       "⟺").on_hover_text("Spread to fill viewport").clicked() { draft.time_spacing = TimeSpacing::Spread; }
                                    });
                                    ui.add(egui::Slider::new(&mut draft.source_gap, 5.0..=80.0)
                                        .text("Source gap")
                                        .step_by(1.0));
                                    // Axis list is rendered outside this closure (needs self.*)
                                    ui.horizontal(|ui| {
                                        ui.toggle_value(&mut draft.show_time_axis, "⏱ Time axis")
                                            .on_hover_text("Show timestamp next to each event");
                                        if draft.show_time_axis {
                                            if ui.selectable_label(!draft.time_axis_right, if draft.graph_horizontal { "⬆ Top" } else { "◀ Left" })
                                                .clicked() { draft.time_axis_right = false; }
                                            if ui.selectable_label( draft.time_axis_right, if draft.graph_horizontal { "⬇ Bottom" } else { "▶ Right" })
                                                .clicked() { draft.time_axis_right = true; }
                                        }
                                    });
                                    if draft.show_time_axis {
                                        ui.horizontal(|ui| {
                                            ui.label("Format:");
                                            ui.add(egui::TextEdit::singleline(&mut draft.time_format)
                                                .desired_width(100.0)
                                                .hint_text("%Y-%m-%d"));
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        ui.toggle_value(&mut draft.show_source_bar, "📋 Source bar")
                                            .on_hover_text("Show a fixed bar below the timeline with source names (vertical mode only)");
                                        // Compact-columns toggle: disabled when bar is shown (bar needs 1:1 layout)
                                        let compact_resp = ui.add_enabled(
                                            !draft.show_source_bar,
                                            egui::SelectableLabel::new(draft.compact_source_cols, "Pack"),
                                        );
                                        if draft.show_source_bar {
                                            compact_resp.on_disabled_hover_text(
                                                "Source bar requires one column per source",
                                            );
                                        } else if compact_resp.clicked() {
                                            draft.compact_source_cols = !draft.compact_source_cols;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.toggle_value(&mut draft.show_yt_thumbnails, "🎬 YT Thumbnails")
                                            .on_hover_text("Show YouTube video thumbnails inline in the canvas (vertical mode; increases row spacing to 90 px)");
                                    });
                                });
                            // ── Axis order (draggable list) ─────────────────
                            // Rendered after the indent closure so we can access
                            // both `draft` and `self.*` fields without borrow conflicts.
                                // Populate axis_order from plugin registration on first open.
                                if draft.axis_order.is_empty() {
                                    draft.axis_order = self.view_plugins.iter()
                                        .map(|p| p.name().to_string()).collect();
                                }

                                let mouse_y = ui.input(|i| i.pointer.hover_pos().map(|p| p.y));
                                let is_dragging = self.axis_drag_name.is_some();

                                // Update insertion index from mouse position + stored row tops.
                                if is_dragging {
                                    if let Some(my) = mouse_y {
                                        let n = draft.axis_order.len();
                                        let mut new_insert = n;
                                        for (i, &top) in self.axis_row_tops.iter().enumerate() {
                                            if my < top + 10.0 { // 10 ≈ half of ~20px row height
                                                new_insert = i;
                                                break;
                                            }
                                        }
                                        self.axis_drag_insert = new_insert;
                                    }
                                }

                                ui.separator();
                                ui.label(egui::RichText::new("Axes").small().strong());

                                let n = draft.axis_order.len();
                                let mut new_row_tops: Vec<f32> = Vec::with_capacity(n);

                                for i in 0..n {
                                    let name = draft.axis_order[i].clone();
                                    let is_this_dragged = self.axis_drag_name.as_deref() == Some(&name);
                                    let cur_insert = self.axis_drag_insert;

                                    // Drop indicator line before this row.
                                    if is_dragging && cur_insert == i {
                                        let y = ui.cursor().top();
                                        let xr = ui.available_rect_before_wrap().x_range();
                                        ui.painter().hline(xr, y, egui::Stroke::new(2.0, egui::Color32::from_rgb(80, 140, 230)));
                                    }

                                    new_row_tops.push(ui.cursor().top());

                                    let enabled = axis_enabled_by_name(draft, &name);
                                    let mut new_en = enabled;
                                    let mut drag_started = false;

                                    // Row: drag handle + enable toggle.
                                    // Closure captures only locals — not self or draft.
                                    ui.horizontal(|ui| {
                                        let handle = ui.add(egui::Label::new("⠿").sense(egui::Sense::drag()));
                                        if handle.drag_started() { drag_started = true; }

                                        let col = if is_this_dragged {
                                            egui::Color32::from_gray(80)
                                        } else {
                                            egui::Color32::from_gray(220)
                                        };
                                        ui.checkbox(&mut new_en, egui::RichText::new(&name).color(col));
                                    });

                                    if drag_started {
                                        self.axis_drag_name = Some(name.clone());
                                        self.axis_drag_insert = i;
                                    }
                                    if new_en != enabled {
                                        axis_set_enabled_by_name(draft, &name, new_en);
                                    }
                                }

                                // Drop indicator at end of list.
                                if is_dragging && self.axis_drag_insert >= n {
                                    let y = ui.cursor().top();
                                    let xr = ui.available_rect_before_wrap().x_range();
                                    ui.painter().hline(xr, y, egui::Stroke::new(2.0, egui::Color32::from_rgb(80, 140, 230)));
                                }

                                self.axis_row_tops = new_row_tops;

                                // Apply reorder on mouse release.
                                let released = ui.input(|i| i.pointer.any_released());
                                let is_dragging2 = self.axis_drag_name.is_some();
                                if released && is_dragging2 {
                                    if let Some(dname) = self.axis_drag_name.take() {
                                        if let Some(old_i) = draft.axis_order.iter().position(|n| n == &dname) {
                                            let raw = self.axis_drag_insert;
                                            // Adjust for the gap left by removing old_i.
                                            let insert_i = if raw > old_i { raw.saturating_sub(1) } else { raw };
                                            draft.axis_order.remove(old_i);
                                            let insert_i = insert_i.min(draft.axis_order.len());
                                            draft.axis_order.insert(insert_i, dname);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // Live-apply draft visual settings to self.filter so the
                    // canvas updates immediately while the panel is open.
                    // Live-apply only the settings that the view panel edits through
                    // edit_view_filter.  Search fields (tag_query, name_query, desc_query)
                    // and source_ids are managed by the navbar and must NOT be overwritten
                    // here — they are restored on view switch via self.filter = view.filter.
                    if let Some(draft) = &self.edit_view_filter {
                        self.filter.graph_horizontal    = draft.graph_horizontal;
                        self.filter.time_spacing        = draft.time_spacing.clone();
                        self.filter.source_gap          = draft.source_gap;
                        self.filter.show_time_axis      = draft.show_time_axis;
                        self.filter.time_axis_right     = draft.time_axis_right;
                        self.filter.show_star_axis      = draft.show_star_axis;
                        self.filter.show_price_axis     = draft.show_price_axis;
                        self.filter.show_watchers_axis  = draft.show_watchers_axis;
                        self.filter.show_yt_thumbnails  = draft.show_yt_thumbnails;
                        self.filter.show_events         = draft.show_events;
                        self.filter.show_connections    = draft.show_connections;
                        self.filter.partial_conn_match  = draft.partial_conn_match;
                        self.filter.time_format         = draft.time_format.clone();
                        self.filter.show_source_bar     = draft.show_source_bar;
                        self.filter.compact_source_cols = draft.compact_source_cols;
                        self.filter.axis_order          = draft.axis_order.clone();
                    }

                    if let Some(v) = do_save_view {
                        // Update in-place — no full reload needed for a view filter save.
                        self.store.save_saved_view(&v);
                        if let Some(sv) = self.saved_views.iter_mut().find(|sv| sv.id == v.id) {
                            sv.filter = v.filter;
                        }
                    }
                    if let Some(id) = do_delete_view {
                        if self.active_view_id == Some(id) {
                            self.active_view_id = None;
                            self.edit_view_filter = None;
                        }
                        self.store.delete_saved_view(id);
                        self.reload(); // reload to refresh list; auto-activate first remaining view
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
                        || (ctx.memory(|m| m.focused().is_none())
                            && ctx.input(|i| self.keybinds.delete.matches(i)))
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
            let time = state
                .use_time
                .then(|| {
                    state
                        .date
                        .and_hms_opt(state.hour, state.minute, 0)
                        .map(|ndt| ndt.and_utc())
                })
                .flatten();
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
            self.update_event(id, |ev| {
                ev.info.name = name;
                ev.info.description = desc;
            });
        }
        if let Some(id) = do_save_conn {
            let name = self.edit_name.clone();
            let desc = self.edit_desc.clone();
            let typ = self.edit_conn_type;
            self.update_connection(id, |conn| {
                conn.info.name = name;
                conn.info.description = desc;
                if let Some(t) = typ {
                    conn.connection_type = t;
                }
            });
        }
        if let Some((eid, tag_name)) = do_add_tag_event {
            let tid = self.find_or_create_tag(&tag_name);
            if tid != Uuid::nil() {
                self.update_event(eid, |ev| {
                    ev.info.tags.insert(tid);
                });
            }
        }
        if let Some((cid, tag_name)) = do_add_tag_conn {
            let tid = self.find_or_create_tag(&tag_name);
            if tid != Uuid::nil() {
                self.update_connection(cid, |conn| {
                    conn.info.tags.insert(tid);
                });
            }
        }
        if let Some((eid, sid)) = do_add_source_to_event {
            self.update_event(eid, |ev| {
                ev.sources.insert(sid);
            });
        }
        if let Some(id) = do_delete_event {
            self.delete_event_id(id);
        }
        if let Some(id) = do_delete_conn {
            self.delete_connection_id(id);
        }
        if do_delete_multi {
            self.delete_selected();
        }
    }

    fn show_event_editor(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: Uuid,
        do_save: &mut Option<Uuid>,
        do_delete: &mut Option<Uuid>,
        do_add_tag: &mut Option<(Uuid, String)>,
        do_add_source: &mut Option<(Uuid, Uuid)>,
    ) {
        let e = self.events.iter().find(|e| e.info.id == id).cloned();
        if let Some(e) = e {
            ui.heading(format!("Event: {}", e.info.name));
            ui.separator();
            ui.label("Name:");
            ui.text_edit_singleline(&mut self.edit_name);
            egui::CollapsingHeader::new("📝 Description")
                .default_open(false)
                .show(ui, |ui| {
                    ui.text_edit_multiline(&mut self.edit_desc);
                });
            let no_input_focus = ctx.memory(|m| m.focused().is_none());
            if no_input_focus && ctx.input(|i| self.keybinds.save.matches(i)) {
                *do_save = Some(id);
            }
            if no_input_focus && ctx.input(|i| self.keybinds.delete.matches(i)) {
                *do_delete = Some(id);
            }
            editor_action_buttons(ui, id, do_save, do_delete);
            ui.separator();

            ui.collapsing("📡 Sources", |ui| {
                let src_ids: Vec<Uuid> = e.sources.iter().copied().collect();
                let all_srcs = self.sources.clone();
                for sid in &src_ids {
                    ui.horizontal(|ui| {
                        let sname = all_srcs
                            .iter()
                            .find(|s| s.id == *sid)
                            .map(|s| s.name.as_str())
                            .unwrap_or("?");
                        ui.label(sname);
                        if ui.small_button("-").clicked() {
                            self.update_event(id, |ev| {
                                ev.sources.remove(sid);
                            });
                        }
                    });
                }
                let candidates: Vec<(Uuid, String)> = all_srcs
                    .iter()
                    .filter(|s| !e.sources.contains(&s.id))
                    .map(|s| (s.id, s.name.clone()))
                    .collect();
                if let Some(sid) = pair_picker(
                    ui,
                    &mut self.event_source_search,
                    &mut self.ev_src_cursor,
                    "search sources…",
                    "event_source_picker",
                    80.0,
                    &candidates,
                ) {
                    *do_add_source = Some((id, sid));
                }
            });

            ui.collapsing("⏱ Time", |ui| {
                if let Some(t) = e.time {
                    ui.label(egui::RichText::new(fmt_time(&t)).monospace());
                }
                ui.horizontal(|ui| {
                    ui.add(DatePickerButton::new(&mut self.edit_date).id_salt("ev_date"));
                    ui.add(
                        egui::DragValue::new(&mut self.edit_hour)
                            .range(0u32..=23u32)
                            .suffix("h"),
                    );
                    ui.label(":");
                    ui.add(
                        egui::DragValue::new(&mut self.edit_minute)
                            .range(0u32..=59u32)
                            .suffix("m"),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button("Set time").clicked() {
                        if let Some(ndt) =
                            self.edit_date
                                .and_hms_opt(self.edit_hour, self.edit_minute, 0)
                        {
                            self.update_event(id, |ev| {
                                ev.time = Some(ndt.and_utc());
                            });
                        }
                    }
                    if e.time.is_some() && ui.button("Clear").clicked() {
                        self.update_event(id, |ev| {
                            ev.time = None;
                        });
                    }
                });
            });

            ui.collapsing("🔗 Ordering", |ui| {
                let all_other = sorted_event_choices(&self.events, Some(id));

                ui.label(egui::RichText::new("Comes after:").strong());
                let after_ids: Vec<Uuid> = e.after.iter().copied().collect();
                for aid in &after_ids {
                    ui.horizontal(|ui| {
                        let name = all_other
                            .iter()
                            .find(|(i, _)| i == aid)
                            .map(|(_, n)| n.as_str())
                            .unwrap_or("?");
                        ui.label(name);
                        if ui.small_button("-").clicked() {
                            self.update_event(id, |ev| {
                                ev.after.remove(aid);
                            });
                        }
                    });
                }
                {
                    let candidates: Vec<(Uuid, String)> = all_other
                        .iter()
                        .filter(|(eid, _)| !e.after.contains(eid))
                        .cloned()
                        .collect();
                    if let Some(eid) = pair_picker(
                        ui,
                        &mut self.after_search,
                        &mut self.after_cursor,
                        "search events…",
                        "after_list",
                        80.0,
                        &candidates,
                    ) {
                        self.update_event(id, |ev| {
                            ev.after.insert(eid);
                        });
                    }
                }

                ui.add_space(4.0);
                ui.label(egui::RichText::new("Comes before:").strong());
                let before_ids: Vec<Uuid> = e.before.iter().copied().collect();
                for bid in &before_ids {
                    ui.horizontal(|ui| {
                        let name = all_other
                            .iter()
                            .find(|(i, _)| i == bid)
                            .map(|(_, n)| n.as_str())
                            .unwrap_or("?");
                        ui.label(name);
                        if ui.small_button("-").clicked() {
                            self.update_event(id, |ev| {
                                ev.before.remove(bid);
                            });
                        }
                    });
                }
                {
                    let candidates: Vec<(Uuid, String)> = all_other
                        .iter()
                        .filter(|(eid, _)| !e.before.contains(eid))
                        .cloned()
                        .collect();
                    if let Some(eid) = pair_picker(
                        ui,
                        &mut self.before_search,
                        &mut self.before_cursor,
                        "search events…",
                        "before_list",
                        80.0,
                        &candidates,
                    ) {
                        self.update_event(id, |ev| {
                            ev.before.insert(eid);
                        });
                    }
                }
            });

            ui.collapsing("🏷 Tags", |ui| {
                let all_tags = self.tags.clone();
                let res = tag_editor(
                    ui,
                    &e.info.tags,
                    &all_tags,
                    &mut self.edit_tag_input,
                    &mut self.tag_input_cursor,
                    "tag_suggest_ev",
                );
                if let Some(tid) = res.remove {
                    self.update_event(id, |ev| {
                        ev.info.tags.remove(&tid);
                    });
                }
                if let Some(chosen) = res.add {
                    *do_add_tag = Some((id, chosen));
                }
            });

            ui.separator();
            ui.label(egui::RichText::new("Preview:").weak().small());
            let desc = e.info.description.clone();
            self.show_markdown_with_links(ui, &desc);
        }
    }

    fn show_connection_editor(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        id: Uuid,
        do_save: &mut Option<Uuid>,
        do_delete: &mut Option<Uuid>,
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
                if r.clicked() || (r.has_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    self.edit_conn_type = Some(ct.id);
                }
            }
            egui::CollapsingHeader::new("📝 Description")
                .default_open(false)
                .show(ui, |ui| {
                    ui.text_edit_multiline(&mut self.edit_desc);
                });
            let no_input_focus = ctx.memory(|m| m.focused().is_none());
            if no_input_focus && ctx.input(|i| self.keybinds.save.matches(i)) {
                *do_save = Some(id);
            }
            if no_input_focus && ctx.input(|i| self.keybinds.delete.matches(i)) {
                *do_delete = Some(id);
            }
            editor_action_buttons(ui, id, do_save, do_delete);

            ui.separator();
            ui.label(egui::RichText::new("Events in connection:").strong());
            let all_events = sorted_event_choices(&self.events, None);
            let order: HashMap<Uuid, usize> = all_events
                .iter()
                .enumerate()
                .map(|(i, (id, _))| (*id, i))
                .collect();
            let mut ev_ids: Vec<Uuid> = c.events.iter().copied().collect();
            ev_ids.sort_by_key(|id| order.get(id).copied().unwrap_or(usize::MAX));
            for eid in &ev_ids {
                ui.horizontal(|ui| {
                    let ename = all_events
                        .iter()
                        .find(|(i, _)| i == eid)
                        .map(|(_, n)| n.as_str())
                        .unwrap_or("?");
                    ui.label(ename);
                    if ui.small_button("-").clicked() {
                        self.update_connection(id, |conn| {
                            conn.events.remove(eid);
                        });
                    }
                });
            }
            {
                let candidates: Vec<(Uuid, String)> = all_events
                    .iter()
                    .filter(|(eid, _)| !c.events.contains(eid))
                    .cloned()
                    .collect();
                if let Some(eid) = pair_picker(
                    ui,
                    &mut self.conn_event_search,
                    &mut self.conn_ev_cursor,
                    "search events…",
                    "conn_ev_list",
                    120.0,
                    &candidates,
                ) {
                    self.update_connection(id, |conn| {
                        conn.events.insert(eid);
                    });
                }
            }

            ui.collapsing("🏷 Tags", |ui| {
                let all_tags = self.tags.clone();
                let res = tag_editor(
                    ui,
                    &c.info.tags,
                    &all_tags,
                    &mut self.edit_tag_input,
                    &mut self.tag_input_cursor,
                    "tag_suggest_conn",
                );
                if let Some(tid) = res.remove {
                    self.update_connection(id, |conn| {
                        conn.info.tags.remove(&tid);
                    });
                }
                if let Some(chosen) = res.add {
                    *do_add_tag = Some((id, chosen));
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
            if !self.desc_search_open {
                self.desc_search.clear();
            }
        }

        if self.desc_search_open {
            ui.horizontal(|ui| {
                let te = ui.add(
                    egui::TextEdit::singleline(&mut self.desc_search)
                        .hint_text("search…")
                        .desired_width(160.0),
                );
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
                        ui.colored_label(Color32::RED, "no match");
                    } else {
                        ui.label(format!(
                            "{count} match{}",
                            if count == 1 { "" } else { "es" }
                        ));
                    }
                }
            });
            if !self.desc_search.is_empty() {
                let q = self.desc_search.to_lowercase();
                let snippets: Vec<&str> = desc
                    .lines()
                    .filter(|l| l.to_lowercase().contains(q.as_str()))
                    .collect();
                if !snippets.is_empty() {
                    let avail_w = ui.available_width().max(0.0);
                    ScrollArea::vertical()
                        .max_height(120.0)
                        .id_salt("desc_search_results")
                        .show(ui, |ui| {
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
                        "event" => {
                            if ui.link(&text).clicked() {
                                nav_event = Some(target);
                            }
                        }
                        "tag" => {
                            if ui.link(format!("#{text}")).clicked() {
                                nav_tag = Some(target);
                            }
                        }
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
