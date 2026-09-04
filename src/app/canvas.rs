use std::collections::HashMap;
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

        // ── Visible events (time-sorted, conflicts included with red node) ────
        let conflict_ids = self.conflict_ids.clone();
        let mut timeline_events: Vec<&EventDoc> = self.events.iter()
            .filter(|e| event_visible(e, &self.tags, &self.filter))
            .collect();
        timeline_events.sort_by(|a, b| match (a.time, b.time) {
            (Some(ta), Some(tb)) => tb.cmp(&ta),
            (Some(_), None)      => std::cmp::Ordering::Less,
            (None, Some(_))      => std::cmp::Ordering::Greater,
            (None, None)         => a.info.name.cmp(&b.info.name),
        });

        // ── Visible sources ───────────────────────────────────────────────────
        let visible_sources: Vec<&SourceDoc> =
            if self.filter.source_ids.is_empty() && !self.all_sources_unchecked {
                self.sources.iter().collect()
            } else {
                self.sources.iter().filter(|s| self.filter.source_ids.contains(&s.id)).collect()
            };

        // ── Visible connections ───────────────────────────────────────────────
        let visible_conns: Vec<&ConnectionDoc> = {
            let evs = &self.events;
            let tags = &self.tags;
            let filter = &self.filter;
            self.connections.iter()
                .filter(|c| c.events.len() >= 2)
                .filter(|c| {
                    if connection_visible(c, tags, filter) { return true; }
                    if filter.partial_conn_match && filter.show_connections {
                        return c.events.iter()
                            .filter(|eid| evs.iter().any(|e| &e.info.id == *eid && event_visible(e, tags, filter)))
                            .count() >= 2;
                    }
                    false
                })
                .collect()
        };

        // ── Layout constants ──────────────────────────────────────────────────
        let num_src        = visible_sources.len();
        let orphan_slot    = num_src;          // slot for events with no source
        let num_conn_slots = visible_conns.len();
        // total left-side slots: sources + orphan + conn lanes
        let num_slots      = num_src + 1 + num_conn_slots;

        let src_lane_map: HashMap<Uuid, usize> = visible_sources.iter()
            .enumerate().map(|(i, s)| (s.id, i)).collect();
        let src_color = |i: usize| LANE_COLORS[i % LANE_COLORS.len()];

        let slot_gap = 20.0_f32;   // px between lane columns (or rows in horiz mode)
        let step     = 34.0_f32;   // px per event row (or column in horiz mode)
        let node_r   = 7.0_f32;
        let pad      = 10.0_f32;   // leading padding
        let header   = if num_src > 0 || num_conn_slots > 0 { 80.0_f32 } else { 20.0_f32 };
        let label_gap = 8.0_f32;   // gap between last slot line and text

        let n_events = timeline_events.len();
        let n_slots  = num_slots;

        // canvas size depends on orientation
        let (canvas_w, canvas_h) = if horiz {
            // horizontal: events go left→right, lanes go top→bottom
            let w = pad + header + n_events as f32 * step + 200.0;
            let h = pad + n_slots as f32 * slot_gap + 200.0;
            (w.max(ui.available_width()), h.max(120.0))
        } else {
            // vertical: events go top→bottom, lanes go left→right
            let w = pad + n_slots as f32 * slot_gap + 400.0;
            let h = pad + header + n_events as f32 * step + 40.0;
            (w.max(ui.available_width()), h.max(120.0))
        };

        let (response, painter) =
            ui.allocate_painter(egui::vec2(canvas_w, canvas_h), egui::Sense::click());
        let origin = response.rect.min;
        let clicked = response.clicked();
        let ctrl_held = clicked && ui.input(|i| i.modifiers.ctrl);
        let click = response.interact_pointer_pos().filter(|_| clicked);

        // Convert (slot, row) → canvas (x, y)
        let slot_center = |slot: usize| -> f32 {
            origin.x + pad + slot as f32 * slot_gap + node_r
        };
        let row_center = |row: usize| -> f32 {
            origin.y + header + row as f32 * step
        };
        // Orientation-aware point: (slot, row) → egui::Pos2
        let pt = |slot: usize, row: usize| -> egui::Pos2 {
            if horiz {
                egui::pos2(origin.x + header + row as f32 * step,
                           origin.y + pad + slot as f32 * slot_gap + node_r)
            } else {
                egui::pos2(slot_center(slot), row_center(row))
            }
        };

        // Row → event lookup (for DAG edge drawing)
        let event_row: HashMap<Uuid, usize> = timeline_events.iter()
            .enumerate().map(|(i, e)| (e.info.id, i)).collect();

        // ── Source lane headers (rotated text) ───────────────────────────────
        for (i, src) in visible_sources.iter().enumerate() {
            let color = src_color(i);
            let galley = painter.ctx().fonts(|f| f.layout_no_wrap(
                src.name.clone(), FontId::proportional(10.0), color,
            ));
            let (pos, angle) = if horiz {
                // horizontal layout: header is on left side, label reads downward
                (egui::pos2(origin.x + header - 4.0, origin.y + pad + i as f32 * slot_gap + node_r), 0.0)
            } else {
                // vertical layout: centered in header, centered on lane column
                // with -FRAC_PI_2: x-span = [anchor.x, anchor.x + text_h], y-span = [anchor.y - text_w, anchor.y]
                let text_w = galley.size().x;
                let text_h = galley.size().y;
                (egui::pos2(slot_center(i) - text_h / 2.0, origin.y + header / 2.0 + text_w / 2.0), -std::f32::consts::FRAC_PI_2)
            };
            let mut ts = egui::epaint::TextShape::new(pos, galley, color);
            ts.angle = angle;
            painter.add(ts);
        }

        // ── Source lane lines (segment between consecutive events per source) ─
        for (si, src) in visible_sources.iter().enumerate() {
            let color = src_color(si);
            let mut rows: Vec<usize> = timeline_events.iter().enumerate()
                .filter(|(_, e)| e.sources.contains(&src.id))
                .map(|(r, _)| r).collect();
            rows.sort_unstable();
            // Draw segment between each consecutive pair
            for w in rows.windows(2) {
                painter.line_segment(
                    [pt(si, w[0]), pt(si, w[1])],
                    egui::Stroke::new(2.0, color),
                );
            }
            // Thin "continues" line through gap rows (show branch still exists)
            if rows.len() >= 2 {
                let first = *rows.first().unwrap();
                let last  = *rows.last().unwrap();
                painter.line_segment(
                    [pt(si, first), pt(si, last)],
                    egui::Stroke::new(1.0, color.linear_multiply(0.25)),
                );
            }
        }

        // ── Orphan lane line (events with no matching visible source) ─────────
        {
            let rows: Vec<usize> = timeline_events.iter().enumerate()
                .filter(|(_, e)| {
                    let has_visible = e.sources.iter().any(|sid| src_lane_map.contains_key(sid));
                    !has_visible
                })
                .map(|(r, _)| r).collect();
            if rows.len() >= 2 {
                let first = *rows.first().unwrap();
                let last  = *rows.last().unwrap();
                painter.line_segment(
                    [pt(orphan_slot, first), pt(orphan_slot, last)],
                    egui::Stroke::new(1.5, Color32::from_gray(80)),
                );
            }
        }

        // ── DAG ordering edges (before/after across different source slots) ───
        // Draw these as thin curved lines to show dependencies visually (git-merge style)
        for ev in &timeline_events {
            let row_a = match event_row.get(&ev.info.id) { Some(&r) => r, None => continue };
            let slot_a = primary_slot(ev, &src_lane_map, orphan_slot);

            for &pred_id in &ev.after {
                let row_b = match event_row.get(&pred_id) { Some(&r) => r, None => continue };
                let pred = match timeline_events.iter().find(|e| e.info.id == pred_id) {
                    Some(e) => e, None => continue,
                };
                let slot_b = primary_slot(pred, &src_lane_map, orphan_slot);
                if slot_a == slot_b { continue; } // same lane, the lane line already shows it

                // Draw a Bezier-like connecting line between pred (row_b, slot_b) and ev (row_a, slot_a)
                let p0 = pt(slot_b, row_b);
                let p1 = pt(slot_a, row_a);
                let _stroke = egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(180, 180, 180, 80));
                // Simple diagonal line (bezier would need epaint::Shape::CubicBezier which exists)
                let ctrl_off = if horiz { egui::vec2((p1.x - p0.x) * 0.5, 0.0) }
                               else     { egui::vec2(0.0, (p1.y - p0.y) * 0.5) };
                let c0 = p0 + ctrl_off;
                let c1 = p1 - ctrl_off;
                painter.add(egui::Shape::CubicBezier(egui::epaint::CubicBezierShape {
                    points: [p0, c0, c1, p1],
                    closed: false,
                    fill: Color32::TRANSPARENT,
                    stroke: egui::epaint::PathStroke::new(1.0, Color32::from_rgba_unmultiplied(150, 150, 150, 100)),
                }));
            }
        }

        // ── Connection lane headers + lines ───────────────────────────────────
        let conn_slot = |li: usize| orphan_slot + 1 + li;

        for (li, conn) in visible_conns.iter().enumerate() {
            let ct_color = self.conn_types.iter()
                .find(|ct| ct.id == conn.connection_type)
                .map(|ct| Color32::from_rgb(ct.color[0], ct.color[1], ct.color[2]))
                .unwrap_or(LANE_COLORS[li % LANE_COLORS.len()]);
            let cs = conn_slot(li);

            // Header label
            let galley = painter.ctx().fonts(|f| f.layout_no_wrap(
                conn.info.name.clone(), FontId::proportional(10.0), ct_color,
            ));
            let (pos, angle) = if horiz {
                (egui::pos2(origin.x + header - 4.0, origin.y + pad + cs as f32 * slot_gap + node_r), 0.0)
            } else {
                let text_w = galley.size().x;
                let text_h = galley.size().y;
                (egui::pos2(slot_center(cs) - text_h / 2.0, origin.y + header / 2.0 + text_w / 2.0), -std::f32::consts::FRAC_PI_2)
            };
            // clickable header rect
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
            let mut ts = egui::epaint::TextShape::new(pos, galley, ct_color);
            ts.angle = angle;
            painter.add(ts);

            if let Some(pos) = click {
                if hdr_rect.contains(pos) {
                    if ctrl_held {
                        super::toggle_multi((&mut self.selected, &mut self.extra_selected), Selected::Connection(conn_id));
                    } else {
                        self.selected = Some(Selected::Connection(conn_id));
                        self.extra_selected.clear();
                        self.add_event = None;
                        self.add_conn = None;
                    }
                }
            }

            // Vertical/horizontal lane line + member dots + thin connectors
            let mut rows: Vec<usize> = conn.events.iter()
                .filter_map(|eid| event_row.get(eid)).copied().collect();
            rows.sort_unstable();
            if rows.len() >= 2 {
                painter.line_segment(
                    [pt(cs, *rows.first().unwrap()), pt(cs, *rows.last().unwrap())],
                    egui::Stroke::new(2.0, ct_color),
                );
            }
            for &r in &rows {
                let cp = pt(cs, r);
                painter.circle_filled(cp, node_r * 0.55, ct_color);
                // thin horizontal connector to the event node
                let ev_id = conn.events.iter()
                    .find(|eid| event_row.get(*eid).copied() == Some(r));
                if let Some(&eid) = ev_id {
                    if let Some(ev) = timeline_events.iter().find(|e| e.info.id == eid) {
                        let slot = primary_slot(ev, &src_lane_map, orphan_slot);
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

        // ── Text x0 (or y0 for horizontal) ───────────────────────────────────
        let text_anchor = if horiz {
            origin.y + pad + num_slots as f32 * slot_gap + label_gap
        } else {
            origin.x + pad + num_slots as f32 * slot_gap + label_gap
        };

        // Separator between lane area and label area
        if n_events > 0 {
            if horiz {
                painter.line_segment(
                    [egui::pos2(origin.x + header, text_anchor - 3.0),
                     egui::pos2(origin.x + header + n_events as f32 * step, text_anchor - 3.0)],
                    egui::Stroke::new(0.5, Color32::from_gray(50)),
                );
            } else {
                painter.line_segment(
                    [egui::pos2(text_anchor - 3.0, origin.y + header),
                     egui::pos2(text_anchor - 3.0, origin.y + header + n_events as f32 * step)],
                    egui::Stroke::new(0.5, Color32::from_gray(50)),
                );
            }
        }

        // ── Event nodes + labels ──────────────────────────────────────────────
        for (row, ev) in timeline_events.iter().enumerate() {
            let is_conflict = conflict_ids.contains(&ev.info.id);
            let is_dim = ev.is_unplaced() && ev.time.is_none() && !is_conflict;
            let is_sel = self.selected == Some(Selected::Event(ev.info.id))
                || self.extra_selected.contains(&Selected::Event(ev.info.id));

            // which source slots does this event have?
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

            // Merge bar: draw thin line between leftmost and rightmost source slots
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

            // Node circle
            let fill = if is_sel       { Color32::WHITE }
                       else if is_conflict { Color32::from_rgb(180, 40, 40) }
                       else           { primary_color };
            painter.circle_filled(node_pos, node_r, fill);
            if is_sel {
                painter.circle_stroke(node_pos, node_r + 2.0,
                    egui::Stroke::new(2.0, Color32::LIGHT_BLUE));
            }

            // Label — vertical (rotated) in horizontal layout to avoid overlap
            let text_color = if is_dim { Color32::from_gray(120) } else { Color32::WHITE };
            let galley = painter.ctx().fonts(|f| f.layout_no_wrap(
                ev.info.name.clone(), FontId::proportional(14.0), text_color,
            ));
            let text_size = galley.size();
            let (label_pos, label_angle) = if horiz {
                // +π/2 = text goes downward from separator, long names extend down not up
                (egui::pos2(node_pos.x - text_size.y / 2.0, text_anchor), std::f32::consts::FRAC_PI_2)
            } else {
                (egui::pos2(text_anchor, node_pos.y - 7.0), 0.0)
            };
            let mut ts = egui::epaint::TextShape::new(label_pos, galley, text_color);
            ts.angle = label_angle;
            painter.add(ts);

            // Scroll into view if requested by arrow-key navigation
            if self.scroll_to_event == Some(ev.info.id) {
                let rect = egui::Rect::from_center_size(node_pos, egui::vec2(200.0, step));
                ui.scroll_to_rect(rect, Some(egui::Align::Center));
                self.scroll_to_event = None;
            }

            // Click: node circle OR text label
            let ev_id = ev.info.id;
            if let Some(pos) = click {
                let on_node = (pos - node_pos).length() < node_r + 6.0;
                let label_rect = if horiz {
                    egui::Rect::from_min_size(
                        egui::pos2(node_pos.x - text_size.y / 2.0, text_anchor),
                        egui::vec2(text_size.y, text_size.x),
                    )
                } else {
                    egui::Rect::from_min_size(label_pos, text_size)
                };
                let on_label = label_rect.contains(pos);
                if on_node || on_label {
                    if ctrl_held {
                        super::toggle_multi((&mut self.selected, &mut self.extra_selected), Selected::Event(ev_id));
                    } else {
                        self.selected = Some(Selected::Event(ev_id));
                        self.extra_selected.clear();
                        self.add_event = None;
                        self.add_conn = None;
                    }
                }
            }
        }
    }
}

fn primary_slot(
    ev: &EventDoc,
    src_lane_map: &HashMap<Uuid, usize>,
    orphan_slot: usize,
) -> usize {
    ev.sources.iter()
        .filter_map(|sid| src_lane_map.get(sid))
        .copied()
        .min()
        .unwrap_or(orphan_slot)
}
