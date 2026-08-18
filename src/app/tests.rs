use std::collections::HashSet;
use std::path::PathBuf;
use uuid::Uuid;
use super::App;

fn temp_app() -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("timeline_test_{}", Uuid::new_v4()));
    let app = App::open(dir.clone());
    (app, dir)
}

fn cleanup(dir: PathBuf) { std::fs::remove_dir_all(dir).ok(); }

// ── Event CRUD ────────────────────────────────────────────────────────────────

#[test]
fn create_event_appears_in_list() {
    let (mut app, dir) = temp_app();
    let id = app.create_event("Battle of Hastings".into(), String::new(), None);
    assert_eq!(app.events().len(), 1);
    assert_eq!(app.events()[0].info.id, id);
    assert_eq!(app.events()[0].info.name, "Battle of Hastings");
    cleanup(dir);
}

#[test]
fn delete_event_removes_from_list() {
    let (mut app, dir) = temp_app();
    let id = app.create_event("Foo".into(), String::new(), None);
    app.delete_event_id(id);
    assert!(app.events().is_empty());
    cleanup(dir);
}

#[test]
fn update_event_persists_name_change() {
    let (mut app, dir) = temp_app();
    let id = app.create_event("Old Name".into(), String::new(), None);
    app.update_event(id, |e| e.info.name = "New Name".into());
    let ev = app.events().iter().find(|e| e.info.id == id).unwrap();
    assert_eq!(ev.info.name, "New Name");
    cleanup(dir);
}

#[test]
fn timed_event_stores_time() {
    let (mut app, dir) = temp_app();
    let t = chrono::DateTime::from_timestamp(1_000_000, 0).unwrap();
    let id = app.create_event("Timed".into(), String::new(), Some(t));
    assert_eq!(app.events().iter().find(|e| e.info.id == id).unwrap().time, Some(t));
    cleanup(dir);
}

// ── Undo / Redo ───────────────────────────────────────────────────────────────

#[test]
fn undo_create_event() {
    let (mut app, dir) = temp_app();
    app.create_event("Foo".into(), String::new(), None);
    assert_eq!(app.events().len(), 1);
    app.undo();
    assert!(app.events().is_empty());
    cleanup(dir);
}

#[test]
fn redo_after_undo_restores_event() {
    let (mut app, dir) = temp_app();
    app.create_event("Foo".into(), String::new(), None);
    app.undo();
    assert!(app.events().is_empty());
    app.redo();
    assert_eq!(app.events().len(), 1);
    cleanup(dir);
}

#[test]
fn undo_delete_event_restores_it() {
    let (mut app, dir) = temp_app();
    let id = app.create_event("Foo".into(), String::new(), None);
    app.delete_event_id(id);
    assert!(app.events().is_empty());
    app.undo();
    assert_eq!(app.events().len(), 1);
    cleanup(dir);
}

#[test]
fn undo_update_restores_old_name() {
    let (mut app, dir) = temp_app();
    let id = app.create_event("Original".into(), String::new(), None);
    app.update_event(id, |e| e.info.name = "Changed".into());
    app.undo();
    let ev = app.events().iter().find(|e| e.info.id == id).unwrap();
    assert_eq!(ev.info.name, "Original");
    cleanup(dir);
}

// ── Connection CRUD ───────────────────────────────────────────────────────────

#[test]
fn create_connection_links_events() {
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    let type_id = app.conn_types().first().unwrap().id;
    let cid = app.create_connection_with("link".into(), String::new(), type_id, HashSet::from([a, b]));
    let conn = app.connections().iter().find(|c| c.info.id == cid).unwrap();
    assert!(conn.events.contains(&a) && conn.events.contains(&b));
    cleanup(dir);
}

#[test]
fn delete_connection_removes_from_list() {
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    let tid = app.conn_types().first().unwrap().id;
    let cid = app.create_connection_with("link".into(), String::new(), tid, HashSet::from([a, b]));
    app.delete_connection_id(cid);
    assert!(app.connections().is_empty());
    cleanup(dir);
}

// ── Ordering / Sort integration ───────────────────────────────────────────────

#[test]
fn ordering_edges_respected_in_sort() {
    use crate::sort::sort_events;
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    // A must come before B
    app.update_event(a, |e| { e.before.insert(b); });
    app.update_event(b, |e| { e.after.insert(a); });
    let (order, conflicts) = sort_events(app.events());
    assert!(conflicts.is_empty());
    let pa = order.iter().position(|&id| id == a).unwrap();
    let pb = order.iter().position(|&id| id == b).unwrap();
    assert!(pa < pb, "A should come before B");
    cleanup(dir);
}

#[test]
fn cyclic_ordering_produces_conflicts() {
    use crate::sort::sort_events;
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    app.update_event(a, |e| { e.before.insert(b); });
    app.update_event(b, |e| { e.before.insert(a); });
    let (_, conflicts) = sort_events(app.events());
    assert!(conflicts.contains(&a) && conflicts.contains(&b));
    cleanup(dir);
}

// ── Tag operations ────────────────────────────────────────────────────────────

#[test]
fn add_tag_to_event_persists() {
    let (mut app, dir) = temp_app();
    let eid = app.create_event("Foo".into(), String::new(), None);
    let tid = app.find_or_create_tag("history::medieval");
    app.update_event(eid, |e| { e.info.tags.insert(tid); });
    let ev = app.events().iter().find(|e| e.info.id == eid).unwrap();
    assert!(ev.info.tags.contains(&tid));
    cleanup(dir);
}
