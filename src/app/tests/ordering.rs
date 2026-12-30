use super::{cleanup, temp_app};
use crate::sort::sort_events;

#[test]
fn ordering_edges_respected_in_sort() {
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    app.update_event(a, |e| {
        e.before.insert(b);
    });
    app.update_event(b, |e| {
        e.after.insert(a);
    });
    let (order, conflicts) = sort_events(app.events());
    assert!(conflicts.is_empty());
    let pa = order.iter().position(|&id| id == a).unwrap();
    let pb = order.iter().position(|&id| id == b).unwrap();
    assert!(pa < pb, "A should come before B");
    cleanup(dir);
}

#[test]
fn cyclic_ordering_produces_conflicts() {
    let (mut app, dir) = temp_app();
    let a = app.create_event("A".into(), String::new(), None);
    let b = app.create_event("B".into(), String::new(), None);
    app.update_event(a, |e| {
        e.before.insert(b);
    });
    app.update_event(b, |e| {
        e.before.insert(a);
    });
    let (_, conflicts) = sort_events(app.events());
    assert!(conflicts.contains(&a) && conflicts.contains(&b));
    cleanup(dir);
}
