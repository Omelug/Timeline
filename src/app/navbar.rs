use super::*;

impl App {
    pub(super) fn navbar(&mut self, ctx: &egui::Context) {
        // Rebuild navbar lists only when data or filter changes — avoids per-frame
        // sort over all events and regex matching against (potentially huge) descriptions.
        if self.data_version != self.navbar_cache_version || self.filter != self.navbar_cache_filter
        {
            let mut indices: Vec<usize> = (0..self.events.len()).collect();
            indices
                .sort_unstable_by(|&a, &b| event_display_order(&self.events[a], &self.events[b]));

            let tag_by_id = crate::filter::tag_by_id(&self.tags);
            self.navbar_cache_events = indices
                .iter()
                .map(|&i| &self.events[i])
                .filter(|e| event_visible(e, &tag_by_id, &self.filter))
                .map(|e| {
                    let mut styled: Vec<&TagDoc> = e
                        .info
                        .tags
                        .iter()
                        .filter_map(|tid| tag_by_id.get(tid).copied())
                        .filter(|t| t.bg_color.is_some() || t.text_color.is_some())
                        .collect();
                    styled.sort_by_key(|t| t.order);
                    let (bg, tc) = styled
                        .last()
                        .map(|t| (t.bg_color, t.text_color))
                        .unwrap_or((None, None));
                    (
                        e.info.id,
                        e.info.name.clone(),
                        e.is_unplaced(),
                        self.conflict_ids.contains(&e.info.id),
                        bg,
                        tc,
                    )
                })
                .collect();

            let visible_ev_ids: HashSet<Uuid> = self
                .navbar_cache_events
                .iter()
                .map(|(id, ..)| *id)
                .collect();

            self.navbar_cache_conns = {
                let filter = &self.filter;
                self.connections
                    .iter()
                    .filter(|c| {
                        if connection_visible(c, &tag_by_id, filter) {
                            return true;
                        }
                        if filter.partial_conn_match && filter.show_connections {
                            return c
                                .events
                                .iter()
                                .filter(|eid| visible_ev_ids.contains(*eid))
                                .count()
                                >= 2;
                        }
                        false
                    })
                    .map(|c| (c.info.id, c.info.name.clone(), c.events.len() < 2))
                    .collect()
            };

            self.navbar_cache_version = self.data_version;
            self.navbar_cache_filter = self.filter.clone();
        }

        // Clone into locals so the SidePanel closure can still mutably borrow self.
        // Tuples of small primitives + Strings — cheap relative to the rebuild we just avoided.
        let all_events = self.navbar_cache_events.clone();
        let all_conns = self.navbar_cache_conns.clone();

        let sources: Vec<(Uuid, String)> = self
            .sources
            .iter()
            .map(|s| (s.id, s.name.clone()))
            .collect();

        let ctrl = ctx.input(|i| i.modifiers.ctrl);
        let shift = ctx.input(|i| i.modifiers.shift);

        SidePanel::left("navbar")
            .default_width(220.0)
            .show(ctx, |ui| {
                // Sync draft when filter.tag_query is changed externally (e.g. tag link clicks)
                if self.filter.tag_query != self.tag_query_draft
                    && self.tag_query_dirty_since.is_none()
                {
                    self.tag_query_draft = self.filter.tag_query.clone();
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.tag_query_draft)
                        .hint_text("tags: colors::(red|blue)")
                        .desired_width(f32::INFINITY),
                );
                if r.changed() {
                    self.tag_query_dirty_since = Some(web_time::Instant::now());
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.filter.tag_query = self.tag_query_draft.clone();
                    self.tag_query_dirty_since = None;
                }
                if self.filter.name_query != self.name_query_draft
                    && self.name_query_dirty_since.is_none()
                {
                    self.name_query_draft = self.filter.name_query.clone();
                }
                let name_r = ui.add(
                    egui::TextEdit::singleline(&mut self.name_query_draft)
                        .hint_text("name…")
                        .desired_width(f32::INFINITY),
                );
                if name_r.changed() {
                    self.name_query_dirty_since = Some(web_time::Instant::now());
                }
                if name_r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.filter.name_query = self.name_query_draft.clone();
                    self.name_query_dirty_since = None;
                }
                // Sync draft when desc_query is changed externally (view switch, etc.)
                if self.filter.desc_query != self.desc_query_draft
                    && self.desc_query_dirty_since.is_none()
                {
                    self.desc_query_draft = self.filter.desc_query.clone();
                }
                let desc_r = ui.add(
                    egui::TextEdit::singleline(&mut self.desc_query_draft)
                        .hint_text("description…")
                        .desired_width(f32::INFINITY),
                );
                if desc_r.changed() {
                    self.desc_query_dirty_since = Some(web_time::Instant::now());
                }
                if desc_r.lost_focus() {
                    self.filter.desc_query = self.desc_query_draft.clone();
                    self.desc_query_dirty_since = None;
                }
                ui.horizontal(|ui| {
                    ui.toggle_value(&mut self.filter.show_events, "Events");
                    ui.toggle_value(&mut self.filter.show_connections, "Conn.");
                    if ui
                        .selectable_label(self.filter.partial_conn_match, "partial")
                        .clicked()
                    {
                        self.filter.partial_conn_match = !self.filter.partial_conn_match;
                    }
                });
                ui.separator();

                // ── Sources ───────────────────────────────────────────────────────
                let all_shown = self.filter.source_ids.is_empty() && !self.all_sources_unchecked;
                ui.horizontal(|ui| {
                    ui.strong("Sources");
                    let mut all = all_shown;
                    if ui.checkbox(&mut all, "").changed() {
                        self.filter.source_ids.clear();
                        self.all_sources_unchecked = !all;
                    }
                });
                let mut toggle: Option<(Uuid, bool)> = None;
                ScrollArea::vertical()
                    .max_height(150.0)
                    .id_salt("sources_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (sid, sname) in &sources {
                            let mut shown = all_shown || self.filter.source_ids.contains(sid);
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut shown, "").changed() {
                                    toggle = Some((*sid, shown));
                                }
                                let is_sel = self.selected_source == Some(*sid);
                                let r = ui.selectable_label(is_sel, sname);
                                if is_sel && self.scroll_to_source == Some(*sid) {
                                    r.scroll_to_me(Some(egui::Align::Center));
                                }
                                if r.clicked() {
                                    self.selected_source = Some(*sid);
                                    self.selected = None;
                                    self.add_event = None;
                                    self.add_conn = None;
                                    self.add_source = None;
                                    self.show_views = false;
                                }
                            });
                        }
                    });
                self.scroll_to_source = None;
                if let Some((sid, shown)) = toggle {
                    self.set_source_shown(sid, shown);
                }
                ui.separator();

                // ── Events ────────────────────────────────────────────────────────
                let half = (ui.available_height() / 2.0).max(60.0);

                ui.horizontal(|ui| {
                    ui.strong("Events");
                    if ui.small_button("+").clicked() {
                        self.add_event = Some(AddEvent::default());
                        self.add_conn = None;
                        self.add_source = None;
                        self.selected = None;
                        self.selected_source = None;
                        self.show_views = false;
                        self.request_name_focus = true;
                    }
                });

                let row_h =
                    ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
                let mut do_select_ev: Option<(bool, bool, usize)> = None; // (ctrl, shift, idx)

                ScrollArea::vertical()
                    .max_height(half - 24.0)
                    .id_salt("events_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, all_events.len(), |ui, range| {
                        for idx in range {
                            let (id, name, is_unplaced, is_conflict, bg, tc) = &all_events[idx];
                            let prefix = if *is_unplaced { "○ " } else { "● " };
                            let mut rich = egui::RichText::new(format!("{prefix}{name}"));
                            if *is_conflict {
                                rich = rich
                                    .background_color(Color32::from_rgb(180, 40, 40))
                                    .color(Color32::WHITE);
                            } else {
                                if let Some(c) = bg {
                                    rich =
                                        rich.background_color(Color32::from_rgb(c[0], c[1], c[2]));
                                }
                                if let Some(c) = tc {
                                    rich = rich.color(Color32::from_rgb(c[0], c[1], c[2]));
                                }
                            }
                            let sel = self.selected == Some(Selected::Event(*id))
                                || self.extra_selected.contains(&Selected::Event(*id));
                            let r = ui.selectable_label(sel, rich);
                            let activated = r.clicked()
                                || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            if activated {
                                do_select_ev = Some((ctrl, shift, idx));
                            }
                        }
                    });

                if let Some((is_ctrl, is_shift, idx)) = do_select_ev {
                    let id = all_events[idx].0;
                    self.selected_source = None;
                    if is_ctrl {
                        self.toggle_multi_select(Selected::Event(id));
                    } else if is_shift {
                        let anchor = self.selected.as_ref().and_then(|s| match s {
                            Selected::Event(aid) => {
                                all_events.iter().position(|(eid, ..)| eid == aid)
                            }
                            _ => None,
                        });
                        if let Some(ap) = anchor {
                            let range = if idx <= ap { idx..=ap } else { ap..=idx };
                            self.extra_selected.clear();
                            for j in range {
                                let s = Selected::Event(all_events[j].0);
                                if Some(&s) != self.selected.as_ref() {
                                    self.extra_selected.insert(s);
                                }
                            }
                        } else {
                            self.selected = Some(Selected::Event(id));
                            self.extra_selected.clear();
                        }
                    } else {
                        self.selected = Some(Selected::Event(id));
                        self.extra_selected.clear();
                        self.add_event = None;
                        self.add_conn = None;
                        self.add_source = None;
                        self.show_views = false;
                    }
                }

                ui.add_space(4.0);

                // ── Connections ───────────────────────────────────────────────────
                let half2 = (ui.available_height() / 2.0).max(60.0);

                ui.horizontal(|ui| {
                    ui.strong("Connections");
                    if ui.small_button("+").clicked() {
                        self.add_conn =
                            Some(AddConnection::new(self.conn_types.first().map(|t| t.id)));
                        self.add_event = None;
                        self.add_source = None;
                        self.selected = None;
                        self.selected_source = None;
                        self.show_views = false;
                        self.request_name_focus = true;
                    }
                });

                let mut do_select_conn: Option<(bool, bool, usize)> = None;

                ScrollArea::vertical()
                    .max_height(half2 - 24.0)
                    .id_salt("conns_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, all_conns.len(), |ui, range| {
                        for idx in range {
                            let (id, name, is_sparse) = &all_conns[idx];
                            let prefix = if *is_sparse { "⋯ " } else { "↔ " };
                            let sel = self.selected == Some(Selected::Connection(*id))
                                || self.extra_selected.contains(&Selected::Connection(*id));
                            let r = ui.selectable_label(sel, format!("{prefix}{name}"));
                            let activated = r.clicked()
                                || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                            if activated {
                                do_select_conn = Some((ctrl, shift, idx));
                            }
                        }
                    });

                if let Some((is_ctrl, is_shift, idx)) = do_select_conn {
                    let id = all_conns[idx].0;
                    self.selected_source = None;
                    if is_ctrl {
                        self.toggle_multi_select(Selected::Connection(id));
                    } else if is_shift {
                        let anchor = self.selected.as_ref().and_then(|s| match s {
                            Selected::Connection(aid) => {
                                all_conns.iter().position(|(cid, ..)| cid == aid)
                            }
                            _ => None,
                        });
                        if let Some(ap) = anchor {
                            let range = if idx <= ap { idx..=ap } else { ap..=idx };
                            self.extra_selected.clear();
                            for j in range {
                                let s = Selected::Connection(all_conns[j].0);
                                if Some(&s) != self.selected.as_ref() {
                                    self.extra_selected.insert(s);
                                }
                            }
                        } else {
                            self.selected = Some(Selected::Connection(id));
                            self.extra_selected.clear();
                        }
                    } else {
                        self.selected = Some(Selected::Connection(id));
                        self.extra_selected.clear();
                        self.add_event = None;
                        self.add_conn = None;
                        self.add_source = None;
                        self.show_views = false;
                    }
                }

                // ── Arrow-key navigation ──────────────────────────────────────────
                if !ctx.memory(|m| m.focused().is_some()) {
                    let down = ctx.input(|i| i.key_pressed(egui::Key::ArrowDown));
                    let up = ctx.input(|i| i.key_pressed(egui::Key::ArrowUp));
                    let space = ctx.input(|i| i.key_pressed(egui::Key::Space));
                    if ctx.input(|i| i.key_pressed(egui::Key::Z)) {
                        self.filter.source_ids.clear();
                        self.all_sources_unchecked = false;
                    }
                    if self.selected.is_none() && self.selected_source.is_some() {
                        // Source list owns Space (toggle visibility) and ↑/↓ while a
                        // source is selected, so arrows never fall through to Events.
                        if down || up {
                            if let Some(cur) = self.selected_source {
                                if let Some(pos) = sources.iter().position(|(sid, _)| *sid == cur) {
                                    let next = if down {
                                        (pos + 1).min(sources.len().saturating_sub(1))
                                    } else {
                                        pos.saturating_sub(1)
                                    };
                                    if next != pos {
                                        let next_id = sources[next].0;
                                        self.selected_source = Some(next_id);
                                        self.last_selected_source = None;
                                        self.scroll_to_source = Some(next_id);
                                        self.selected = None;
                                        self.extra_selected.clear();
                                        self.add_event = None;
                                        self.add_conn = None;
                                        self.add_source = None;
                                        self.show_views = false;
                                    }
                                }
                            }
                        }
                        if space {
                            if let Some(sid) = self.selected_source {
                                let all_shown = self.filter.source_ids.is_empty()
                                    && !self.all_sources_unchecked;
                                let shown = all_shown || self.filter.source_ids.contains(&sid);
                                self.set_source_shown(sid, !shown);
                            }
                        }
                    } else if down || up {
                        self.selected_source = None;
                        match self.selected.clone() {
                            Some(Selected::Event(id)) => {
                                if let Some(pos) =
                                    all_events.iter().position(|(eid, ..)| *eid == id)
                                {
                                    let next = if down {
                                        (pos + 1).min(all_events.len().saturating_sub(1))
                                    } else {
                                        pos.saturating_sub(1)
                                    };
                                    if next != pos {
                                        let next_id = all_events[next].0;
                                        self.selected = Some(Selected::Event(next_id));
                                        self.scroll_to_event = Some(next_id);
                                        self.last_selected = None;
                                    }
                                }
                            }
                            Some(Selected::Connection(id)) => {
                                if let Some(pos) = all_conns.iter().position(|(cid, ..)| *cid == id)
                                {
                                    let next = if down {
                                        (pos + 1).min(all_conns.len().saturating_sub(1))
                                    } else {
                                        pos.saturating_sub(1)
                                    };
                                    if next != pos {
                                        self.selected =
                                            Some(Selected::Connection(all_conns[next].0));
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
    }

    fn set_source_shown(&mut self, sid: Uuid, shown: bool) {
        let all_shown = self.filter.source_ids.is_empty() && !self.all_sources_unchecked;
        if shown {
            self.all_sources_unchecked = false;
            self.filter.source_ids.insert(sid);
            if self
                .sources
                .iter()
                .all(|s| self.filter.source_ids.contains(&s.id))
            {
                self.filter.source_ids.clear();
            }
        } else if all_shown {
            self.filter.source_ids = self
                .sources
                .iter()
                .filter(|s| s.id != sid)
                .map(|s| s.id)
                .collect();
            self.all_sources_unchecked = self.filter.source_ids.is_empty();
        } else {
            self.filter.source_ids.remove(&sid);
            self.all_sources_unchecked = self.filter.source_ids.is_empty();
        }

        // After toggling, keep the selected event visible or clear a stale selection.
        if let Some(Selected::Event(ev_id)) = self.selected {
            let still_visible = self
                .events
                .iter()
                .find(|e| e.info.id == ev_id)
                .is_some_and(|e| {
                    !self.all_sources_unchecked
                        && (self.filter.source_ids.is_empty()
                            || !e.sources.is_disjoint(&self.filter.source_ids))
                });
            if still_visible {
                self.scroll_to_event = Some(ev_id);
            } else {
                self.selected = None;
                self.extra_selected.clear();
            }
        }
    }
}
