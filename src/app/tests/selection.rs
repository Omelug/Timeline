use std::collections::HashSet;

use super::{cleanup, temp_app};
use crate::app::{MAX_UNDO, PanelSel, Selected, fmt_time};
use uuid::Uuid;

#[test]
fn panel_sel_plain_click_replaces_selection() {
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let ordered = [a, b];
    let mut sel = PanelSel::default();

    sel.click(a, false, false, &ordered);
    sel.click(b, false, false, &ordered);

    assert_eq!(sel.primary, Some(b));
    assert!(sel.extra.is_empty());
    assert_eq!(sel.count(), 1);
    assert!(sel.is_sel(b));
    assert!(!sel.is_sel(a));
    assert_eq!(
        sel.all_selected().collect::<HashSet<_>>(),
        HashSet::from([b])
    );
}

#[test]
fn panel_sel_ctrl_adds_promotes_and_removes() {
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let c = Uuid::new_v4();
    let ordered = [a, b, c];
    let mut sel = PanelSel::default();

    sel.click(a, false, false, &ordered);
    sel.click(b, true, false, &ordered);
    assert_eq!(sel.primary, Some(b));
    assert_eq!(sel.extra, HashSet::from([a]));
    assert_eq!(sel.count(), 2);

    // Ctrl-clicking an extra item removes it.
    sel.click(a, true, false, &ordered);
    assert_eq!(sel.primary, Some(b));
    assert!(sel.extra.is_empty());

    // Ctrl-clicking the primary promotes an extra item to primary.
    sel.click(c, true, false, &ordered);
    assert_eq!(sel.primary, Some(c));
    assert_eq!(sel.extra, HashSet::from([b]));
    sel.click(c, true, false, &ordered);
    assert_eq!(sel.primary, Some(b));
    assert!(sel.extra.is_empty());
}

#[test]
fn panel_sel_shift_selects_range_from_anchor() {
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    let c = Uuid::new_v4();
    let d = Uuid::new_v4();
    let ordered = [a, b, c, d];
    let mut sel = PanelSel::default();

    sel.click(b, false, false, &ordered);
    sel.click(d, false, true, &ordered);
    assert_eq!(sel.primary, Some(b));
    assert_eq!(sel.extra, HashSet::from([c, d]));
    assert_eq!(sel.count(), 3);

    // Clicking the anchor itself with Shift clears the extra range.
    sel.click(b, false, true, &ordered);
    assert_eq!(sel.primary, Some(b));
    assert!(sel.extra.is_empty());

    // Shift without an anchor starts a selection at the clicked item.
    let mut sel = PanelSel::default();
    sel.click(c, false, true, &ordered);
    assert_eq!(sel.primary, Some(c));
    assert!(sel.extra.is_empty());

    sel.clear();
    assert_eq!(sel.count(), 0);
    assert!(sel.all_selected().next().is_none());
}

#[test]
fn undo_stack_evicts_oldest_beyond_max() {
    let (mut app, dir) = temp_app();
    for i in 0..MAX_UNDO + 5 {
        app.create_event(format!("E{i}"), String::new(), None);
    }
    for _ in 0..MAX_UNDO + 5 {
        app.undo();
    }
    // Only the first (MAX_UNDO + 5 - MAX_UNDO) events have no undo entry left.
    assert_eq!(app.events().len(), 5);
    for (i, ev) in app.events().iter().enumerate() {
        assert_eq!(ev.info.name, format!("E{i}"));
    }
    cleanup(dir);
}

#[test]
fn delete_selected_deletes_events_and_connections_as_one_undo_step() {
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    let type_id = app.conn_types()[0].id;
    let cid =
        app.create_connection_with("link".into(), String::new(), type_id, HashSet::from([a, b]));

    app.selected = Some(Selected::Event(a));
    app.extra_selected = HashSet::from([Selected::Event(b), Selected::Connection(cid)]);
    app.delete_selected();

    assert!(app.events().is_empty());
    assert!(app.connections().is_empty());
    assert_eq!(app.selected, None);
    assert!(app.extra_selected.is_empty());

    app.undo();
    assert_eq!(app.events().len(), 2);
    assert_eq!(app.connections().len(), 1);

    app.redo();
    assert!(app.events().is_empty());
    assert!(app.connections().is_empty());
    cleanup(dir);
}

#[test]
fn select_all_visible_only_selects_filtered_items() {
    let (mut app, dir) = temp_app();
    let red = app.find_or_create_tag("colors::red");
    let a = app.create_event("Red Event".into(), String::new(), None);
    app.update_event(a, |e| {
        e.info.tags.insert(red);
    });
    let b = app.create_event("Plain Event".into(), String::new(), None);
    let type_id = app.conn_types()[0].id;
    let cid = app.create_connection_with(
        "Red Link".into(),
        String::new(),
        type_id,
        HashSet::from([a, b]),
    );
    app.update_connection(cid, |c| {
        c.info.tags.insert(red);
    });

    app.filter.tag_query = "colors::red".into();
    app.select_all_visible();

    let selected: HashSet<Selected> = app
        .selected
        .iter()
        .chain(app.extra_selected.iter())
        .cloned()
        .collect();
    assert_eq!(
        selected,
        HashSet::from([Selected::Event(a), Selected::Connection(cid)])
    );
    cleanup(dir);
}

#[test]
fn fmt_time_formats_utc_minute_precision() {
    let t = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    assert_eq!(fmt_time(&t), "2023-11-14 22:13");
    let epoch = chrono::DateTime::from_timestamp(0, 0).unwrap();
    assert_eq!(fmt_time(&epoch), "1970-01-01 00:00");
}
