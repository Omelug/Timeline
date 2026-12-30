use super::{cleanup, temp_app};
use std::collections::HashSet;

#[test]
fn create_connection_links_events() {
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    let type_id = app.conn_types().first().unwrap().id;
    let cid =
        app.create_connection_with("link".into(), String::new(), type_id, HashSet::from([a, b]));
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
