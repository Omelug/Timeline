use super::graph_layout;
use super::*;
use std::collections::{HashMap, HashSet};

fn sorted_plugin_indices(
    plugins: &[Box<dyn crate::plugin::ViewPlugin>],
    order: &[String],
) -> Vec<usize> {
    if order.is_empty() {
        return (0..plugins.len()).collect();
    }
    let mut idxs: Vec<usize> = order
        .iter()
        .filter_map(|name| plugins.iter().position(|p| p.name() == name.as_str()))
        .collect();
    // Append any plugins not listed in axis_order at the end.
    for i in 0..plugins.len() {
        if !idxs.contains(&i) {
            idxs.push(i);
        }
    }
    idxs
}

impl App {
    pub(super) fn timeline_panel(&mut self, ctx: &egui::Context) {
        // Source bar must be registered before CentralPanel takes remaining space.
        if self.filter.show_source_bar && !self.filter.graph_horizontal {
            self.draw_source_bar_panel(ctx);
        }
        CentralPanel::default().show(ctx, |ui| {
            if self.all_sources_unchecked {
                ui.centered_and_justified(|ui| {
                    ui.label("Select sources to show timeline");
                });
            } else {
                let out = ScrollArea::both()
                    .id_salt("timeline_canvas")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.paint_timeline(ui);
                    });
                // Store scroll offset so the source bar can align (1-frame lag, imperceptible)
                let _ = out; // scroll offset read via timeline_last_origin_x instead
            }
        });
    }

    fn draw_source_bar_panel(&mut self, ctx: &egui::Context) {
        // Estimate bar height from longest visible source name.
        let font_size = 10.0_f32;
        let char_w = font_size * 0.62; // rough estimate
        let max_name_len = self
            .sources
            .iter()
            .filter(|s| self.filter.source_ids.is_empty() || self.filter.source_ids.contains(&s.id))
            .map(|s| s.name.chars().count())
            .max()
            .unwrap_or(6);
        let bar_h = (max_name_len as f32 * char_w + 24.0).clamp(32.0, 160.0);

        egui::TopBottomPanel::bottom("source_bar")
            .exact_height(bar_h)
            .show(ctx, |ui| {
                let slot_gap = self.filter.source_gap.max(5.0);
                let node_r = 7.0_f32;
                let pad = 10.0_f32;
                const TIME_AXIS_W: f32 = 56.0;
                let view_axis_total_bar: f32 = self
                    .view_plugins
                    .iter()
                    .map(|vp| vp.axis_width(&self.filter))
                    .sum();
                let slot_lo_pad =
                    pad + if self.filter.show_time_axis && !self.filter.time_axis_right {
                        TIME_AXIS_W
                    } else {
                        0.0
                    } + view_axis_total_bar;

                let painter = ui.painter();
                let rect = ui.max_rect();
                painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);

                for (src_id, &col) in &self.timeline_cache_src_lane_map {
                    // origin.x in the canvas already accounts for scroll
                    let x =
                        self.timeline_last_origin_x + slot_lo_pad + col as f32 * slot_gap + node_r;
                    if x < rect.min.x - slot_gap || x > rect.max.x + slot_gap {
                        continue;
                    }
                    let Some(src) = self.sources.iter().find(|s| s.id == *src_id) else {
                        continue;
                    };
                    let color = self
                        .timeline_cache_src_colors
                        .get(src_id)
                        .copied()
                        .unwrap_or(egui::Color32::GRAY);

                    let icon = source_icon(src.source_id.as_deref());
                    let galley = painter.ctx().fonts(|f| {
                        f.layout_no_wrap(
                            format!("{icon}{}", src.name),
                            egui::FontId::proportional(font_size),
                            color,
                        )
                    });
                    let (tw, th) = (galley.size().x, galley.size().y);
                    // angle=-PI/2 (CW): text runs top-to-bottom; pos anchors at (x, top+tw)
                    let pos = egui::pos2(x - th / 2.0, rect.min.y + 4.0 + tw);
                    let mut ts = egui::epaint::TextShape::new(pos, galley, color);
                    ts.angle = -std::f32::consts::FRAC_PI_2;
                    painter.add(ts);
                }
            });
    }

    pub(super) fn paint_timeline(&mut self, ui: &mut egui::Ui) {
        let horiz = self.filter.graph_horizontal;

        if self.data_version != self.timeline_cache_version
            || self.filter.layout_changed_vs(&self.timeline_cache_filter)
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
        let tag_by_id = crate::filter::tag_by_id(&self.tags);
        let mut sorted: Vec<(usize, &EventDoc)> = self
            .events
            .iter()
            .enumerate()
            .filter(|(_, e)| e.time.is_some() && event_visible(e, &tag_by_id, &self.filter))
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
        let filter = &self.filter;
        let visible_conns: Vec<(usize, &ConnectionDoc)> = self
            .connections
            .iter()
            .enumerate()
            .filter(|(_, c)| c.events.len() >= 2)
            .filter(|(_, c)| {
                if connection_visible(c, &tag_by_id, filter) {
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

        let compact = self.filter.compact_source_cols && !self.filter.show_source_bar;
        let asgn = if compact {
            graph_layout::assign_cols(&src_input, &orphan_rows, &conn_input)
        } else {
            // 1:1: each visible source gets its own sequential column
            let mut col = 0usize;
            let mut src_cols = std::collections::HashMap::new();
            for &id in &visible_src_ids {
                src_cols.insert(id, col);
                col += 1;
            }
            let orphan_col = if orphan_rows.is_empty() {
                None
            } else {
                let c = col;
                col += 1;
                Some(c)
            };
            let mut conn_cols = std::collections::HashMap::new();
            for (id, rows) in &conn_input {
                if !rows.is_empty() {
                    conn_cols.insert(*id, col);
                    col += 1;
                }
            }
            graph_layout::ColAssignment {
                src_cols,
                conn_cols,
                orphan_col,
                total_cols: col.max(1),
            }
        };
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

        // ── Source plugin index for canvas decorations ────────────────────────
        #[cfg(not(target_arch = "wasm32"))]
        {
            let all_plugins = crate::plugins::all();
            self.timeline_cache_src_plugin_idx = self
                .sources
                .iter()
                .filter_map(|s| {
                    s.source_id.as_deref().and_then(|sid| {
                        all_plugins
                            .iter()
                            .position(|p| p.plugin_id() == sid)
                            .map(|i| (s.id, i))
                    })
                })
                .collect();
        }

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

    /// Returns one y-offset per row (distance from content start, after header).
    /// Sorted ascending. `content_area` is the usable viewport dimension (for Spread).
    fn compute_row_offsets(&self, content_area: f32, step: f32) -> Vec<f32> {
        let n = self.timeline_cache_event_indices.len();
        if n == 0 {
            return Vec::new();
        }
        match self.filter.time_spacing {
            TimeSpacing::Constant => (0..n).map(|i| i as f32 * step).collect(),

            TimeSpacing::Spread => {
                let spread_step = if n > 1 {
                    content_area / (n - 1) as f32
                } else {
                    0.0
                };
                (0..n).map(|i| i as f32 * spread_step).collect()
            }

            TimeSpacing::Proportional => {
                let times: Vec<Option<i64>> = self
                    .timeline_cache_event_indices
                    .iter()
                    .map(|&i| {
                        self.events
                            .get(i)
                            .and_then(|e| e.time)
                            .map(|t| t.timestamp())
                    })
                    .collect();

                // Events are sorted newest-first; collect rows that have a timestamp.
                let timed: Vec<(usize, i64)> = times
                    .iter()
                    .enumerate()
                    .filter_map(|(row, ts)| ts.map(|t| (row, t)))
                    .collect();

                if timed.len() < 2 {
                    return (0..n).map(|i| i as f32 * step).collect();
                }

                let t_newest = timed[0].1; // row 0 is always the newest timed event
                let t_oldest = timed.last().unwrap().1;
                let span = (t_newest - t_oldest).max(1);
                let total = n as f32 * step; // normalise to same height as Constant

                let mut pos = vec![0.0_f32; n];
                for &(row, ts) in &timed {
                    pos[row] = (t_newest - ts) as f32 / span as f32 * total;
                }

                // Timeless events (always after all timed ones): constant spacing below.
                let last_timed_pos = pos[timed.last().unwrap().0];
                let mut untimed_i = 0u32;
                for row in 0..n {
                    if times[row].is_none() {
                        untimed_i += 1;
                        pos[row] = last_timed_pos + untimed_i as f32 * step;
                    }
                }

                // Enforce a minimum visual gap between consecutive rows so clustered
                // events never overlap. ponytail: cascade push — O(n), upgrade to
                // proper force-directed if overlap detection becomes a bottleneck.
                let min_step = step * 0.3;
                for i in 1..n {
                    if pos[i] < pos[i - 1] + min_step {
                        pos[i] = pos[i - 1] + min_step;
                    }
                }

                pos
            }
        }
    }

    fn draw_timeline(&mut self, ui: &mut egui::Ui, horiz: bool) {
        // ── Layout constants ──────────────────────────────────────────────────
        let num_slots = self.timeline_cache_total_cols;
        let has_lanes = !self.timeline_cache_visible_src_indices.is_empty()
            || !self.timeline_cache_conn_indices.is_empty();
        let orphan_col = self.timeline_cache_orphan_col;

        let slot_gap = self.filter.source_gap.max(5.0);
        const STEP_DEFAULT: f32 = 34.0;
        const STEP_WITH_THUMBS: f32 = 200.0;
        const THUMB_W: f32 = 240.0;
        const THUMB_H: f32 = 135.0;
        let step = if self.filter.show_yt_thumbnails {
            STEP_WITH_THUMBS
        } else {
            STEP_DEFAULT
        };
        let node_r = 7.0_f32;
        let pad = 10.0_f32;
        let header = if has_lanes { 80.0_f32 } else { 20.0_f32 };
        let label_gap = 8.0_f32;
        let n_events = self.timeline_cache_event_indices.len();

        let show_time_axis = self.filter.show_time_axis;
        let time_axis_right = self.filter.time_axis_right;
        let _show_star_axis = self.filter.show_star_axis && !horiz;
        // Extra x-margin in vertical mode for a left-side timestamp column.
        const TIME_AXIS_W: f32 = 56.0;
        // Sum axis widths from all active view plugins.
        let view_axis_total: f32 = if !horiz {
            self.view_plugins
                .iter()
                .map(|vp| vp.axis_width(&self.filter))
                .sum()
        } else {
            0.0
        };
        let slot_lo_pad =
            pad + if !horiz && show_time_axis && !time_axis_right {
                TIME_AXIS_W
            } else {
                0.0
            } + view_axis_total;

        // Per-row offsets along the time axis (from the content start, after header).
        let avail = if horiz {
            ui.available_size().x
        } else {
            ui.available_size().y
        };
        let content_area = (avail - header - pad).max(step);
        let row_offsets = self.compute_row_offsets(content_area, step);
        let last_offset = row_offsets.last().copied().unwrap_or(0.0);

        let is_spread = self.filter.time_spacing == TimeSpacing::Spread;

        let (canvas_w, canvas_h) = if horiz {
            let w = if is_spread {
                avail.max(120.0)
            } else {
                (pad + header + last_offset + step + 200.0).max(avail)
            };
            let h = (pad + num_slots as f32 * slot_gap + 200.0).max(120.0);
            (w, h)
        } else {
            let w = (slot_lo_pad + num_slots as f32 * slot_gap + 400.0).max(ui.available_width());
            let h = if is_spread {
                avail.max(120.0)
            } else {
                (pad + header + last_offset + step + 40.0)
                    .max(avail)
                    .max(120.0)
            };
            (w, h)
        };

        let (response, painter) =
            ui.allocate_painter(egui::vec2(canvas_w, canvas_h), egui::Sense::click());
        let origin = response.rect.min;
        self.timeline_last_origin_x = origin.x;
        let clicked = response.clicked();
        let ctrl_held = clicked && ui.input(|i| i.modifiers.ctrl);
        let click = response.interact_pointer_pos().filter(|_| clicked);
        let clip = ui.clip_rect();

        let slot_center =
            |slot: usize| -> f32 { origin.x + slot_lo_pad + slot as f32 * slot_gap + node_r };
        let row_center = |row: usize| -> f32 {
            origin.y + header + row_offsets.get(row).copied().unwrap_or(row as f32 * step)
        };
        let pt = |slot: usize, row: usize| -> egui::Pos2 {
            if horiz {
                egui::pos2(
                    origin.x + header + row_offsets.get(row).copied().unwrap_or(row as f32 * step),
                    origin.y + pad + slot as f32 * slot_gap + node_r,
                )
            } else {
                egui::pos2(slot_center(slot), row_center(row))
            }
        };

        let mut do_select: Option<(bool, Selected)> = None;
        let mut do_scroll_rect: Option<egui::Rect> = None;
        let mut do_view_action: Option<crate::plugin::ViewAction> = None;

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
            #[cfg(not(target_arch = "wasm32"))]
            let now = chrono::Utc::now();
            #[cfg(not(target_arch = "wasm32"))]
            let src_plugin_idx = &self.timeline_cache_src_plugin_idx;
            #[cfg(not(target_arch = "wasm32"))]
            let all_src_plugins = crate::plugins::all();
            #[cfg(not(target_arch = "wasm32"))]
            let global_src_plugins: Vec<&Box<dyn crate::plugin::SourcePlugin>> = all_src_plugins
                .iter()
                .filter(|p| p.decorate_global())
                .collect();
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
            let orphan_dim: f32 = if has_sel && sel_event_sources.is_some_and(|ids| !ids.is_empty())
            {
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
                // Binary search on row_offsets (sorted ascending) for viewport bounds.
                let r0 = row_offsets
                    .partition_point(|&y| y < lo.max(0.0))
                    .saturating_sub(2);
                let r1 = (row_offsets.partition_point(|&y| y <= hi) + 2).min(n_events - 1);
                (r0.min(n_events - 1), r1)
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
                        slot_lo_pad,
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
                let ev_src_cols: &[(Uuid, usize)] =
                    ev_src_cols_cache.get(row).map(Vec::as_slice).unwrap_or(&[]);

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

                #[cfg(not(target_arch = "wasm32"))]
                let plugin_node_style: Option<crate::plugin::NodeStyle> = {
                    // Source-specific style takes priority over global.
                    let src_style = ev.sources.iter().find_map(|sid| {
                        src_plugin_idx
                            .get(sid)
                            .and_then(|&pi| all_src_plugins.get(pi))
                            .and_then(|p| p.node_style(ev, &self.tags, now))
                    });
                    src_style.or_else(|| {
                        global_src_plugins
                            .iter()
                            .find_map(|p| p.node_style(ev, &self.tags, now))
                    })
                };
                #[cfg(target_arch = "wasm32")]
                let plugin_node_style: Option<crate::plugin::NodeStyle> = None;

                let fill = if is_sel {
                    Color32::WHITE
                } else if is_conflict {
                    Color32::from_rgb(180, 40, 40)
                } else {
                    plugin_node_style
                        .as_ref()
                        .and_then(|s| s.fill)
                        .unwrap_or(primary_color)
                };
                let effective_node_r =
                    node_r * plugin_node_style.as_ref().map_or(1.0, |s| s.radius_scale);
                painter.circle_filled(node_pos, effective_node_r, fill);
                if is_sel {
                    painter.circle_stroke(
                        node_pos,
                        node_r + 2.0,
                        egui::Stroke::new(2.0, Color32::LIGHT_BLUE),
                    );
                }

                // ── Source plugin decorations (e.g. aukro ended strikethrough) ─
                #[cfg(not(target_arch = "wasm32"))]
                for src_id in &ev.sources {
                    if let Some(&pi) = src_plugin_idx.get(src_id) {
                        if let Some(plugin) = all_src_plugins.get(pi) {
                            for dec in plugin.event_decorations(ev, &self.tags, now) {
                                match dec {
                                    crate::plugin::EventDecoration::Strikethrough { color } => {
                                        painter.line_segment(
                                            [
                                                egui::pos2(node_pos.x - node_r, node_pos.y),
                                                egui::pos2(node_pos.x + node_r, node_pos.y),
                                            ],
                                            egui::Stroke::new(2.0, color),
                                        );
                                    }
                                    crate::plugin::EventDecoration::Ring { width, color } => {
                                        painter.circle_stroke(
                                            node_pos,
                                            effective_node_r + width / 2.0,
                                            egui::Stroke::new(width, color),
                                        );
                                    }
                                    crate::plugin::EventDecoration::Icon { glyph, color } => {
                                        painter.text(
                                            egui::pos2(
                                                node_pos.x,
                                                node_pos.y - effective_node_r - 4.0,
                                            ),
                                            egui::Align2::CENTER_BOTTOM,
                                            glyph,
                                            egui::FontId::proportional(10.0),
                                            color,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }

                // ── Global plugin decorations (tag-driven, any event) ────────────
                #[cfg(not(target_arch = "wasm32"))]
                for plugin in &global_src_plugins {
                    for dec in plugin.event_decorations(ev, &self.tags, now) {
                        match dec {
                            crate::plugin::EventDecoration::Strikethrough { color } => {
                                painter.line_segment(
                                    [
                                        egui::pos2(node_pos.x - node_r, node_pos.y),
                                        egui::pos2(node_pos.x + node_r, node_pos.y),
                                    ],
                                    egui::Stroke::new(2.0, color),
                                );
                            }
                            crate::plugin::EventDecoration::Ring { width, color } => {
                                painter.circle_stroke(
                                    node_pos,
                                    effective_node_r + width / 2.0,
                                    egui::Stroke::new(width, color),
                                );
                            }
                            crate::plugin::EventDecoration::Icon { glyph, color } => {
                                painter.text(
                                    egui::pos2(node_pos.x, node_pos.y - effective_node_r - 4.0),
                                    egui::Align2::CENTER_BOTTOM,
                                    glyph,
                                    egui::FontId::proportional(10.0),
                                    color,
                                );
                            }
                        }
                    }
                }

                // ── View plugin row elements (star axis etc.) ─────────────────
                {
                    let view_axis_base = if view_axis_total > 0.0 {
                        origin.x
                            + pad
                            + if show_time_axis && !time_axis_right {
                                TIME_AXIS_W
                            } else {
                                0.0
                            }
                    } else {
                        0.0
                    };
                    let row_click = if do_view_action.is_none() {
                        click
                    } else {
                        None
                    };
                    let mut plugin_x = view_axis_base;
                    // Iterate plugins in axis_order sequence (empty = registration order).
                    let sorted_idxs =
                        sorted_plugin_indices(&self.view_plugins, &self.filter.axis_order);
                    for idx in sorted_idxs {
                        let vp = &self.view_plugins[idx];
                        let w = vp.axis_width(&self.filter);
                        let vctx = crate::plugin::ViewDrawCtx {
                            ev,
                            tags: &self.tags,
                            node_pos,
                            node_r,
                            axis_x: if w > 0.0 { plugin_x } else { 0.0 },
                            axis_w: w,
                            click: row_click,
                        };
                        if w > 0.0 {
                            // Clip painter to this column so text can't overflow into adjacent columns.
                            let col_clip = egui::Rect::from_min_max(
                                egui::pos2(plugin_x, clip.min.y),
                                egui::pos2(plugin_x + w, clip.max.y),
                            );
                            let clipped = painter.with_clip_rect(col_clip);
                            if let Some(action) = vp.draw_row(&clipped, vctx) {
                                if do_view_action.is_none() {
                                    do_view_action = Some(action);
                                }
                            }
                            plugin_x += w;
                        } else {
                            let _ = vp.draw_row(&painter, vctx);
                        }
                    }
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
                    // After 90° CCW rotation the text extends LEFT from label_pos.x,
                    // so shift right by half the (rotated) width to centre on the node.
                    (
                        egui::pos2(node_pos.x + text_size.y / 2.0, label_y),
                        std::f32::consts::FRAC_PI_2,
                    )
                } else {
                    let label_x = slot_center(rightmost_col) + node_r + label_gap;
                    (egui::pos2(label_x, node_pos.y - 7.0), 0.0)
                };
                // 90° CCW: rotated bounding box extends to the LEFT and DOWN from label_pos.
                let bg_rect = if horiz {
                    egui::Rect::from_min_size(
                        egui::pos2(label_pos.x - text_size.y, label_pos.y),
                        egui::vec2(text_size.y, text_size.x),
                    )
                } else {
                    egui::Rect::from_min_size(label_pos, text_size)
                }
                .expand(2.0);
                painter.rect_filled(bg_rect, 2.0, Color32::from_gray(20));
                let mut ts = egui::epaint::TextShape::new(label_pos, galley, text_color);
                ts.angle = label_angle;
                painter.add(ts);

                // Click on label (use same corrected bounds as bg_rect)
                if let Some(pos) = click {
                    let label_rect = if horiz {
                        egui::Rect::from_min_size(
                            egui::pos2(label_pos.x - text_size.y, label_pos.y),
                            egui::vec2(text_size.y, text_size.x),
                        )
                    } else {
                        egui::Rect::from_min_size(label_pos, text_size)
                    };
                    if label_rect.contains(pos) {
                        do_select = Some((ctrl_held, Selected::Event(ev_id)));
                    }
                }

                // ── YouTube thumbnail (vertical mode only) ───────────────────
                #[cfg(not(target_arch = "wasm32"))]
                if self.filter.show_yt_thumbnails && !horiz {
                    let thumb_url: Option<String> = global_src_plugins
                        .iter()
                        .find_map(|p| p.event_thumbnail_url(ev, &self.tags));

                    if let Some(url) = thumb_url {
                        let label_x = slot_center(rightmost_col) + node_r + label_gap;
                        let thumb_rect = egui::Rect::from_min_size(
                            egui::pos2(label_x, node_pos.y + 20.0),
                            egui::vec2(THUMB_W, THUMB_H),
                        );

                        // Upgrade Ready → Loaded (TextureHandle must live on main thread).
                        {
                            let mut pending = self.thumbnail_pending.lock().unwrap();
                            if let Some(ThumbnailPending::Ready { w, h, bytes }) =
                                pending.remove(&url)
                            {
                                let color_image = egui::ColorImage::from_rgba_unmultiplied(
                                    [w as usize, h as usize],
                                    &bytes,
                                );
                                let handle = painter.ctx().load_texture(
                                    &url,
                                    color_image,
                                    Default::default(),
                                );
                                self.thumbnail_handles.insert(url.clone(), handle);
                            }
                        }

                        if let Some(handle) = self.thumbnail_handles.get(&url) {
                            painter.image(
                                handle.id(),
                                thumb_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                egui::Color32::WHITE,
                            );
                            // Click on thumbnail → open YouTube video.
                            if let Some(pos) = click {
                                if thumb_rect.contains(pos) {
                                    let tag_map: std::collections::HashMap<_, _> =
                                        self.tags.iter().map(|t| (t.id, t)).collect();
                                    let yt_url = ev.info.tags.iter().find_map(|tid| {
                                        let t = tag_map.get(tid)?;
                                        let full = t.full_name_with(&tag_map);
                                        let vid = full.strip_prefix("youtube::video::")?;
                                        if vid.is_empty() {
                                            return None;
                                        }
                                        Some(format!("https://youtube.com/watch?v={vid}"))
                                    });
                                    if let Some(open_url) = yt_url {
                                        painter.ctx().open_url(egui::OpenUrl {
                                            url: open_url,
                                            new_tab: true,
                                        });
                                    }
                                }
                            }
                        } else {
                            // Not loaded yet — ensure fetch is queued.
                            let mut pending = self.thumbnail_pending.lock().unwrap();
                            if !pending.contains_key(&url) {
                                pending.insert(url.clone(), ThumbnailPending::Fetching);
                                let pending_arc = std::sync::Arc::clone(&self.thumbnail_pending);
                                let url_clone = url.clone();
                                let egui_ctx = painter.ctx().clone();
                                std::thread::spawn(move || {
                                    let result = fetch_thumbnail_bytes(&url_clone);
                                    let mut p = pending_arc.lock().unwrap();
                                    match result {
                                        Ok((w, h, bytes)) => {
                                            p.insert(
                                                url_clone,
                                                ThumbnailPending::Ready { w, h, bytes },
                                            );
                                        }
                                        Err(_) => {
                                            p.insert(url_clone, ThumbnailPending::Failed);
                                        }
                                    }
                                    egui_ctx.request_repaint();
                                });
                            }
                            // Placeholder while loading.
                            painter.rect_filled(thumb_rect, 2.0, egui::Color32::from_gray(40));
                        }
                    }
                }

                // ── YouTube thumbnail – web path ──────────────────────────────
                #[cfg(target_arch = "wasm32")]
                if self.filter.show_yt_thumbnails && !horiz {
                    let tag_map: std::collections::HashMap<_, _> =
                        self.tags.iter().map(|t| (t.id, t)).collect();
                    let thumb_url: Option<String> = ev.info.tags.iter().find_map(|tid| {
                        let t = tag_map.get(tid)?;
                        let full = t.full_name_with(&tag_map);
                        let vid = full.strip_prefix("youtube::video::")?;
                        if vid.is_empty() { return None; }
                        Some(format!("https://img.youtube.com/vi/{vid}/mqdefault.jpg"))
                    });

                    if let Some(url) = thumb_url {
                        let label_x = slot_center(rightmost_col) + node_r + label_gap;
                        let thumb_rect = egui::Rect::from_min_size(
                            egui::pos2(label_x, node_pos.y + 20.0),
                            egui::vec2(THUMB_W, THUMB_H),
                        );

                        // Upgrade Ready → Loaded (TextureHandle must live on main thread).
                        {
                            let mut pending = self.thumbnail_pending.lock().unwrap();
                            if let Some(ThumbnailPending::Ready { w, h, bytes }) =
                                pending.remove(&url)
                            {
                                let color_image = egui::ColorImage::from_rgba_unmultiplied(
                                    [w as usize, h as usize],
                                    &bytes,
                                );
                                let handle = painter.ctx().load_texture(
                                    &url,
                                    color_image,
                                    Default::default(),
                                );
                                self.thumbnail_handles.insert(url.clone(), handle);
                            }
                        }

                        if let Some(handle) = self.thumbnail_handles.get(&url) {
                            painter.image(
                                handle.id(),
                                thumb_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                egui::Color32::WHITE,
                            );
                            if let Some(pos) = click {
                                if thumb_rect.contains(pos) {
                                    let yt_url = ev.info.tags.iter().find_map(|tid| {
                                        let t = tag_map.get(tid)?;
                                        let full = t.full_name_with(&tag_map);
                                        let vid = full.strip_prefix("youtube::video::")?;
                                        if vid.is_empty() { return None; }
                                        Some(format!("https://youtube.com/watch?v={vid}"))
                                    });
                                    if let Some(open_url) = yt_url {
                                        painter.ctx().open_url(egui::OpenUrl {
                                            url: open_url,
                                            new_tab: true,
                                        });
                                    }
                                }
                            }
                        } else {
                            // Not loaded yet — ensure fetch is queued.
                            let mut pending = self.thumbnail_pending.lock().unwrap();
                            if !pending.contains_key(&url) {
                                pending.insert(url.clone(), ThumbnailPending::Fetching);
                                let pending_arc = std::sync::Arc::clone(&self.thumbnail_pending);
                                let url_clone = url.clone();
                                let egui_ctx = painter.ctx().clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    let result = fetch_thumbnail_bytes_web(&url_clone).await;
                                    let mut p = pending_arc.lock().unwrap();
                                    match result {
                                        Ok((w, h, bytes)) => {
                                            p.insert(url_clone, ThumbnailPending::Ready { w, h, bytes });
                                        }
                                        Err(_) => {
                                            p.insert(url_clone, ThumbnailPending::Failed);
                                        }
                                    }
                                    egui_ctx.request_repaint();
                                });
                            }
                            // Placeholder while loading.
                            painter.rect_filled(thumb_rect, 2.0, egui::Color32::from_gray(40));
                        }
                    }
                }

                // ── Time axis label ───────────────────────────────────────────
                if show_time_axis {
                    if let Some(ts) = ev.time {
                        let time_str = {
                            let mut buf = String::new();
                            if std::fmt::write(
                                &mut buf,
                                format_args!("{}", ts.format(&self.filter.time_format)),
                            )
                            .is_ok()
                            {
                                buf
                            } else {
                                ts.format("%Y-%m-%d").to_string()
                            }
                        };
                        let tc = Color32::from_gray(130);
                        if horiz {
                            // Vertical mode is x=time; for horizontal, x=time too.
                            let tx = origin.x
                                + header
                                + row_offsets.get(row).copied().unwrap_or(row as f32 * step);
                            let ty = if time_axis_right {
                                origin.y + canvas_h - 14.0
                            } else {
                                origin.y + 4.0
                            };
                            painter.text(
                                egui::pos2(tx, ty),
                                egui::Align2::CENTER_TOP,
                                &time_str,
                                FontId::proportional(9.0),
                                tc,
                            );
                        } else {
                            let ty = row_center(row);
                            let (tx, align) = if time_axis_right {
                                (
                                    origin.x
                                        + slot_lo_pad
                                        + num_slots as f32 * slot_gap
                                        + node_r
                                        + label_gap * 2.0,
                                    egui::Align2::LEFT_CENTER,
                                )
                            } else {
                                (
                                    origin.x + slot_lo_pad - label_gap,
                                    egui::Align2::RIGHT_CENTER,
                                )
                            };
                            painter.text(
                                egui::pos2(tx, ty),
                                align,
                                &time_str,
                                FontId::proportional(9.0),
                                tc,
                            );
                        }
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

        // ── View plugin action ────────────────────────────────────────────────
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(action) = do_view_action {
            match action {
                crate::plugin::ViewAction::ToggleTag { event_id, tag_path } => {
                    if let Some(tag_id) = self.find_or_create_tag_path(&tag_path) {
                        self.update_event_tags(event_id, |ev| {
                            if !ev.info.tags.insert(tag_id) {
                                ev.info.tags.remove(&tag_id);
                            }
                        });
                    }
                }
                crate::plugin::ViewAction::RemoveTag { event_id, tag_path } => {
                    if let Some(tag_id) = self.find_or_create_tag_path(&tag_path) {
                        self.update_event_tags(event_id, |ev| {
                            ev.info.tags.remove(&tag_id);
                        });
                    }
                }
            }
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

/// Async thumbnail fetch for WASM — uses browser fetch, decodes with the `image` crate.
#[cfg(target_arch = "wasm32")]
async fn fetch_thumbnail_bytes_web(url: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let resp = gloo_net::http::Request::get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let buf = resp.binary().await.map_err(|e| e.to_string())?;
    let img = image::load_from_memory(&buf).map_err(|e| e.to_string())?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

/// Fetches and JPEG-decodes a thumbnail URL. Returns (width, height, RGBA bytes).
#[cfg(not(target_arch = "wasm32"))]
fn fetch_thumbnail_bytes(url: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let mut reader = ureq::get(url)
        .call()
        .map_err(|e| e.to_string())?
        .into_reader();
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut buf).map_err(|e| e.to_string())?;
    let img = image::load_from_memory(&buf).map_err(|e| e.to_string())?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::*;

    #[test]
    #[ignore] // run manually: cargo test probe_thumbnail -- --ignored --nocapture
    fn probe_thumbnail() {
        let url = "https://img.youtube.com/vi/dQw4w9WgXcQ/mqdefault.jpg";
        match fetch_thumbnail_bytes(url) {
            Ok((w, h, bytes)) => {
                println!("OK: {w}x{h}, {} bytes RGBA", bytes.len());
            }
            Err(e) => panic!("fetch_thumbnail_bytes failed: {e}"),
        }
    }
}
