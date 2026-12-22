use super::graph_layout;
use super::*;
use std::collections::{HashMap, HashSet};

impl App {
    pub(super) fn timeline_panel(&mut self, ctx: &egui::Context) {
        CentralPanel::default().show(ctx, |ui| {
            if self.all_sources_unchecked {
                ui.centered_and_justified(|ui| {
                    ui.label("Select sources to show timeline");
                });
            } else {
                ScrollArea::both()
                    .id_salt("timeline_canvas")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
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
            let t = web_time::Instant::now();
            self.rebuild_timeline_cache();
            self.profiler.record("timeline.rebuild_cache", t.elapsed());
        }

        let t = web_time::Instant::now();
        self.draw_timeline(ui, horiz);
        self.profiler.record("timeline.draw", t.elapsed());
    }

    pub(super) fn rebuild_timeline_cache(&mut self) {
        // ── 1. Sort visible events ────────────────────────────────────────────
        let mut sorted: Vec<(usize, &EventDoc)> = self
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| e.time.is_some() && event_visible(e, &self.tags, &self.filter))
            .collect();
        sorted.sort_unstable_by(|(_, a), (_, b)| event_display_order(a, b));
        self.timeline_cache_ids = sorted.iter().map(|(_, e)| e.info.id).collect();
        self.timeline_cache_event_indices = sorted.iter().map(|(i, _)| *i).collect();
        self.timeline_cache_event_row = self
            .timeline_cache_ids
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect();

        // ── 2. Determine visible source set ───────────────────────────────────
        let visible_src_ids: Vec<Uuid> = self
            .sources
            .iter()
            .filter(|s| {
                self.filter.source_ids.is_empty() && !self.all_sources_unchecked
                    || self.filter.source_ids.contains(&s.id)
            })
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
                for sid in ev
                    .sources
                    .iter()
                    .filter(|sid| visible_src_set.contains(*sid))
                {
                    src_to_rows.entry(*sid).or_default().push(row);
                }
            } else {
                orphan_rows.push(row);
            }
        }
        for rows in src_to_rows.values_mut() {
            rows.sort_unstable();
        }
        orphan_rows.sort_unstable();

        // ── 4. Visible connections + conn_rows ────────────────────────────────
        let visible_event_ids: HashSet<Uuid> = self.timeline_cache_ids.iter().copied().collect();
        let tags = &self.tags;
        let filter = &self.filter;
        let visible_conns: Vec<(usize, &ConnectionDoc)> = self
            .connections
            .iter()
            .enumerate()
            .filter(|(_, c)| c.events.len() >= 2)
            .filter(|(_, c)| {
                if connection_visible(c, tags, filter) {
                    return true;
                }
                if filter.partial_conn_match && filter.show_connections {
                    return c
                        .events
                        .iter()
                        .filter(|eid| visible_event_ids.contains(*eid))
                        .count()
                        >= 2;
                }
                false
            })
            .collect();
        self.timeline_cache_conn_ids = visible_conns.iter().map(|(_, c)| c.info.id).collect();
        self.timeline_cache_conn_indices = visible_conns.iter().map(|(i, _)| *i).collect();

        let mut conn_rows_new: HashMap<Uuid, Vec<usize>> =
            HashMap::with_capacity(visible_conns.len());
        for (_, c) in &visible_conns {
            let mut rows: Vec<usize> = c
                .events
                .iter()
                .filter_map(|eid| self.timeline_cache_event_row.get(eid))
                .copied()
                .collect();
            rows.sort_unstable();
            conn_rows_new.insert(c.info.id, rows);
        }

        // ── 5. Compact column assignment (git-tree style) ─────────────────────
        let src_input: Vec<(Uuid, Vec<usize>)> = visible_src_ids
            .iter()
            .map(|&id| (id, src_to_rows.remove(&id).unwrap_or_default()))
            .collect();
        let conn_input: Vec<(Uuid, Vec<usize>)> = self
            .timeline_cache_conn_ids
            .iter()
            .filter_map(|id| conn_rows_new.get(id).map(|r| (*id, r.clone())))
            .collect();

        let asgn = graph_layout::assign_cols(&src_input, &orphan_rows, &conn_input);
        self.timeline_cache_src_lane_map = asgn.src_cols;
        self.timeline_cache_conn_col_map = asgn.conn_cols;
        self.timeline_cache_orphan_col = asgn.orphan_col.unwrap_or(0);
        self.timeline_cache_total_cols = asgn.total_cols;
        self.timeline_cache_orphan_rows = orphan_rows;
        self.timeline_cache_src_rows = src_input.into_iter().collect();
        self.timeline_cache_conn_rows = conn_rows_new;

        // ── 6. Cache per-row primary lanes, source columns and DAG edges ──────
        // The layout only depends on cached row/slot geometry, so it never needs
        // to be recomputed while scrolling/panning.
        let orphan_col = self.timeline_cache_orphan_col;
        let src_lane_map = &self.timeline_cache_src_lane_map;
        let ev_src_cols: Vec<Vec<(Uuid, usize)>> = sorted
            .iter()
            .map(|(_, ev)| {
                let mut cols: Vec<(Uuid, usize)> = ev
                    .sources
                    .iter()
                    .filter_map(|sid| src_lane_map.get(sid).map(|&c| (*sid, c)))
                    .collect();
                cols.sort_unstable_by_key(|(_, c)| *c);
                cols.dedup_by_key(|(_, c)| *c);
                cols
            })
            .collect();
        let primary_cols: Vec<usize> = sorted
            .iter()
            .map(|(_, ev)| primary_slot(ev, src_lane_map, orphan_col))
            .collect();
        let mut edges = Vec::new();
        for (row_a, (_, ev)) in sorted.iter().enumerate() {
            let slot_a = primary_cols[row_a];
            for &pred_id in &ev.after {
                if let Some(&row_b) = self.timeline_cache_event_row.get(&pred_id) {
                    let slot_b = primary_cols[row_b];
                    if slot_a != slot_b {
                        edges.push(TimelineEdge {
                            from_col: slot_b,
                            from_row: row_b,
                            to_col: slot_a,
                            to_row: row_a,
                        });
                    }
                }
            }
        }
        self.timeline_cache_primary_cols = primary_cols;
        self.timeline_cache_edges = edges;
        self.timeline_cache_ev_src_cols = ev_src_cols;
        self.timeline_cache_src_colors = self.source_color_map();
        self.timeline_cache_visible_src_indices = self
            .sources
            .iter()
            .enumerate()
            .filter(|(_, s)| self.timeline_cache_src_lane_map.contains_key(&s.id))
            .map(|(i, _)| i)
            .collect();
        self.timeline_cache_conn_colors = visible_conns
            .iter()
            .enumerate()
            .map(|(li, (_, c))| {
                let color = self
                    .conn_types
                    .iter()
                    .find(|ct| ct.id == c.connection_type)
                    .map(|ct| Color32::from_rgb(ct.color[0], ct.color[1], ct.color[2]))
                    .unwrap_or(LANE_COLORS[li % LANE_COLORS.len()]);
                (c.info.id, color)
            })
            .collect();
        self.timeline_cache_event_sources = self
            .events
            .iter()
            .map(|e| (e.info.id, e.sources.clone()))
            .collect();

        self.timeline_cache_version = self.data_version;
        self.timeline_cache_filter = self.filter.clone();
    }

    /// Stable per-source color based on the full source order, not the visible
    /// subset, so changing the Sources filter never shifts timeline colors.
    pub(super) fn source_color_map(&self) -> HashMap<Uuid, Color32> {
        self.sources
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, LANE_COLORS[i % LANE_COLORS.len()]))
            .collect()
    }

    fn draw_timeline(&mut self, ui: &mut egui::Ui, horiz: bool) {
        // ── Layout constants ──────────────────────────────────────────────────
        let num_slots = self.timeline_cache_total_cols;
        let has_lanes = !self.timeline_cache_visible_src_indices.is_empty()
            || !self.timeline_cache_conn_indices.is_empty();
        let orphan_col = self.timeline_cache_orphan_col;

        let slot_gap = 20.0_f32;
        let step = 34.0_f32;
        let node_r = 7.0_f32;
        let pad = 10.0_f32;
        let header = if has_lanes { 80.0_f32 } else { 20.0_f32 };
        let label_gap = 8.0_f32;
        let n_events = self.timeline_cache_event_indices.len();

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
        let clicked = response.clicked();
        let ctrl_held = clicked && ui.input(|i| i.modifiers.ctrl);
        let click = response.interact_pointer_pos().filter(|_| clicked);
        let clip = ui.clip_rect();

        let slot_center = |slot: usize| -> f32 { origin.x + pad + slot as f32 * slot_gap + node_r };
        let row_center = |row: usize| -> f32 { origin.y + header + row as f32 * step };
        let pt = |slot: usize, row: usize| -> egui::Pos2 {
            if horiz {
                egui::pos2(
                    origin.x + header + row as f32 * step,
                    origin.y + pad + slot as f32 * slot_gap + node_r,
                )
            } else {
                egui::pos2(slot_center(slot), row_center(row))
            }
        };

        let mut do_select: Option<(bool, Selected)> = None;
        let mut do_scroll_rect: Option<egui::Rect> = None;

        {
            // ── drawing scope (read-only borrows of cache) ────────────────────
            let src_lane_map = &self.timeline_cache_src_lane_map;
            let conn_col_map = &self.timeline_cache_conn_col_map;
            let src_rows = &self.timeline_cache_src_rows;
            let conn_rows = &self.timeline_cache_conn_rows;
            let orphan_rows = &self.timeline_cache_orphan_rows;
            let primary_cols = &self.timeline_cache_primary_cols;
            let edges = &self.timeline_cache_edges;
            let conflict_ids = &self.conflict_ids;
            let visible_source_indices = &self.timeline_cache_visible_src_indices;
            let src_color_map = &self.timeline_cache_src_colors;
            let conn_colors = &self.timeline_cache_conn_colors;
            let ev_src_cols_cache = &self.timeline_cache_ev_src_cols;

            // Which sources / connection are highlighted by the current selection
            let sel_event_sources = match self.selected {
                Some(Selected::Event(id)) => self.timeline_cache_event_sources.get(&id),
                _ => None,
            };
            let sel_conn_id: Option<Uuid> = match self.selected {
                Some(Selected::Connection(id)) => Some(id),
                _ => None,
            };
            let has_sel = sel_event_sources.is_some() || sel_conn_id.is_some();
            let src_dim = |sid: Uuid| -> f32 {
                if !has_sel {
                    return 1.0;
                }
                if sel_event_sources.is_some_and(|ids| ids.contains(&sid)) {
                    1.0
                } else {
                    0.3
                }
            };
            let orphan_dim: f32 =
                if has_sel && sel_event_sources.is_some_and(|ids| !ids.is_empty()) {
                    0.3
                } else {
                    1.0
                };

            // Visible row range for virtualization
            let (row_min, row_max) = if n_events == 0 {
                (0, 0)
            } else {
                let (lo, hi) = if horiz {
                    (
                        clip.left() - origin.x - header,
                        clip.right() - origin.x - header,
                    )
                } else {
                    (
                        clip.top() - origin.y - header,
                        clip.bottom() - origin.y - header,
                    )
                };
                let r0 = ((lo / step - 2.0) as usize).min(n_events - 1);
                let r1 = ((hi / step + 2.0).max(0.0) as usize).min(n_events - 1);
                (r0, r1)
            };
            let header_visible = if horiz {
                origin.x + header >= clip.left() && origin.x <= clip.right()
            } else {
                origin.y + header >= clip.top() && origin.y <= clip.bottom()
            };
            // Whether a lane slot lies within the viewport along the slot axis.
            let slot_visible = |col: usize| -> bool {
                if horiz {
                    let y = origin.y + pad + col as f32 * slot_gap + node_r;
                    y + 2.0 >= clip.top() && y - 2.0 <= clip.bottom()
                } else {
                    let x = slot_center(col);
                    x + 2.0 >= clip.left() && x - 2.0 <= clip.right()
                }
            };
            // Whether a row span intersects the (expanded) visible row range.
            let rows_visible =
                |first: usize, last: usize| -> bool { last >= row_min && first <= row_max };

            // ── Source lane lines ─────────────────────────────────────────────
            for &src_idx in visible_source_indices {
                let Some(src) = self.sources.get(src_idx) else {
                    continue;
                };
                let col = match src_lane_map.get(&src.id) {
                    Some(&c) => c,
                    None => continue,
                };
                let rows = match src_rows.get(&src.id) {
                    Some(r) => r,
                    None => continue,
                };
                let (Some(&first), Some(&last)) = (rows.first(), rows.last()) else {
                    continue;
                };
                if first == last || !slot_visible(col) || !rows_visible(first, last) {
                    continue;
                }
                let color = src_color_map[&src.id].linear_multiply(src_dim(src.id));
                painter.line_segment(
                    [pt(col, first), pt(col, last)],
                    egui::Stroke::new(2.0, color),
                );
                painter.line_segment(
                    [pt(col, first), pt(col, last)],
                    egui::Stroke::new(1.0, color.linear_multiply(0.25)),
                );
            }

            // ── Orphan lane line ──────────────────────────────────────────────
            if let (Some(&first), Some(&last)) = (orphan_rows.first(), orphan_rows.last()) {
                if first != last && slot_visible(orphan_col) && rows_visible(first, last) {
                    painter.line_segment(
                        [pt(orphan_col, first), pt(orphan_col, last)],
                        egui::Stroke::new(1.5, Color32::from_gray(80).linear_multiply(orphan_dim)),
                    );
                }
            }

            // ── DAG edges ─────────────────────────────────────────────────────
            let edge_clip = clip.expand(2.0);
            for edge in edges {
                let row_lo = edge.from_row.min(edge.to_row);
                let row_hi = edge.from_row.max(edge.to_row);
                if row_hi < row_min || row_lo > row_max {
                    continue;
                }
                let p0 = pt(edge.from_col, edge.from_row);
                let p1 = pt(edge.to_col, edge.to_row);
                if !edge_clip.intersects(egui::Rect::from_two_pos(p0, p1)) {
                    continue;
                }
                let ctrl_off = if horiz {
                    egui::vec2((p1.x - p0.x) * 0.5, 0.0)
                } else {
                    egui::vec2(0.0, (p1.y - p0.y) * 0.5)
                };
                painter.add(egui::Shape::CubicBezier(egui::epaint::CubicBezierShape {
                    points: [p0, p0 + ctrl_off, p1 - ctrl_off, p1],
                    closed: false,
                    fill: Color32::TRANSPARENT,
                    stroke: egui::epaint::PathStroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(150, 150, 150, 100),
                    ),
                }));
            }

            // ── Connection lanes ──────────────────────────────────────────────
            let empty_rows: &[usize] = &[];
            for &conn_idx in &self.timeline_cache_conn_indices {
                let Some(conn) = self.connections.get(conn_idx) else {
                    continue;
                };
                let cs = match conn_col_map.get(&conn.info.id) {
                    Some(&c) => c,
                    None => continue,
                };
                let conn_dim = if has_sel {
                    if sel_conn_id == Some(conn.info.id) {
                        1.0
                    } else {
                        0.3
                    }
                } else {
                    1.0
                };
                let ct_color = conn_colors
                    .get(&conn.info.id)
                    .copied()
                    .unwrap_or(LANE_COLORS[0])
                    .linear_multiply(conn_dim);
                let slot_vis = slot_visible(cs);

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
                if header_visible && slot_vis {
                    draw_slot_label(
                        &painter,
                        horiz,
                        origin,
                        header,
                        pad,
                        slot_gap,
                        node_r,
                        cs,
                        &conn.info.name,
                        ct_color,
                    );
                    let is_sel = self.selected == Some(Selected::Connection(conn_id))
                        || self.extra_selected.contains(&Selected::Connection(conn_id));
                    if is_sel {
                        painter.rect_filled(hdr_rect, 2.0, ct_color.linear_multiply(0.25));
                    }
                    if let Some(pos) = click {
                        if hdr_rect.contains(pos) {
                            do_select = Some((ctrl_held, Selected::Connection(conn_id)));
                        }
                    }
                }

                let rows = conn_rows
                    .get(&conn.info.id)
                    .map(Vec::as_slice)
                    .unwrap_or(empty_rows);
                if rows.is_empty() || !slot_vis {
                    continue;
                }
                if let (Some(&first), Some(&last)) = (rows.first(), rows.last()) {
                    if !rows_visible(first, last) {
                        continue;
                    }
                    if first != last {
                        painter.line_segment(
                            [pt(cs, first), pt(cs, last)],
                            egui::Stroke::new(2.0, ct_color),
                        );
                    }
                }
                // Only draw connection dots/connectors for visible rows.
                let start = rows.partition_point(|&r| r < row_min);
                let end = rows.partition_point(|&r| r <= row_max);
                for &r in &rows[start..end] {
                    let cp = pt(cs, r);
                    painter.circle_filled(cp, node_r * 0.55, ct_color);
                    // Connector from event node to connection dot
                    let slot = primary_cols[r];
                    let ep = pt(slot, r);
                    let (p_a, p_b) = if horiz {
                        (
                            egui::pos2(ep.x, ep.y + node_r),
                            egui::pos2(cp.x, cp.y - node_r * 0.55),
                        )
                    } else {
                        (
                            egui::pos2(ep.x + node_r, ep.y),
                            egui::pos2(cp.x - node_r * 0.55, cp.y),
                        )
                    };
                    painter.line_segment(
                        [p_a, p_b],
                        egui::Stroke::new(0.5, ct_color.linear_multiply(0.4)),
                    );
                }
            }

            // ── Event nodes + labels (only visible rows) ──────────────────────
            for row in row_min..=row_max {
                let ev = match self
                    .timeline_cache_event_indices
                    .get(row)
                    .and_then(|&i| self.events.get(i))
                {
                    Some(e) => e,
                    None => break,
                };
                let is_conflict = conflict_ids.contains(&ev.info.id);
                let ev_id = ev.info.id;

                // Cached visible source columns for this event (sorted by column)
                let ev_src_cols: &[(Uuid, usize)] = ev_src_cols_cache
                    .get(row)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);

                // Per-event lane dim: bright if any of the event's sources is selected
                let lane_dim = if !has_sel {
                    1.0
                } else if sel_conn_id.is_some() {
                    // connection selected → dim all events
                    0.3
                } else if ev_src_cols.is_empty() {
                    // orphan event
                    orphan_dim
                } else if ev_src_cols
                    .iter()
                    .any(|(sid, _)| sel_event_sources.is_some_and(|ids| ids.contains(sid)))
                {
                    1.0
                } else {
                    0.3
                };

                let (primary_col, primary_color) = if let Some(&(sid, col)) = ev_src_cols.first() {
                    let base = src_color_map[&sid].linear_multiply(lane_dim);
                    let is_dim = ev.is_unplaced() && ev.time.is_none() && !is_conflict;
                    (
                        col,
                        if is_dim {
                            base.linear_multiply(0.4)
                        } else {
                            base
                        },
                    )
                } else {
                    let is_dim = ev.is_unplaced() && ev.time.is_none() && !is_conflict;
                    let c = if is_dim {
                        Color32::from_gray(60)
                    } else {
                        Color32::from_gray(160)
                    };
                    (orphan_col, c.linear_multiply(lane_dim))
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
                    let p_last = pt(ev_src_cols.last().unwrap().1, row);
                    painter.line_segment(
                        [p_first, p_last],
                        egui::Stroke::new(2.0, Color32::from_gray(180).linear_multiply(lane_dim)),
                    );
                    for &(sid, col) in ev_src_cols.iter().skip(1) {
                        let base = src_color_map[&sid].linear_multiply(lane_dim);
                        let c = if is_dim {
                            base.linear_multiply(0.4)
                        } else {
                            base
                        };
                        painter.circle_filled(pt(col, row), node_r * 0.65, c);
                    }
                }

                let fill = if is_sel {
                    Color32::WHITE
                } else if is_conflict {
                    Color32::from_rgb(180, 40, 40)
                } else {
                    primary_color
                };
                painter.circle_filled(node_pos, node_r, fill);
                if is_sel {
                    painter.circle_stroke(
                        node_pos,
                        node_r + 2.0,
                        egui::Stroke::new(2.0, Color32::LIGHT_BLUE),
                    );
                }

                let text_color = if is_dim {
                    Color32::from_gray(120)
                } else {
                    Color32::WHITE
                };
                let galley = painter.ctx().fonts(|f| {
                    f.layout_no_wrap(ev.info.name.clone(), FontId::proportional(14.0), text_color)
                });
                let text_size = galley.size();
                let rightmost_col = ev_src_cols.last().map(|&(_, c)| c).unwrap_or(orphan_col);
                let (label_pos, label_angle) = if horiz {
                    let label_y =
                        origin.y + pad + rightmost_col as f32 * slot_gap + 2.0 * node_r + label_gap;
                    (
                        egui::pos2(node_pos.x - text_size.y / 2.0, label_y),
                        std::f32::consts::FRAC_PI_2,
                    )
                } else {
                    let label_x = slot_center(rightmost_col) + node_r + label_gap;
                    (egui::pos2(label_x, node_pos.y - 7.0), 0.0)
                };
                let bg_rect = if horiz {
                    egui::Rect::from_min_size(label_pos, egui::vec2(text_size.y, text_size.x))
                } else {
                    egui::Rect::from_min_size(label_pos, text_size)
                }
                .expand(2.0);
                painter.rect_filled(bg_rect, 2.0, Color32::from_gray(20));
                let mut ts = egui::epaint::TextShape::new(label_pos, galley, text_color);
                ts.angle = label_angle;
                painter.add(ts);

                // Click on label
                if let Some(pos) = click {
                    let label_rect = if horiz {
                        egui::Rect::from_min_size(label_pos, egui::vec2(text_size.y, text_size.x))
                    } else {
                        egui::Rect::from_min_size(label_pos, text_size)
                    };
                    if label_rect.contains(pos) {
                        do_select = Some((ctrl_held, Selected::Event(ev_id)));
                    }
                }

                if self.scroll_to_event == Some(ev_id) {
                    do_scroll_rect = Some(egui::Rect::from_center_size(
                        node_pos,
                        egui::vec2(200.0, step),
                    ));
                }
            }
        } // ── end drawing scope ─────────────────────────────────────────────

        // ── Apply deferred mutations ──────────────────────────────────────────
        if let Some((ctrl, sel)) = do_select {
            self.selected_source = None;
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
    ev.sources
        .iter()
        .filter_map(|sid| src_lane_map.get(sid))
        .copied()
        .min()
        .unwrap_or(orphan_col)
}

fn draw_slot_label(
    painter: &egui::Painter,
    horiz: bool,
    origin: egui::Pos2,
    header: f32,
    pad: f32,
    slot_gap: f32,
    node_r: f32,
    slot: usize,
    text: &str,
    color: Color32,
) {
    let galley = painter
        .ctx()
        .fonts(|f| f.layout_no_wrap(text.to_owned(), FontId::proportional(10.0), color));
    let slot_px = origin.x + pad + slot as f32 * slot_gap + node_r;
    let (pos, angle) = if horiz {
        (
            egui::pos2(
                origin.x + header - 4.0,
                origin.y + pad + slot as f32 * slot_gap + node_r,
            ),
            0.0,
        )
    } else {
        let (tw, th) = (galley.size().x, galley.size().y);
        (
            egui::pos2(slot_px - th / 2.0, origin.y + header / 2.0 + tw / 2.0),
            -std::f32::consts::FRAC_PI_2,
        )
    };
    let mut ts = egui::epaint::TextShape::new(pos, galley, color);
    ts.angle = angle;
    painter.add(ts);
}
