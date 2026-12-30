use super::{cleanup, temp_app};
use crate::app::App;
use crate::app::tags::build_tag_tree;
use crate::model::TagDoc;
use std::collections::HashSet;
use uuid::Uuid;

fn tag(name: &str, prefix: Vec<Uuid>, order: u32) -> TagDoc {
    TagDoc {
        id: Uuid::new_v4(),
        name: name.to_string(),
        prefix,
        order,
        bg_color: None,
        text_color: None,
    }
}

#[test]
fn manual_tag_creation_assigns_increasing_order() {
    let (mut app, dir) = temp_app();
    let child = app.find_or_create_tag("colors::red");
    let root_order = app
        .tags
        .iter()
        .find(|t| t.id != child && t.name == "colors")
        .unwrap()
        .order;
    let red_order = app.tags.iter().find(|t| t.id == child).unwrap().order;
    let other = app.find_or_create_tag("misc");

    assert_eq!(root_order, 1);
    assert_eq!(red_order, 2);
    assert_eq!(app.tags.iter().find(|t| t.id == other).unwrap().order, 3);
    cleanup(dir);
}

#[test]
fn plugin_import_creates_tags_without_ordering() {
    use crate::plugin::{EventImport, ImportData};

    let (mut app, dir) = temp_app();
    let existing = app.find_or_create_tag("manual::tag");
    let existing_order = app.tags.iter().find(|t| t.id == existing).unwrap().order;
    assert!(existing_order > 0);

    let data = ImportData {
        source_name: "Samsung".into(),
        source_id: "gsmarena::samsung-phones-9".into(),
        events: vec![EventImport {
            name: "Samsung Galaxy S24".into(),
            time: None,
            tags: vec!["gsmarena::samsung".into(), "gsmarena::network::5G".into()],
            description: String::new(),
        }],
        connections: vec![],
    };
    let (added, _) = app.import_from_plugin(data, Some("gsmarena_api"));
    assert_eq!(added, 1);

    // Every tag created by the import (including the plugin source tag) stays unordered.
    for path in [
        "plugin::gsmarena_api",
        "gsmarena::samsung",
        "gsmarena::network::5G",
    ] {
        let parts: Vec<&str> = path.split("::").collect();
        let prefix_names = &parts[..parts.len() - 1];
        let mut prefix: Vec<Uuid> = Vec::new();
        for name in prefix_names {
            prefix.push(
                app.tags
                    .iter()
                    .find(|t| t.name == *name && t.prefix == prefix)
                    .unwrap()
                    .id,
            );
        }
        let tag = app
            .tags
            .iter()
            .find(|t| t.name == *parts.last().unwrap() && t.prefix == prefix)
            .unwrap();
        assert_eq!(tag.order, 0, "imported tag {path} should be unordered");
    }
    // Existing manually ordered tags keep their order.
    assert_eq!(
        app.tags.iter().find(|t| t.id == existing).unwrap().order,
        existing_order
    );
    cleanup(dir);
}

#[test]
fn add_tag_to_event_persists() {
    let (mut app, dir) = temp_app();
    let eid = app.create_event("Foo".into(), String::new(), None);
    let tid = app.find_or_create_tag("history::medieval");
    app.update_event(eid, |e| {
        e.info.tags.insert(tid);
    });
    let ev = app.events().iter().find(|e| e.info.id == eid).unwrap();
    assert!(ev.info.tags.contains(&tid));
    cleanup(dir);
}

#[test]
fn tree_orders_siblings_alphabetically_ignoring_order() {
    let root = tag("colors", vec![], 10);
    let red = tag("red", vec![root.id], 1);
    let blue = tag("blue", vec![root.id], 2);
    let other = tag("misc", vec![], 1);
    let tags = vec![other.clone(), red.clone(), root.clone(), blue.clone()];

    let rows = build_tag_tree(&tags, None, &HashSet::new(), false);
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    // Alphabetical: colors < misc; blue < red (regardless of order fields).
    assert_eq!(ids, vec![root.id, blue.id, red.id, other.id]);
    assert_eq!(rows[0].depth, 0);
    assert!(rows[0].has_children);
    assert!(rows[0].expanded);
    assert_eq!(rows[1].depth, 1);
    assert!(!rows[1].has_children);
    assert_eq!(rows[2].depth, 1);
    assert_eq!(rows[3].depth, 0);
    assert!(!rows[3].has_children);
}

#[test]
fn tree_collapsed_node_hides_children() {
    let root = tag("colors", vec![], 1);
    let child = tag("red", vec![root.id], 2);
    let other = tag("misc", vec![], 3);
    let tags = vec![root.clone(), child.clone(), other.clone()];
    let mut collapsed = HashSet::new();
    collapsed.insert(root.id);

    let rows = build_tag_tree(&tags, None, &collapsed, false);
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![root.id, other.id]);
    assert!(rows[0].has_children);
    assert!(!rows[0].expanded);
}

#[test]
fn tree_search_keeps_matching_leaf_and_ancestors_expanded() {
    let root = tag("colors", vec![], 1);
    let mid = tag("warm", vec![root.id], 2);
    let leaf = tag("red", vec![root.id, mid.id], 3);
    let other = tag("misc", vec![], 4);
    let other_child = tag("blue", vec![other.id], 5);
    let tags = vec![
        root.clone(),
        mid.clone(),
        leaf.clone(),
        other.clone(),
        other_child.clone(),
    ];
    let mut matched = HashSet::new();
    matched.insert(leaf.id);
    let mut collapsed = HashSet::new();
    collapsed.insert(root.id);

    let rows = build_tag_tree(&tags, Some(&matched), &collapsed, true);
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![root.id, mid.id, leaf.id]);
    assert_eq!(rows[0].depth, 0);
    assert_eq!(rows[1].depth, 1);
    assert_eq!(rows[2].depth, 2);
    assert!(rows[0].expanded);
    assert!(rows[1].expanded);
    assert!(!rows[2].has_children);
}

#[test]
fn tree_handles_missing_parent_and_cycles() {
    let orphan = tag("orphan", vec![Uuid::new_v4()], 1);
    let mut a = tag("a", vec![], 2);
    let b = tag("b", vec![a.id], 3);
    a.prefix = vec![b.id];
    let tags = vec![orphan.clone(), a.clone(), b.clone()];

    let rows = build_tag_tree(&tags, None, &HashSet::new(), false);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.depth == 0));
    assert_eq!(rows.iter().map(|r| r.id).collect::<HashSet<_>>().len(), 3);
}

fn collect_glyph_centers(shape: &egui::Shape, glyph: &str, out: &mut Vec<egui::Pos2>) {
    match shape {
        egui::Shape::Text(t) if t.galley.text() == glyph => {
            out.push(egui::Rect::from_min_size(t.pos, t.galley.size()).center());
        }
        egui::Shape::Vec(shapes) => {
            for s in shapes {
                collect_glyph_centers(s, glyph, out);
            }
        }
        _ => {}
    }
}

struct UiHarness {
    ctx: egui::Context,
    app: App,
}

impl UiHarness {
    fn new(app: App) -> Self {
        Self {
            ctx: egui::Context::default(),
            app,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        self.ctx.run(input, |ctx| app.tags_panel(ctx))
    }

    fn centers(&mut self, glyph: &str) -> Vec<egui::Pos2> {
        let out = self.frame(vec![]);
        let mut centers = Vec::new();
        for cs in &out.shapes {
            collect_glyph_centers(&cs.shape, glyph, &mut centers);
        }
        centers
    }

    fn click(&mut self, pos: egui::Pos2) {
        let modifiers = egui::Modifiers::default();
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        self.frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers,
        }]);
        self.frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        }]);
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }]);
    }
}

#[test]
fn tree_is_default_and_arrow_keys_navigate_and_toggle_subtree() {
    let (mut app, dir) = temp_app();
    let root = app.find_or_create_tag("group");
    let child = app.find_or_create_tag("group::child");
    app.reload();
    app.active_tab = crate::app::Tab::Tags;
    assert!(app.tag_view_tree);

    let mut ui = UiHarness::new(app);
    ui.frame(vec![]);
    ui.key(egui::Key::ArrowDown);
    assert_eq!(ui.app.tag_panel_sel.primary, Some(root));
    ui.key(egui::Key::ArrowDown);
    assert_eq!(ui.app.tag_panel_sel.primary, Some(child));
    ui.key(egui::Key::ArrowUp);
    assert_eq!(ui.app.tag_panel_sel.primary, Some(root));

    ui.key(egui::Key::ArrowLeft);
    assert!(ui.app.tag_tree_collapsed.contains(&root));
    ui.key(egui::Key::ArrowRight);
    assert!(!ui.app.tag_tree_collapsed.contains(&root));
    cleanup(dir);
}

#[test]
fn tree_view_has_no_action_buttons_and_collapses() {
    let (mut app, dir) = temp_app();
    let root = app.find_or_create_tag("group");
    let child = app.find_or_create_tag("group::child");
    app.reload();
    app.active_tab = crate::app::Tab::Tags;
    app.tag_view_tree = true;

    let mut ui = UiHarness::new(app);
    assert!(ui.centers("🗑").is_empty());
    assert!(ui.centers("✏").is_empty());
    assert!(ui.centers("▲").is_empty());
    assert!(ui.centers("▼").is_empty());

    let arrows = ui.centers("▾");
    assert_eq!(arrows.len(), 1);
    ui.click(arrows[0]);
    assert!(ui.app.tag_tree_collapsed.contains(&root));
    // Child hidden after collapsing.
    assert_eq!(ui.centers("▸").len(), 1);
    let _ = child;
    cleanup(dir);
}

#[test]
fn list_view_style_and_delete_buttons_work() {
    let (mut app, dir) = temp_app();
    let root = app.find_or_create_tag("group");
    let child = app.find_or_create_tag("group::child");
    app.reload();
    app.active_tab = crate::app::Tab::Tags;
    app.tag_view_tree = false;

    let mut ui = UiHarness::new(app);
    let mut edit = ui.centers("✏");
    assert_eq!(edit.len(), 2);
    edit.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
    ui.click(edit[0]);
    assert_eq!(ui.app.tag_edit_id, Some(root));

    // Close style editor so row positions are stable, then delete the child.
    ui.click(edit[0]);
    let mut trash = ui.centers("🗑");
    // One delete button per row + the "Delete" text may not match glyph "🗑" alone.
    assert_eq!(trash.len(), 2);
    trash.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
    ui.click(trash[1]);

    let remaining: HashSet<Uuid> = ui.app.tags.iter().map(|t| t.id).collect();
    assert!(remaining.contains(&root));
    assert!(
        !remaining.contains(&child),
        "nested child should be deleted"
    );
    cleanup(dir);
}

#[test]
fn undo_tag_delete_restores_tag_with_style_and_parent() {
    let (mut app, dir) = temp_app();
    let root = app.find_or_create_tag("group");
    let child = app.find_or_create_tag("group::child");
    let before = app.tags.iter().find(|t| t.id == child).unwrap().clone();
    app.store.save_tag(&TagDoc {
        bg_color: Some([10, 20, 30]),
        text_color: Some([200, 210, 220]),
        ..before.clone()
    });
    app.reload();
    let expected = app.tags.iter().find(|t| t.id == child).unwrap().clone();

    app.delete_tags([child]);
    assert!(!app.tags.iter().any(|t| t.id == child));
    assert!(app.tags.iter().any(|t| t.id == root));

    app.undo();
    let restored = app.tags.iter().find(|t| t.id == child).unwrap();
    assert_eq!(restored, &expected);
    assert_eq!(restored.prefix, vec![root]);

    // Redo removes it again.
    app.redo();
    assert!(!app.tags.iter().any(|t| t.id == child));
    cleanup(dir);
}

#[test]
fn undo_multi_tag_delete_restores_all_in_one_step() {
    let (mut app, dir) = temp_app();
    let a = app.find_or_create_tag("alpha");
    let b = app.find_or_create_tag("beta");
    let expected: Vec<TagDoc> = app.tags.clone();
    assert_eq!(expected.len(), 2);

    app.delete_tags([a, b]);
    assert!(app.tags.is_empty());

    app.undo();
    let mut restored = app.tags.clone();
    restored.sort_by_key(|t| t.id);
    let mut expected_sorted = expected;
    expected_sorted.sort_by_key(|t| t.id);
    assert_eq!(restored, expected_sorted);

    // A second undo should not remove either tag.
    app.undo();
    assert_eq!(app.tags.len(), 2);
    cleanup(dir);
}

#[test]
fn undo_delete_button_in_tags_panel_restores_tag() {
    let (mut app, dir) = temp_app();
    let root = app.find_or_create_tag("group");
    let child = app.find_or_create_tag("group::child");
    app.reload();
    let expected = app.tags.iter().find(|t| t.id == child).unwrap().clone();
    app.active_tab = crate::app::Tab::Tags;
    app.tag_view_tree = false;

    let mut ui = UiHarness::new(app);
    let mut trash = ui.centers("🗑");
    trash.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
    assert_eq!(trash.len(), 2);
    ui.click(trash[1]);

    assert!(!ui.app.tags.iter().any(|t| t.id == child));
    assert!(ui.app.tags.iter().any(|t| t.id == root));

    ui.app.undo();
    assert_eq!(ui.app.tags.iter().find(|t| t.id == child), Some(&expected));
    cleanup(dir);
}

#[test]
fn toggle_switches_between_tree_and_list() {
    let (mut app, dir) = temp_app();
    app.find_or_create_tag("group::child");
    app.reload();
    app.active_tab = crate::app::Tab::Tags;
    app.tag_view_tree = true;

    let mut ui = UiHarness::new(app);
    let tree_btn = ui.centers("Tree");
    assert_eq!(tree_btn.len(), 1);
    ui.click(tree_btn[0]);
    assert!(!ui.app.tag_view_tree);
    let list_btn = ui.centers("List");
    assert_eq!(list_btn.len(), 1);
    ui.click(list_btn[0]);
    assert!(ui.app.tag_view_tree);
    cleanup(dir);
}
