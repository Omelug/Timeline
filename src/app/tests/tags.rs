use super::{temp_app, cleanup};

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
