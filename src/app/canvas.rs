use std::collections::{HashMap, HashSet};
use super::*;
use super::graph_layout;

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

        if self.data_version != self.timeline_cache_version
            || self.filter != self.timeline_cache_filter
        {
            self.rebuild_timeline_cache();
        }

        self.draw_timeline(ui, horiz);
    }

    fn rebuild_timeline_cache(&mut self) {
        // ── 1. Sort visible events ────────────────────────────────────────────
        let mut sorted: Vec<&EventDoc> = self.events.iter()
            .filter(|e| e.time.is_some() && event_visible(e, &self.tags, &self.filter))
            .collect();
        sorted.sort_unstable_by(|a, b| match (a.time, b.time) {
            (Some(ta), Some(tb)) => tb.cmp(&ta),
            (Some(_), None)      => std::cmp::Ordering::Less,
            (None, Some(_))      => std::cmp::Ordering::Greater,
            (None, None)         => a.info.name.cmp(&b.info.name),
        });
        self.timeline_cache_ids = sorted.iter().map(|e| e.info.id).collect();
        self.timeline_cache_event_row = self.timeline_cache_ids.iter()
            .enumerate().map(|(i, &id)| (id, i)).collect();

        // ── 2. Determine visible source set ───────────────────────────────────
        let visible_src_ids: Vec<Uuid> = self.sources.iter()
            .filter(|s| self.filter.source_ids.is_empty() && !self.all_sources_unchecked
                || self.filter.source_ids.contains(&s.id))
            .map(|s| s.id)
            .collect();
        let visible_src_set: HashSet<Uuid> = visible_src_ids.iter().copied().collect();

        // ── 3. Build src_rows (inverted: O(N)) and orphan_rows ───────────────
        // Scan events once; route each event to its visible sources or orphan bucket.
        let mut src_to_rows: HashMap<Uuid, Vec<usize>> = HashMap::new();
        let mut orphan_rows: Vec<usize> = Vec::new();
        for ev in &self.events {
            let row = match self.timeline_cache_event_row.get(&ev.info.id) {
                Some(&r) => r,
                None => continue,
            };
            let has_visible = ev.sources.iter().any(|sid| visible_src_set.contains(sid));
            if has_visible {
                for sid in ev.sources.iter().filter(|sid| visible_src_set.contains(*sid)) {
                    src_to_rows.entry(*sid).or_default().push(row);
                }
            } else {
                orphan_rows.push(row);
            }
        }
        for rows in src_to_rows.values_mut() { rows.sort_unstable(); }
        orphan_rows.sort_unstable();

        // ── 4. Visible connections + conn_rows ────────────────────────────────
        let visible_event_ids: HashSet<Uuid> = self.timeline_cache_ids.iter().copied().collect();
        let tags   = &self.tags;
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

        let conn_id_set: HashSet<Uuid> = self.timeline_cache_conn_ids.iter().copied().collect();
        let conn_rows_new: HashMap<Uuid, Vec<usize>> = self.connections.iter()
            .filter(|c| conn_id_set.contains(&c.info.id))
            .map(|c| {
                let mut rows: Vec<usize> = c.events.iter()
                    .filter_map(|eid| self.timeline_cache_event_row.get(eid)).copied().collect();
                rows.sort_unstable();
                (c.info.id, rows)
            }).collect();
        self.timeline_cache_conn_rows = conn_rows_new;

        // ── 5. Compact column assignment (git-tree style) ─────────────────────
        let src_input: Vec<(Uuid, Vec<usize>)> = visible_src_ids.iter()
            .map(|&id| (id, src_to_rows.remove(&id).unwrap_or_default()))
            .collect();
        let conn_input: Vec<(Uuid, Vec<usize>)> = self.timeline_cache_conn_ids.iter()
            .filter_map(|id| self.timeline_cache_conn_rows.get(id).map(|r| (*id, r.clone())))
            .collect();

        let asgn = graph_layout::assign_cols(&src_input, &orphan_rows, &conn_input);
        self.timeline_cache_src_lane_map = asgn.src_cols;
        self.timeline_cache_conn_col_map = asgn.conn_cols;
        self.timeline_cache_orphan_col   = asgn.orphan_col.unwrap_or(0);
        self.timeline_cache_total_cols   = asgn.total_cols;
        self.timeline_cache_orphan_rows  = orphan_rows;
        self.timeline_cache_src_rows     = src_input.into_iter().collect();

        self.timeline_cache_version = self.data_version;
        self.timeline_cache_filter  = self.filter.clone();
    }

    fn draw_timeline(&mut self, ui: &mut egui::Ui, horiz: bool) {
        // ── Per-frame reference structures ────────────────────────────────────
        let event_by_id: HashMap<Uuid, &EventDoc> =
            self.events.iter().map(|e| (e.info.id, e)).collect();
        let timeline_events: Vec<&EventDoc> = self.timeline_cache_ids.iter()
            .filter_map(|id| event_by_id.get(id).copied())
            .collect();
        let visible_sources: Vec<&SourceDoc> = self.sources.iter()
            .filter(|s| self.timeline_cache_src_lane_map.contains_key(&s.id))
            .collect();
        // Stable per-source color (based on source order, not column)
        let src_color_map: HashMap<Uuid, Color32> = visible_sources.iter().enumerate()
            .map(|(i, s)| (s.id, LANE_COLORS[i % LANE_COLORS.len()]))
            .collect();
        let conn_by_id: HashMap<Uuid, &ConnectionDoc> =
            self.connections.iter().map(|c| (c.info.id, c)).collect();
        let visible_conns: Vec<&ConnectionDoc> = self.timeline_cache_conn_ids.iter()
            .filter_map(|id| conn_by_id.get(id).copied())
            .collect();

        // ── Layout constants ──────────────────────────────────────────────────
        let num_slots  = self.timeline_cache_total_cols;
        let has_lanes  = !visible_sources.is_empty() || !visible_conns.is_empty();
        let orphan_col = self.timeline_cache_orphan_col;

        let slot_gap  = 20.0_f32;
        let step      = 34.0_f32;
        let node_r    = 7.0_f32;
        let pad       = 10.0_f32;
        let header    = if has_lanes { 80.0_f32 } else { 20.0_f32 };
        let label_gap = 8.0_f32;
        let n_events  = timeline_events.len();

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
        let origin    = response.rect.min;
        let clicked   = response.clicked();
        let ctrl_held = clicked && ui.input(|i| i.modifiers.ctrl);
        let click     = response.interact_pointer_pos().filter(|_| clicked);
        let clip      = ui.clip_rect();

        let slot_center = |slot: usize| -> f32 { origin.x + pad + slot as f32 * slot_gap + node_r };
        let row_center  = |row: usize|  -> f32 { origin.y + header + row as f32 * step };
        let pt = |slot: usize, row: usize| -> egui::Pos2 {
            if horiz {
                egui::pos2(origin.x + header + row as f32 * step,
                           origin.y + pad + slot as f32 * slot_gap + node_r)
            } else {
                egui::pos2(slot_center(slot), row_center(row))
            }
        };

        let mut do_select: Option<(bool, Selected)> = None;
        let mut do_scroll_rect: Option<egui::Rect> = None;

        { // ── drawing scope (read-only borrows of cache) ────────────────────
            let event_row    = &self.timeline_cache_event_row;
            let src_lane_map = &self.timeline_cache_src_lane_map;
            let conn_col_map = &self.timeline_cache_conn_col_map;
            let src_rows     = &self.timeline_cache_src_rows;
            let conn_rows    = &self.timeline_cache_conn_rows;
            let orphan_rows  = &self.timeline_cache_orphan_rows;
            let conflict_ids = &self.conflict_ids;

            // Visible row range for virtualization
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
            for src in &visible_sources {
                if let Some(&col) = src_lane_map.get(&src.id) {
                    let color = src_color_map[&src.id];
                    draw_slot_label(&painter, horiz, origin, header, pad, slot_gap, node_r,
                        col, src.name.clone(), color);
                }
            }

            // ── Source lane lines ─────────────────────────────────────────────
            for src in &visible_sources {
                let col   = match src_lane_map.get(&src.id) { Some(&c) => c, None => continue };
                let color = src_color_map[&src.id];
                let rows  = match src_rows.get(&src.id) { Some(r) => r, None => continue };
                // Segment line connecting consecutive nodes
                for w in rows.windows(2) {
                    painter.line_segment([pt(col, w[0]), pt(col, w[1])],
                        egui::Stroke::new(2.0, color));
                }
                // Backbone span line (faint)
                if rows.len() >= 2 {
                    painter.line_segment(
                        [pt(col, *rows.first().unwrap()), pt(col, *rows.last().unwrap())],
                        egui::Stroke::new(1.0, color.linear_multiply(0.25)),
                    );
                }
            }

            // ── Orphan lane line ──────────────────────────────────────────────
            if orphan_rows.len() >= 2 {
                painter.line_segment(
                    [pt(orphan_col, *orphan_rows.first().unwrap()),
                     pt(orphan_col, *orphan_rows.last().unwrap())],
                    egui::Stroke::new(1.5, Color32::from_gray(80)),
                );
            }

            // ── DAG edges ─────────────────────────────────────────────────────
            for ev in &timeline_events {
                let row_a = match event_row.get(&ev.info.id) { Some(&r) => r, None => continue };
                let slot_a = primary_slot(ev, src_lane_map, orphan_col);
                for &pred_id in &ev.after {
                    let row_b = match event_row.get(&pred_id)       { Some(&r) => r, None => continue };
                    let pred  = match event_by_id.get(&pred_id)     { Some(e) => e,  None => continue };
                    let slot_b = primary_slot(pred, src_lane_map, orphan_col);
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
            for (li, conn) in visible_conns.iter().enumerate() {
                let cs = match conn_col_map.get(&conn.info.id) { Some(&c) => c, None => continue };
                let ct_color = self.conn_types.iter()
                    .find(|ct| ct.id == conn.connection_type)
                    .map(|ct| Color32::from_rgb(ct.color[0], ct.color[1], ct.color[2]))
                    .unwrap_or(LANE_COLORS[li % LANE_COLORS.len()]);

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
                let is_sel = self.selected == Some(Selected::Connection(conn_id))
                    || self.extra_selected.contains(&Selected::Connection(conn_id));
                if is_sel { painter.rect_filled(hdr_rect, 2.0, ct_color.linear_multiply(0.25)); }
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
                for &r in rows {
                    let cp = pt(cs, r);
                    painter.circle_filled(cp, node_r * 0.55, ct_color);
                    // Connector from event node to connection dot
                    let ev_id = conn.events.iter()
                        .find(|eid| event_row.get(*eid).copied() == Some(r));
                    if let Some(&eid) = ev_id {
                        if let Some(ev) = event_by_id.get(&eid) {
                            let slot = primary_slot(ev, src_lane_map, orphan_col);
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
                    (egui::pos2(origin.x + header,        text_anchor - 3.0),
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

                // Visible source columns for this event (sorted by column)
                let mut ev_src_cols: Vec<(Uuid, usize)> = ev.sources.iter()
                    .filter_map(|sid| src_lane_map.get(sid).map(|&c| (*sid, c)))
                    .collect();
                ev_src_cols.sort_unstable_by_key(|(_, c)| *c);
                ev_src_cols.dedup_by_key(|(_, c)| *c);

                let (primary_col, primary_color) = if let Some(&(sid, col)) = ev_src_cols.first() {
                    let base = src_color_map[&sid];
                    let is_dim = ev.is_unplaced() && ev.time.is_none() && !is_conflict;
                    (col, if is_dim { base.linear_multiply(0.4) } else { base })
                } else {
                    let is_dim = ev.is_unplaced() && ev.time.is_none() && !is_conflict;
                    let c = if is_dim { Color32::from_gray(60) } else { Color32::from_gray(160) };
                    (orphan_col, c)
                };

                let is_dim = ev.is_unplaced() && ev.time.is_none() && !is_conflict;
                let is_sel = self.selected == Some(Selected::Event(ev_id))
                    || self.extra_selected.contains(&Selected::Event(ev_id));

                let node_pos = pt(primary_col, row);

                if let Some(pos) = click {
                    if (pos - node_pos).length() < node_r + 6.0 {
                        do_select = Some((ctrl_held, Selected::Event(ev_id)));
                    }
                }

                // Cross-source connector line + secondary dots
                if ev_src_cols.len() >= 2 {
                    let p_first = pt(ev_src_cols.first().unwrap().1, row);
                    let p_last  = pt(ev_src_cols.last().unwrap().1, row);
                    painter.line_segment([p_first, p_last],
                        egui::Stroke::new(2.0, Color32::from_gray(180)));
                    for &(sid, col) in ev_src_cols.iter().skip(1) {
                        let base = src_color_map[&sid];
                        let c = if is_dim { base.linear_multiply(0.4) } else { base };
                        painter.circle_filled(pt(col, row), node_r * 0.65, c);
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
                    do_scroll_rect = Some(egui::Rect::from_center_size(node_pos,
                        egui::vec2(200.0, step)));
                }
            }
        } // ── end drawing scope ─────────────────────────────────────────────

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

fn primary_slot(ev: &EventDoc, src_lane_map: &HashMap<Uuid, usize>, orphan_col: usize) -> usize {
    ev.sources.iter()
        .filter_map(|sid| src_lane_map.get(sid))
        .copied().min()
        .unwrap_or(orphan_col)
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
