use super::*;
use crate::keybinds::Keybind;

const PICKER_ERROR_FILL: (u8, u8, u8, u8) = (180, 0, 0, 80);
const PICKER_WIDTH: f32 = 180.0;
const TAG_PICKER_WIDTH: f32 = 140.0;
const TAG_SUGGEST_MAX_HEIGHT: f32 = 80.0;

pub(super) fn picker_fill(no_match: bool) -> Color32 {
    if no_match {
        Color32::from_rgba_unmultiplied(
            PICKER_ERROR_FILL.0,
            PICKER_ERROR_FILL.1,
            PICKER_ERROR_FILL.2,
            PICKER_ERROR_FILL.3,
        )
    } else {
        Color32::TRANSPARENT
    }
}

/// Sorted (oldest-first) `(id, name)` choices used by event pickers.
pub(super) fn sorted_event_choices(events: &[EventDoc], exclude: Option<Uuid>) -> Vec<(Uuid, String)> {
    let mut evs: Vec<&EventDoc> = events
        .iter()
        .filter(|e| Some(e.info.id) != exclude)
        .collect();
    evs.sort_by_key(|e| (e.time.is_none(), e.time));
    evs.iter().map(|e| (e.info.id, e.info.name.clone())).collect()
}

fn handle_cursor_keys(ui: &egui::Ui, cursor: &mut Option<usize>, n: usize) {
    if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
        *cursor = Some(cursor.map_or(0, |c| (c + 1).min(n - 1)));
    }
    if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
        *cursor = Some(cursor.map_or(0, |c| c.saturating_sub(1)));
    }
}

/// Shared autocomplete field + suggestion list for `(Uuid, String)` choices.
/// Returns the chosen id when confirmed with Enter or a click.
#[allow(clippy::too_many_arguments)]
pub(super) fn pair_picker(
    ui: &mut egui::Ui,
    search: &mut String,
    cursor: &mut Option<usize>,
    hint: &str,
    id_salt: &str,
    max_height: f32,
    candidates: &[(Uuid, String)],
) -> Option<Uuid> {
    let q = search.to_lowercase();
    let avail: Vec<(Uuid, &str)> = candidates
        .iter()
        .filter(|(_, n)| q.is_empty() || n.to_lowercase().contains(&q))
        .map(|(id, n)| (*id, n.as_str()))
        .collect();
    let no_match = !q.is_empty() && avail.is_empty();
    let fill = picker_fill(no_match);
    let te = egui::Frame::none().fill(fill).show(ui, |ui| {
        ui.add(egui::TextEdit::singleline(search)
            .hint_text(hint)
            .desired_width(PICKER_WIDTH))
    }).inner;
    if te.changed() {
        *cursor = None;
    }
    if te.has_focus() && !avail.is_empty() {
        handle_cursor_keys(ui, cursor, avail.len());
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some((id, _)) = cursor.and_then(|c| avail.get(c)) {
                let chosen = *id;
                *cursor = None;
                return Some(chosen);
            }
        }
    }
    let cur = *cursor;
    let mut chosen = None;
    ScrollArea::vertical().max_height(max_height).id_salt(id_salt).show(ui, |ui| {
        for (i, (id, label)) in avail.iter().enumerate() {
            if ui.selectable_label(cur == Some(i), *label).clicked() {
                chosen = Some(*id);
            }
        }
    });
    if chosen.is_some() {
        *cursor = None;
    }
    chosen
}

pub(super) struct TagEditResult {
    pub remove: Option<Uuid>,
    pub add: Option<String>,
}

/// Renders the existing tags, the tag input (with `+`/Enter confirmation and
/// `↑↓` suggestion navigation) and the suggestion list.
pub(super) fn tag_editor(
    ui: &mut egui::Ui,
    existing: &HashSet<Uuid>,
    all_tags: &[TagDoc],
    input: &mut String,
    cursor: &mut Option<usize>,
    id_salt: &str,
) -> TagEditResult {
    let mut result = TagEditResult { remove: None, add: None };

    let mut tag_display: Vec<(Uuid, String)> = existing
        .iter()
        .copied()
        .filter_map(|tid| {
            all_tags
                .iter()
                .find(|t| t.id == tid)
                .map(|t| (tid, t.full_name(all_tags)))
        })
        .collect();
    tag_display.sort_by(|a, b| a.1.cmp(&b.1));
    for (tid, tname) in &tag_display {
        ui.horizontal(|ui| {
            ui.label(tname);
            if ui.small_button("-").clicked() {
                result.remove = Some(*tid);
            }
        });
    }

    let (te, btn_clicked) = ui.horizontal(|ui| {
        let te = ui.add(egui::TextEdit::singleline(input)
            .hint_text("tag or a::b::c")
            .desired_width(TAG_PICKER_WIDTH));
        (te, ui.small_button("+").clicked())
    }).inner;
    if te.changed() {
        *cursor = None;
    }

    let suggestions: Vec<String> = if !input.is_empty() {
        let q = input.to_lowercase();
        all_tags
            .iter()
            .filter(|t| !existing.contains(&t.id) && t.full_name(all_tags).to_lowercase().contains(&q))
            .map(|t| t.full_name(all_tags))
            .collect()
    } else {
        vec![]
    };
    let n = suggestions.len();
    if cursor.is_some_and(|c| c >= n) {
        *cursor = None;
    }
    if te.has_focus() && n > 0 {
        handle_cursor_keys(ui, cursor, n);
    }
    let enter = te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if (enter || btn_clicked) && !input.is_empty() {
        let chosen = cursor
            .and_then(|c| suggestions.get(c).cloned())
            .unwrap_or_else(|| std::mem::take(input));
        input.clear();
        *cursor = None;
        result.add = Some(chosen);
    }
    if n > 0 {
        let cur = *cursor;
        ScrollArea::vertical()
            .max_height(TAG_SUGGEST_MAX_HEIGHT)
            .id_salt(id_salt)
            .show(ui, |ui| {
                for (i, fname) in suggestions.iter().enumerate() {
                    if ui.selectable_label(cur == Some(i), fname.as_str()).clicked() {
                        result.add = Some(fname.clone());
                        input.clear();
                        *cursor = None;
                    }
                }
            });
    }

    result
}

pub(super) enum FormAction {
    Create,
    Cancel,
}

pub(super) fn create_cancel_buttons(
    ui: &mut egui::Ui,
    save_kb: &Keybind,
    can_create: bool,
) -> Option<FormAction> {
    let mut action = None;
    let save_pressed = ui.input(|i| save_kb.matches(i));
    ui.horizontal(|ui| {
        let create = ui.button("Create").clicked() || (save_pressed && can_create);
        if create && can_create {
            action = Some(FormAction::Create);
        }
        if ui.button("Cancel").clicked() {
            action = Some(FormAction::Cancel);
        }
    });
    action
}
