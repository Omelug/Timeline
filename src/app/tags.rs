use super::*;
use std::collections::HashMap;

const MAX_RENDERED: usize = 300;

/// One visible row of the hierarchical tag tree in the Tags panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagTreeRow {
    pub id: Uuid,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
}

/// Resolve each tag's parent ID from its `prefix` chain. Missing prefix entries are
/// skipped; malformed self-referencing/cyclic prefixes break the cycle by making the
/// affected tag a root so building/rendering the tree always terminates.
pub(super) fn tag_parent_map(tags: &[TagDoc]) -> HashMap<Uuid, Option<Uuid>> {
    let by_id: HashMap<Uuid, &TagDoc> = tags.iter().map(|t| (t.id, t)).collect();
    let mut result = HashMap::with_capacity(tags.len());
    for tag in tags {
        let mut parent = None;
        for pid in tag.prefix.iter().rev() {
            if *pid == tag.id || !by_id.contains_key(pid) {
                continue;
            }
            // Walk up from the candidate parent; if we reach this tag (or loop
            // somewhere else), attaching it here would create a cycle.
            let mut cur = Some(*pid);
            let mut seen = HashSet::new();
            let mut cycle = false;
            while let Some(cid) = cur {
                if cid == tag.id || !seen.insert(cid) {
                    cycle = true;
                    break;
                }
                cur = by_id
                    .get(&cid)
                    .and_then(|p| p.prefix.iter().rev().find(|pid| by_id.contains_key(pid)).copied())
                    .filter(|pid| *pid != cid);
            }
            if !cycle {
                parent = Some(*pid);
                break;
            }
        }
        result.insert(tag.id, parent);
    }
    result
}

fn sibling_sort_key(tag: &TagDoc) -> (String, Uuid) {
    (tag.name.to_lowercase(), tag.id)
}

/// Build the visible tree rows in DFS order, ordering siblings alphabetically
/// (case-insensitive) — tag priority `order` is intentionally ignored here.
/// `matched` contains the tags that match the current search query (`None` = no
/// search, include everything); when present, ancestors of matched tags are included
/// as context. `force_expand` keeps every branch open while searching. Collapsed
/// nodes hide their descendants.
pub(super) fn build_tag_tree(
    tags: &[TagDoc],
    matched: Option<&HashSet<Uuid>>,
    collapsed: &HashSet<Uuid>,
    force_expand: bool,
) -> Vec<TagTreeRow> {
    let by_id: HashMap<Uuid, &TagDoc> = tags.iter().map(|t| (t.id, t)).collect();
    let parents = tag_parent_map(tags);

    let mut children: HashMap<Option<Uuid>, Vec<Uuid>> = HashMap::new();
    for tag in tags {
        if by_id.contains_key(&tag.id) {
            children
                .entry(parents.get(&tag.id).copied().flatten())
                .or_default()
                .push(tag.id);
        }
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| sibling_sort_key(by_id[a]).cmp(&sibling_sort_key(by_id[b])));
    }

    let mut included: HashSet<Uuid> = HashSet::new();
    match matched {
        None => included.extend(tags.iter().map(|t| t.id)),
        Some(matches) => {
            for id in matches {
                if !by_id.contains_key(id) {
                    continue;
                }
                let mut cur = Some(*id);
                while let Some(cid) = cur {
                    if !included.insert(cid) {
                        break;
                    }
                    cur = parents.get(&cid).copied().flatten();
                }
            }
        }
    }

    fn emit(
        id: Uuid,
        depth: usize,
        children: &HashMap<Option<Uuid>, Vec<Uuid>>,
        included: &HashSet<Uuid>,
        collapsed: &HashSet<Uuid>,
        force_expand: bool,
        visited: &mut HashSet<Uuid>,
        out: &mut Vec<TagTreeRow>,
    ) {
        if !included.contains(&id) || !visited.insert(id) {
            return;
        }
        let kids = children.get(&Some(id));
        let has_children = kids.is_some_and(|list| list.iter().any(|c| included.contains(c)));
        let expanded = has_children && (force_expand || !collapsed.contains(&id));
        out.push(TagTreeRow {
            id,
            depth,
            has_children,
            expanded,
        });
        if expanded {
            if let Some(list) = kids {
                for &child in list {
                    if included.contains(&child) {
                        emit(
                            child,
                            depth + 1,
                            children,
                            included,
                            collapsed,
                            force_expand,
                            visited,
                            out,
                        );
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut visited = HashSet::new();
    if let Some(roots) = children.get(&None) {
        for &root in roots {
            emit(
                root,
                0,
                &children,
                &included,
                collapsed,
                force_expand,
                &mut visited,
                &mut out,
            );
        }
    }
    out
}

impl App {
    pub(super) fn tags_panel(&mut self, ctx: &egui::Context) {
        let ctrl = ctx.input(|i| i.modifiers.ctrl);
        let shift = ctx.input(|i| i.modifiers.shift);
        let no_focus = !ctx.memory(|m| m.focused().is_some());

        // Rebuild only when data changes — avoids per-frame clone/sort/count
        if self.tags_cache_version != self.data_version {
            let mut sorted = self.tags.clone();
            sorted.sort_by_key(|t| t.order);

            let tag_by_id: HashMap<Uuid, &TagDoc> = sorted.iter().map(|t| (t.id, t)).collect();

            let mut tag_event_counts: HashMap<Uuid, usize> = HashMap::new();
            let mut tag_conn_counts: HashMap<Uuid, usize> = HashMap::new();
            for e in &self.events {
                for id in &e.info.tags {
                    *tag_event_counts.entry(*id).or_default() += 1;
                }
            }
            for c in &self.connections {
                for id in &c.info.tags {
                    *tag_conn_counts.entry(*id).or_default() += 1;
                }
            }

            self.tags_cache = sorted
                .iter()
                .map(|t| {
                    let mut parts: Vec<&str> = t
                        .prefix
                        .iter()
                        .filter_map(|pid| tag_by_id.get(pid).map(|p| p.name.as_str()))
                        .collect();
                    parts.push(&t.name);
                    let full = parts.join("::");
                    (
                        t.id,
                        full,
                        t.bg_color,
                        t.text_color,
                        *tag_event_counts.get(&t.id).unwrap_or(&0),
                        *tag_conn_counts.get(&t.id).unwrap_or(&0),
                    )
                })
                .collect();
            self.tags_cache_index = self
                .tags_cache
                .iter()
                .enumerate()
                .map(|(i, e)| (e.0, i))
                .collect();
            self.tags_cache_version = self.data_version;
        }

        // Cache filtered rows/list for the current search, view mode and collapse state.
        if self.tags_view_cache_version != self.data_version
            || self.tags_view_cache_query != self.tag_search
            || self.tags_view_cache_tree != self.tag_view_tree
            || self.tags_view_cache_collapsed != self.tag_tree_collapsed
        {
            let query = self.tag_search.to_lowercase();
            let query_active = !query.is_empty();
            let matched: Option<HashSet<Uuid>> = if query_active {
                Some(
                    self.tags_cache
                        .iter()
                        .filter(|(_, full, ..)| full.to_lowercase().contains(&query))
                        .map(|(id, ..)| *id)
                        .collect(),
                )
            } else {
                None
            };
            if self.tag_view_tree {
                let rows = build_tag_tree(
                    &self.tags,
                    matched.as_ref(),
                    &self.tag_tree_collapsed,
                    query_active,
                );
                self.tags_view_cache_ordered_ids = rows.iter().map(|r| r.id).collect();
                self.tags_view_cache_tree_rows = rows;
                self.tags_view_cache_list_ids = Vec::new();
            } else {
                let list_ids: Vec<Uuid> = self
                    .tags_cache
                    .iter()
                    .filter(|(_, full, ..)| {
                        !query_active || full.to_lowercase().contains(&query)
                    })
                    .map(|(id, ..)| *id)
                    .collect();
                self.tags_view_cache_tree_rows = Vec::new();
                self.tags_view_cache_ordered_ids = list_ids.clone();
                self.tags_view_cache_list_ids = list_ids;
            }
            self.tags_view_cache_version = self.data_version;
            self.tags_view_cache_query = self.tag_search.clone();
            self.tags_view_cache_tree = self.tag_view_tree;
            self.tags_view_cache_collapsed = self.tag_tree_collapsed.clone();
        }

        let tree_view = self.tag_view_tree;
        let tree_rows = std::mem::take(&mut self.tags_view_cache_tree_rows);
        let list_ids = std::mem::take(&mut self.tags_view_cache_list_ids);
        let ordered_ids = std::mem::take(&mut self.tags_view_cache_ordered_ids);
        let tags_cache = std::mem::take(&mut self.tags_cache);
        let tags_cache_index = std::mem::take(&mut self.tags_cache_index);
        let total_visible = if tree_view {
            tree_rows.len()
        } else {
            list_ids.len()
        };

        let mut do_edit: Option<Uuid> = None;
        let mut do_save: Option<Uuid> = None;
        let mut do_cancel = false;
        let mut do_delete: Vec<Uuid> = Vec::new();
        let mut do_toggle_collapse: Vec<Uuid> = Vec::new();

        if no_focus && ctrl && ctx.input(|i| i.key_pressed(egui::Key::A)) {
            if let Some(&first) = ordered_ids.first() {
                self.tag_panel_sel.primary = Some(first);
                self.tag_panel_sel.extra = ordered_ids[1..].iter().copied().collect();
            }
        }
        if no_focus
            && self.tag_panel_sel.count() > 0
            && ctx
                .input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
        {
            do_delete = self.tag_panel_sel.all_selected().collect();
        }

        // Keyboard navigation: ↑/↓ select neighboring visible rows; ←/→ collapse/expand
        // the selected node's subtree in tree view. Ignore while a text field is focused.
        if !ctx.wants_keyboard_input() {
            let (up, down, left, right) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                )
            });
            if (up || down) && !ordered_ids.is_empty() {
                let cur = self
                    .tag_panel_sel
                    .primary
                    .and_then(|id| ordered_ids.iter().position(|x| *x == id));
                let next = match (cur, down, up) {
                    (Some(i), true, _) => (i + 1).min(ordered_ids.len() - 1),
                    (Some(i), _, true) => i.saturating_sub(1),
                    (None, true, _) => 0,
                    (None, _, true) => ordered_ids.len() - 1,
                    _ => unreachable!(),
                };
                if cur != Some(next) {
                    let id = ordered_ids[next];
                    self.tag_panel_sel.primary = Some(id);
                    self.tag_panel_sel.extra.clear();
                    self.scroll_to_tag = Some(id);
                }
            }
            if tree_view && (left || right) {
                if let Some(sel) = self.tag_panel_sel.primary
                    && tree_rows.iter().any(|r| r.id == sel && r.has_children)
                {
                    if right {
                        self.tag_tree_collapsed.remove(&sel);
                    }
                    if left {
                        self.tag_tree_collapsed.insert(sel);
                    }
                }
            }
        }

        CentralPanel::default().show(ctx, |ui| {
            ui.heading("Tags");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.tag_search)
                        .hint_text("Search…")
                        .desired_width(240.0),
                );
                let toggle_label = if self.tag_view_tree { "Tree" } else { "List" };
                ui.toggle_value(&mut self.tag_view_tree, toggle_label)
                    .on_hover_text("Switch between alphabetical tree and sorted list");
            });
            if tree_view {
                ui.label(
                    egui::RichText::new("Tree view — alphabetical by hierarchy.")
                        .weak()
                        .small(),
                );
            } else {
                ui.label(
                    egui::RichText::new("Sorted list — lowest → highest priority. Bottom tag wins.")
                        .weak()
                        .small(),
                );
            }

            let sel_count = self.tag_panel_sel.count();
            if sel_count > 0 {
                ui.horizontal(|ui| {
                    ui.label(format!("{sel_count} selected"));
                    if ui.small_button("🗑 Delete").clicked() {
                        do_delete = self.tag_panel_sel.all_selected().collect();
                    }
                    if ui.small_button("Clear").clicked() {
                        self.tag_panel_sel.clear();
                    }
                });
            }
            ui.separator();

            let capped = total_visible.min(MAX_RENDERED);

            ScrollArea::vertical().show(ui, |ui| {
                if tree_view {
                    for row in &tree_rows[..capped] {
                        let Some(&cache_idx) = tags_cache_index.get(&row.id) else {
                            continue;
                        };
                        let entry = &tags_cache[cache_idx];
                        let (id, full, bg_col, tc_col, event_count, conn_count) =
                            (&entry.0, &entry.1, entry.2, entry.3, entry.4, entry.5);
                        let is_sel = self.tag_panel_sel.is_sel(*id);

                        ui.horizontal(|ui| {
                            ui.add_space(row.depth as f32 * 14.0);
                            if row.has_children {
                                let arrow = if row.expanded { "▾" } else { "▸" };
                                if ui
                                    .add(egui::Button::new(arrow).frame(false))
                                    .on_hover_text(if row.expanded {
                                        "Collapse"
                                    } else {
                                        "Expand"
                                    })
                                    .clicked()
                                {
                                    do_toggle_collapse.push(*id);
                                }
                            } else {
                                ui.add_space(14.0);
                            }
                            let leaf = full.rsplit("::").next().unwrap_or(full.as_str());
                            let mut rich = egui::RichText::new(leaf);
                            if let Some(c) = bg_col {
                                rich = rich.background_color(Color32::from_rgb(c[0], c[1], c[2]));
                            }
                            if let Some(c) = tc_col {
                                rich = rich.color(Color32::from_rgb(c[0], c[1], c[2]));
                            }
                            let resp = ui
                                .selectable_label(is_sel, rich)
                                .on_hover_text(full.as_str());
                            if resp.clicked() {
                                self.tag_panel_sel.click(*id, ctrl, shift, &ordered_ids);
                            }
                            if resp.double_clicked() {
                                self.filter.tag_query = full.clone();
                                self.active_tab = Tab::File;
                            }
                            if self.scroll_to_tag == Some(*id) {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                            ui.weak(format!("({event_count}E {conn_count}C)"));
                        });
                    }
                } else {
                    for id in &list_ids[..capped] {
                        let Some(&cache_idx) = tags_cache_index.get(id) else {
                            continue;
                        };
                        let entry = &tags_cache[cache_idx];
                        let (id, full, bg_col, tc_col, event_count, conn_count) =
                            (&entry.0, &entry.1, entry.2, entry.3, entry.4, entry.5);
                        let is_editing = self.tag_edit_id == Some(*id);
                        let is_sel = self.tag_panel_sel.is_sel(*id);

                        ui.horizontal(|ui| {
                            let mut rich = egui::RichText::new(full.as_str());
                            if let Some(c) = bg_col {
                                rich = rich.background_color(Color32::from_rgb(c[0], c[1], c[2]));
                            }
                            if let Some(c) = tc_col {
                                rich = rich.color(Color32::from_rgb(c[0], c[1], c[2]));
                            }
                            let resp = ui.selectable_label(is_sel, rich);
                            if resp.clicked() {
                                self.tag_panel_sel.click(*id, ctrl, shift, &ordered_ids);
                            }
                            if resp.double_clicked() {
                                self.filter.tag_query = full.clone();
                                self.active_tab = Tab::File;
                            }
                            if self.scroll_to_tag == Some(*id) {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                            ui.weak(format!("({event_count}E {conn_count}C)"));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .selectable_label(is_editing, "✏")
                                        .on_hover_text("Style")
                                        .clicked()
                                    {
                                        if is_editing {
                                            do_cancel = true;
                                        } else {
                                            do_edit = Some(*id);
                                        }
                                    }
                                    if ui
                                        .small_button("🗑")
                                        .on_hover_text("Delete")
                                        .clicked()
                                    {
                                        do_delete.push(*id);
                                    }
                                },
                            );
                        });

                        if is_editing {
                            ui.indent(("tag_edit", *id), |ui| {
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.tag_edit_use_bg, "Background:");
                                    if self.tag_edit_use_bg {
                                        let mut c32 = Color32::from_rgb(
                                            self.tag_edit_bg[0],
                                            self.tag_edit_bg[1],
                                            self.tag_edit_bg[2],
                                        );
                                        ui.color_edit_button_srgba(&mut c32);
                                        self.tag_edit_bg = [c32.r(), c32.g(), c32.b()];
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut self.tag_edit_use_text, "Text:");
                                    if self.tag_edit_use_text {
                                        let mut c32 = Color32::from_rgb(
                                            self.tag_edit_text[0],
                                            self.tag_edit_text[1],
                                            self.tag_edit_text[2],
                                        );
                                        ui.color_edit_button_srgba(&mut c32);
                                        self.tag_edit_text = [c32.r(), c32.g(), c32.b()];
                                    }
                                });
                                ui.horizontal(|ui| {
                                    if ui.button("Save").clicked() {
                                        do_save = Some(*id);
                                    }
                                    if ui.button("Cancel").clicked() {
                                        do_cancel = true;
                                    }
                                    if ui.button("Clear").clicked() {
                                        self.tag_edit_use_bg = false;
                                        self.tag_edit_use_text = false;
                                        do_save = Some(*id);
                                    }
                                });
                            });
                        }
                    }
                }

                if total_visible > MAX_RENDERED {
                    ui.separator();
                    ui.weak(format!(
                        "Showing {MAX_RENDERED} of {total_visible} — refine search to see more"
                    ));
                }
            });
        });

        self.tags_view_cache_tree_rows = tree_rows;
        self.tags_view_cache_list_ids = list_ids;
        self.tags_view_cache_ordered_ids = ordered_ids;
        self.tags_cache = tags_cache;
        self.tags_cache_index = tags_cache_index;

        self.scroll_to_tag = None;
        for id in do_toggle_collapse {
            if !self.tag_tree_collapsed.remove(&id) {
                self.tag_tree_collapsed.insert(id);
            }
        }
        if let Some(id) = do_edit {
            if let Some(t) = self.tags.iter().find(|t| t.id == id) {
                self.tag_edit_id = Some(id);
                self.tag_edit_use_bg = t.bg_color.is_some();
                self.tag_edit_bg = t.bg_color.unwrap_or([80, 80, 80]);
                self.tag_edit_use_text = t.text_color.is_some();
                self.tag_edit_text = t.text_color.unwrap_or([220, 220, 220]);
            }
        }
        if do_cancel {
            self.tag_edit_id = None;
        }
        if let Some(id) = do_save {
            let bg = self.tag_edit_use_bg.then_some(self.tag_edit_bg);
            let tc = self.tag_edit_use_text.then_some(self.tag_edit_text);
            if let Some(mut doc) = self.store.load_tags().into_iter().find(|t| t.id == id) {
                doc.bg_color = bg;
                doc.text_color = tc;
                self.store.save_tag(&doc);
            }
            self.tag_edit_id = None;
            self.reload();
        }
        if !do_delete.is_empty() {
            self.delete_tags(do_delete);
            self.tag_panel_sel.clear();
        }
    }
}
