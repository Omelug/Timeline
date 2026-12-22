use super::super::App;
use crate::model::*;
use crate::snapshot::ProjectSnapshot;
use uuid::Uuid;

#[test]
fn web_snapshot_loads_events_and_seeds_defaults() {
    let source = SourceDoc::local();
    let mut event = EventDoc::new("Snapshot event", source.id);
    event.info.description = "from JSON".into();
    let mut snapshot = ProjectSnapshot::new("Published project");
    snapshot.sources.push(source.clone());
    snapshot.events.push(event.clone());

    let app = App::from_snapshot(snapshot);
    assert_eq!(app.events.len(), 1);
    assert_eq!(app.events[0].info.name, "Snapshot event");
    assert_eq!(app.events[0].info.description, "from JSON");
    // Default connection types are seeded when the snapshot has none.
    assert_eq!(app.conn_types.len(), 3);
    // Local source is not duplicated when it is already present.
    assert_eq!(app.sources.len(), 1);
    assert_eq!(app.local_source_id, source.id);
}

#[test]
fn web_snapshot_creates_local_source_when_missing() {
    let app = App::from_snapshot(ProjectSnapshot::new("Empty"));

    assert_eq!(app.sources.len(), 1);
    assert_eq!(app.sources[0].name, "Local");
    assert_eq!(app.local_source_id, app.sources[0].id);
    assert_eq!(app.conn_types.len(), 3);
}

#[test]
fn web_snapshot_mutations_stay_in_memory_and_support_undo() {
    let mut app = App::from_snapshot(ProjectSnapshot::new("Editable"));

    let id = app.create_event(
        "Made in browser".into(),
        "Temporary".into(),
        Some(chrono::Utc::now()),
    );
    assert_eq!(app.events.len(), 1);
    assert_eq!(app.events[0].info.id, id);

    app.update_event(id, |e| e.info.name = "Renamed".into());
    assert_eq!(app.events[0].info.name, "Renamed");

    app.undo();
    assert_eq!(app.events[0].info.name, "Made in browser");

    app.undo();
    assert!(app.events.is_empty());

    // Redo restores the event in the in-memory store.
    app.redo();
    assert_eq!(app.events.len(), 1);
    assert_eq!(app.events[0].info.name, "Made in browser");
}

#[test]
fn web_snapshot_preserves_connections_tags_and_views() {
    let source = SourceDoc::local();
    let tag = TagDoc {
        id: Uuid::new_v4(),
        name: "Topic".into(),
        prefix: vec![],
        order: 1,
        bg_color: None,
        text_color: None,
    };
    let ct = ConnectionTypeDoc::new("causes");
    let event = EventDoc::new("A", source.id);
    let mut conn = ConnectionDoc::new("A to B", ct.id);
    conn.events.insert(event.info.id);
    conn.info.tags.insert(tag.id);
    let view = SavedViewDoc {
        id: Uuid::new_v4(),
        name: "Filtered".into(),
        filter: FilterState::show_all(),
    };
    let mut snapshot = ProjectSnapshot::new("Full");
    snapshot.sources.push(source);
    snapshot.tags.push(tag.clone());
    snapshot.conn_types.push(ct.clone());
    snapshot.events.push(event.clone());
    snapshot.connections.push(conn.clone());
    snapshot.saved_views.push(view.clone());

    let app = App::from_snapshot(snapshot);
    assert_eq!(app.tags.len(), 1);
    assert_eq!(app.conn_types, vec![ct]);
    assert_eq!(app.events, vec![event]);
    assert_eq!(app.connections, vec![conn]);
    assert_eq!(app.saved_views, vec![view]);
}
