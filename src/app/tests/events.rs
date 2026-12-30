use super::{cleanup, temp_app};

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
    assert_eq!(
        app.events().iter().find(|e| e.info.id == id).unwrap().time,
        Some(t)
    );
    cleanup(dir);
}

#[test]
fn undo_create_event() {
    let (mut app, dir) = temp_app();
    app.create_event("Foo".into(), String::new(), None);
    app.undo();
    assert!(app.events().is_empty());
    cleanup(dir);
}

#[test]
fn redo_after_undo_restores_event() {
    let (mut app, dir) = temp_app();
    app.create_event("Foo".into(), String::new(), None);
    app.undo();
    app.redo();
    assert_eq!(app.events().len(), 1);
    cleanup(dir);
}

#[test]
fn undo_delete_event_restores_it() {
    let (mut app, dir) = temp_app();
    let id = app.create_event("Foo".into(), String::new(), None);
    app.delete_event_id(id);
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
