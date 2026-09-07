use std::collections::{HashMap, HashSet};
use super::*;

impl App {
    pub(super) fn timeline_panel(&mut self, ctx: &egui::Context) {
        CentralPanel::default().show(ctx, |ui| {
            if self.all_sources_unchecked {
                ui.centered_and_justified(|ui| {
                    ui.label("Select sources to show timeline");
                });
            } else {
                ScrollArea::both().show(ui, |ui| {
                    self.paint_timeline(ui);
                });
            }
        });
    }

    pub(super) fn paint_timeline(&mut self, ui: &mut egui::Ui) {
        let horiz = self.filter.graph_horizontal;

        // ── Rebuild cache only when data or filter changed ────────────────────
        if self.data_version != self.timeline_cache_version
            || self.filter != self.timeline_cache_filter
        {
            let mut sorted: Vec<&EventDoc> = self.events.iter()
                .filter(|e| event_visible(e, &self.tags, &self.filter))
                .collect();
            sorted.sort_by(|a, b| match (a.time, b.time) {
                (Some(ta), Some(tb)) => tb.cmp(&ta),
                (Some(_), None)      => std::cmp::Ordering::Less,
                (None, Some(_))      => std::cmp::Ordering::Greater,
                (None, None)         => a.info.name.cmp(&b.info.name),
            });
            self.timeline_cache_ids = sorted.iter().map(|e| e.info.id).collect();

            self.timeline_cache_event_row = self.timeline_cache_ids.iter()
                .enumerate().map(|(i, &id)| (id, i)).collect();

            // src_lane_map: preserve self.sources iteration order for slot indices
            self.timeline_cache_src_lane_map = {
                let it = self.sources.iter()
                    .filter(|s| self.filter.source_ids.is_empty() && !self.all_sources_unchecked
                        || self.filter.source_ids.contains(&s.id));
                it.enumerate().map(|(i, s)| (s.id, i)).collect()
            };

            let visible_event_ids: HashSet<Uuid> = self.timeline_cache_ids.iter().copied().collect();
            let event_row = &self.timeline_cache_event_row;

            // src_rows: source_id → sorted row indices — inverted build is O(N), not O(N²)
            let mut src_to_rows: HashMap<Uuid, Vec<usize>> = HashMap::new();
            for ev in &self.events {
                if let Some(&row) = event_row.get(&ev.info.id) {
                    for &sid in &ev.sources {
                        src_to_rows.entry(sid).or_default().push(row);
                    }
                }
            }
            for rows in src_to_rows.values_mut() { rows.sort_unstable(); }
            self.timeline_cache_src_rows = self.sources.iter()
                .map(|s| (s.id, src_to_rows.remove(&s.id).unwrap_or_default()))
                .collect();

            let tags = &self.tags;
            let filter = &self.filter;
            self.timeline_cache_conn_ids = self.connections.iter()
                .filter(|c| c.events.len() >= 2)
                .filter(|c| {
                    if connection_visible(c, tags, filter) { return true; }
                    if filter.partial_conn_match && filter.show_connections {
                        return c.events.iter().filter(|eid| visible_event_ids.contains(*eid)).count() >= 2;
                    }
                    false
                })
                .map(|c| c.info.id)
                .collect();

            // conn_rows: conn_id → sorted row indices
            self.timeline_cache_conn_rows = self.connections.iter()
                .filter(|c| self.timeline_cache_conn_ids.contains(&c.info.id))
                .map(|c| {
                    let mut rows: Vec<usize> = c.events.iter()
                        .filter_map(|eid| event_row.get(eid)).copied().collect();
                    rows.sort_unstable();
                    (c.info.id, rows)
                }).collect();

            self.timeline_cache_version = self.data_version;
            self.timeline_cache_filter  = self.filter.clone();
        }

        // ── Per-frame: build reference structures from cache ──────────────────
        // event_by_id and conn_by_id are cheap (single allocation each, no filtering)
        let event_by_id: HashMap<Uuid, &EventDoc> =
            self.events.iter().map(|e| (e.info.id, e)).collect();
        let timeline_events: Vec<&EventDoc> = self.timeline_cache_ids.iter()
            .filter_map(|id| event_by_id.get(id).copied())
            .collect();
        let visible_sources: Vec<&SourceDoc> = self.sources.iter()
            .filter(|s| self.timeline_cache_src_lane_map.contains_key(&s.id))
            .collect();
        let conn_by_id: HashMap<Uuid, &ConnectionDoc> =
            self.connections.iter().map(|c| (c.info.id, c)).collect();
        let visible_conns: Vec<&ConnectionDoc> = self.timeline_cache_conn_ids.iter()
            .filter_map(|id| conn_by_id.get(id).copied())
            .collect();

        // ── Layout constants ──────────────────────────────────────────────────
        let num_src        = visible_sources.len();
        let orphan_slot    = num_src;
        let num_conn_slots = visible_conns.len();
        let num_slots      = num_src + 1 + num_conn_slots;

        let src_color = |i: usize| LANE_COLORS[i % LANE_COLORS.len()];

        let slot_gap  = 20.0_f32;
        let step      = 34.0_f32;
        let node_r    = 7.0_f32;
        let pad       = 10.0_f32;
        let header    = if num_src > 0 || num_conn_slots > 0 { 80.0_f32 } else { 20.0_f32 };
        let label_gap = 8.0_f32;

        let n_events = timeline_events.len();

        let (canvas_w, canvas_h) = if horiz {
            let w = pad + header + n_events as f32 * step + 200.0;
            let h = pad + num_slots as f32 * slot_gap + 200.0;
            (w.max(ui.available_width()), h.max(120.0))
        } else {
            let w = pad + num_slots as f32 * slot_gap + 400.0;
            let h = pad + header + n_events as f32 * step + 40.0;
            (w.max(ui.available_width()), h.max(120.0))
        };

        let (response, painter) =
            ui.allocate_painter(egui::vec2(canvas_w, canvas_h), egui::Sense::click());
        let origin = response.rect.min;
        let clicked  = response.clicked();
        let ctrl_held = clicked && ui.input(|i| i.modifiers.ctrl);
        let click    = response.interact_pointer_pos().filter(|_| clicked);
        let clip     = ui.clip_rect();

        let slot_center = |slot: usize| -> f32 {
            origin.x + pad + slot as f32 * slot_gap + node_r
        };
        let row_center = |row: usize| -> f32 {
            origin.y + header + row as f32 * step
        };
        let pt = |slot: usize, row: usize| -> egui::Pos2 {
            if horiz {
                egui::pos2(origin.x + header + row as f32 * step,
                           origin.y + pad + slot as f32 * slot_gap + node_r)
            } else {
                egui::pos2(slot_center(slot), row_center(row))
            }
        };

        // Deferred mutations — borrows of self.timeline_cache_* are read-only;
        // we collect selection changes and apply them after the drawing scope.
        let mut do_select: Option<(bool, Selected)> = None;
        let mut do_scroll_rect: Option<egui::Rect> = None;

        { // ── drawing scope: read-only borrows of cache ─────────────────────
            let event_row    = &self.timeline_cache_event_row;
            let src_lane_map = &self.timeline_cache_src_lane_map;
            let src_rows     = &self.timeline_cache_src_rows;
            let conn_rows    = &self.timeline_cache_conn_rows;
            let conflict_ids = &self.conflict_ids;

            // ── Visible row range (virtualize event loop) ─────────────────────
            let (row_min, row_max) = if n_events == 0 { (0, 0) } else {
                let (lo, hi) = if horiz {
                    (clip.left() - origin.x - header, clip.right() - origin.x - header)
                } else {
                    (clip.top() - origin.y - header, clip.bottom() - origin.y - header)
                };
                let r0 = ((lo / step - 2.0) as usize).min(n_events - 1);
                let r1 = ((hi / step + 2.0).max(0.0) as usize).min(n_events - 1);
                (r0, r1)
            };

            // ── Source lane headers ───────────────────────────────────────────
            for (i, src) in visible_sources.iter().enumerate() {
                let color = src_color(i);
                draw_slot_label(&painter, horiz, origin, header, pad, slot_gap, node_r,
                    i, src.name.clone(), color);
            }

            // ── Source lane lines (cached rows, no per-frame event scan) ──────
            for (si, src) in visible_sources.iter().enumerate() {
                let color = src_color(si);
                let rows = match src_rows.get(&src.id) { Some(r) => r, None => continue };
                for w in rows.windows(2) {
                    painter.line_segment([pt(si, w[0]), pt(si, w[1])],
                        egui::Stroke::new(2.0, color));
                }
                if rows.len() >= 2 {
                    painter.line_segment(
                        [pt(si, *rows.first().unwrap()), pt(si, *rows.last().unwrap())],
                        egui::Stroke::new(1.0, color.linear_multiply(0.25)),
                    );
                }
            }

            // ── Orphan lane line ──────────────────────────────────────────────
            {
                let rows: Vec<usize> = timeline_events.iter().enumerate()
                    .filter(|(_, e)| !e.sources.iter().any(|sid| src_lane_map.contains_key(sid)))
                    .map(|(r, _)| r).collect();
                if rows.len() >= 2 {
                    painter.line_segment(
                        [pt(orphan_slot, *rows.first().unwrap()), pt(orphan_slot, *rows.last().unwrap())],
                        egui::Stroke::new(1.5, Color32::from_gray(80)),
                    );
                }
            }

            // ── DAG edges ─────────────────────────────────────────────────────
            for ev in &timeline_events {
                let row_a = match event_row.get(&ev.info.id) { Some(&r) => r, None => continue };
                let slot_a = primary_slot(ev, src_lane_map, orphan_slot);
                for &pred_id in &ev.after {
                    let row_b = match event_row.get(&pred_id) { Some(&r) => r, None => continue };
                    let pred  = match event_by_id.get(&pred_id) { Some(e) => e, None => continue };
                    let slot_b = primary_slot(pred, src_lane_map, orphan_slot);
                    if slot_a == slot_b { continue; }
                    let p0 = pt(slot_b, row_b);
                    let p1 = pt(slot_a, row_a);
                    let ctrl_off = if horiz { egui::vec2((p1.x - p0.x) * 0.5, 0.0) }
                                   else     { egui::vec2(0.0, (p1.y - p0.y) * 0.5) };
                    painter.add(egui::Shape::CubicBezier(egui::epaint::CubicBezierShape {
                        points: [p0, p0 + ctrl_off, p1 - ctrl_off, p1],
                        closed: false,
                        fill: Color32::TRANSPARENT,
                        stroke: egui::epaint::PathStroke::new(1.0,
                            Color32::from_rgba_unmultiplied(150, 150, 150, 100)),
                    }));
                }
            }

            // ── Connection lanes ──────────────────────────────────────────────
            let conn_slot = |li: usize| orphan_slot + 1 + li;

            for (li, conn) in visible_conns.iter().enumerate() {
                let ct_color = self.conn_types.iter()
                    .find(|ct| ct.id == conn.connection_type)
                    .map(|ct| Color32::from_rgb(ct.color[0], ct.color[1], ct.color[2]))
                    .unwrap_or(LANE_COLORS[li % LANE_COLORS.len()]);
                let cs = conn_slot(li);

                draw_slot_label(&painter, horiz, origin, header, pad, slot_gap, node_r,
                    cs, conn.info.name.clone(), ct_color);
                let hdr_rect = if horiz {
                    egui::Rect::from_min_size(
                        egui::pos2(origin.x, origin.y + pad + cs as f32 * slot_gap),
                        egui::vec2(header - 2.0, slot_gap),
                    )
                } else {
                    egui::Rect::from_min_size(
                        egui::pos2(slot_center(cs) - node_r, origin.y),
                        egui::vec2(slot_gap, header - 2.0),
                    )
                };
                let conn_id = conn.info.id;
                let is_sel_conn = self.selected == Some(Selected::Connection(conn_id))
                    || self.extra_selected.contains(&Selected::Connection(conn_id));
                if is_sel_conn { painter.rect_filled(hdr_rect, 2.0, ct_color.linear_multiply(0.25)); }

                if let Some(pos) = click {
                    if hdr_rect.contains(pos) {
                        do_select = Some((ctrl_held, Selected::Connection(conn_id)));
                    }
                }

                let empty = vec![];
                let rows = conn_rows.get(&conn.info.id).unwrap_or(&empty);
                if rows.len() >= 2 {
                    painter.line_segment(
                        [pt(cs, *rows.first().unwrap()), pt(cs, *rows.last().unwrap())],
                        egui::Stroke::new(2.0, ct_color),
                    );
                }
                for &r in rows.iter() {
                    let cp = pt(cs, r);
                    painter.circle_filled(cp, node_r * 0.55, ct_color);
                    let ev_id = conn.events.iter()
                        .find(|eid| event_row.get(*eid).copied() == Some(r));
                    if let Some(&eid) = ev_id {
                        if let Some(ev) = event_by_id.get(&eid) {
                            let slot = primary_slot(ev, src_lane_map, orphan_slot);
                            let ep = pt(slot, r);
                            let (p_a, p_b) = if horiz {
                                (egui::pos2(ep.x, ep.y + node_r), egui::pos2(cp.x, cp.y - node_r * 0.55))
                            } else {
                                (egui::pos2(ep.x + node_r, ep.y), egui::pos2(cp.x - node_r * 0.55, cp.y))
                            };
                            painter.line_segment([p_a, p_b],
                                egui::Stroke::new(0.5, ct_color.linear_multiply(0.4)));
                        }
                    }
                }
            }

            // ── Text separator ────────────────────────────────────────────────
            let text_anchor = if horiz {
                origin.y + pad + num_slots as f32 * slot_gap + label_gap
            } else {
                origin.x + pad + num_slots as f32 * slot_gap + label_gap
            };
            if n_events > 0 {
                let span = n_events as f32 * step;
                let (p0, p1) = if horiz {
                    (egui::pos2(origin.x + header, text_anchor - 3.0),
                     egui::pos2(origin.x + header + span, text_anchor - 3.0))
                } else {
                    (egui::pos2(text_anchor - 3.0, origin.y + header),
                     egui::pos2(text_anchor - 3.0, origin.y + header + span))
                };
                painter.line_segment([p0, p1], egui::Stroke::new(0.5, Color32::from_gray(50)));
            }

            // ── Event nodes + labels (only visible rows) ──────────────────────
            for row in row_min..=row_max {
                let ev = match timeline_events.get(row) { Some(e) => e, None => break };
                let is_conflict = conflict_ids.contains(&ev.info.id);
                let ev_id = ev.info.id;

                if let Some(pos) = click {
                    let primary_sl = primary_slot(ev, src_lane_map, orphan_slot);
                    let node_pos = pt(primary_sl, row);
                    if (pos - node_pos).length() < node_r + 6.0 {
                        do_select = Some((ctrl_held, Selected::Event(ev_id)));
                    }
                }

                let is_dim = ev.is_unplaced() && ev.time.is_none() && !is_conflict;
                let is_sel = self.selected == Some(Selected::Event(ev_id))
                    || self.extra_selected.contains(&Selected::Event(ev_id));

                let mut ev_slots: Vec<usize> = ev.sources.iter()
                    .filter_map(|sid| src_lane_map.get(sid)).copied().collect();
                ev_slots.sort_unstable();
                ev_slots.dedup();

                let (primary_sl, primary_color) = if let Some(&sl) = ev_slots.first() {
                    let base = src_color(sl);
                    (sl, if is_dim { base.linear_multiply(0.4) } else { base })
                } else {
                    let c = if is_dim { Color32::from_gray(60) } else { Color32::from_gray(160) };
                    (orphan_slot, c)
                };

                let node_pos = pt(primary_sl, row);

                if ev_slots.len() >= 2 {
                    let p_first = pt(*ev_slots.first().unwrap(), row);
                    let p_last  = pt(*ev_slots.last().unwrap(), row);
                    painter.line_segment([p_first, p_last],
                        egui::Stroke::new(2.0, Color32::from_gray(180)));
                    for &sl in ev_slots.iter().skip(1) {
                        let base = src_color(sl);
                        let c = if is_dim { base.linear_multiply(0.4) } else { base };
                        painter.circle_filled(pt(sl, row), node_r * 0.65, c);
                    }
                }

                let fill = if is_sel           { Color32::WHITE }
                           else if is_conflict { Color32::from_rgb(180, 40, 40) }
                           else                { primary_color };
                painter.circle_filled(node_pos, node_r, fill);
                if is_sel {
                    painter.circle_stroke(node_pos, node_r + 2.0,
                        egui::Stroke::new(2.0, Color32::LIGHT_BLUE));
                }

                let text_color = if is_dim { Color32::from_gray(120) } else { Color32::WHITE };
                let galley = painter.ctx().fonts(|f| f.layout_no_wrap(
                    ev.info.name.clone(), FontId::proportional(14.0), text_color,
                ));
                let text_size = galley.size();
                let (label_pos, label_angle) = if horiz {
                    (egui::pos2(node_pos.x - text_size.y / 2.0, text_anchor), std::f32::consts::FRAC_PI_2)
                } else {
                    (egui::pos2(text_anchor, node_pos.y - 7.0), 0.0)
                };
                let mut ts = egui::epaint::TextShape::new(label_pos, galley, text_color);
                ts.angle = label_angle;
                painter.add(ts);

                // Click on label
                if let Some(pos) = click {
                    let label_rect = if horiz {
                        egui::Rect::from_min_size(
                            egui::pos2(node_pos.x - text_size.y / 2.0, text_anchor),
                            egui::vec2(text_size.y, text_size.x),
                        )
                    } else {
                        egui::Rect::from_min_size(label_pos, text_size)
                    };
                    if label_rect.contains(pos) {
                        do_select = Some((ctrl_held, Selected::Event(ev_id)));
                    }
                }

                if self.scroll_to_event == Some(ev_id) {
                    do_scroll_rect = Some(egui::Rect::from_center_size(node_pos, egui::vec2(200.0, step)));
                }
            }
        } // ── end drawing scope — cache borrows released ────────────────────

        // ── Apply deferred mutations ──────────────────────────────────────────
        if let Some((ctrl, sel)) = do_select {
            if ctrl {
                toggle_multi((&mut self.selected, &mut self.extra_selected), sel);
            } else {
                self.selected = Some(sel);
                self.extra_selected.clear();
                self.add_event = None;
                self.add_conn = None;
            }
        }
        if let Some(rect) = do_scroll_rect {
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
            self.scroll_to_event = None;
        }
    }
}

fn primary_slot(ev: &EventDoc, src_lane_map: &HashMap<Uuid, usize>, orphan_slot: usize) -> usize {
    ev.sources.iter()
        .filter_map(|sid| src_lane_map.get(sid))
        .copied().min()
        .unwrap_or(orphan_slot)
}

fn draw_slot_label(
    painter: &egui::Painter, horiz: bool, origin: egui::Pos2,
    header: f32, pad: f32, slot_gap: f32, node_r: f32,
    slot: usize, text: String, color: Color32,
) {
    let galley = painter.ctx().fonts(|f| f.layout_no_wrap(
        text, FontId::proportional(10.0), color,
    ));
    let slot_px = origin.x + pad + slot as f32 * slot_gap + node_r;
    let (pos, angle) = if horiz {
        (egui::pos2(origin.x + header - 4.0, origin.y + pad + slot as f32 * slot_gap + node_r), 0.0)
    } else {
        let (tw, th) = (galley.size().x, galley.size().y);
        (egui::pos2(slot_px - th / 2.0, origin.y + header / 2.0 + tw / 2.0), -std::f32::consts::FRAC_PI_2)
    };
    let mut ts = egui::epaint::TextShape::new(pos, galley, color);
    ts.angle = angle;
    painter.add(ts);
}
