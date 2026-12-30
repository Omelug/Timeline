use super::{cleanup, temp_app};
use crate::app::App;
use crate::plugin::{ConnectionImport, EventImport, ImportData};
use chrono::{DateTime, Utc};
use uuid::Uuid;

fn event(name: &str, time: Option<DateTime<Utc>>, tags: &[&str], description: &str) -> EventImport {
    EventImport {
        name: name.into(),
        time,
        tags: tags.iter().map(|s| (*s).into()).collect(),
        description: description.into(),
    }
}

fn tag_id(app: &App, path: &str) -> Option<Uuid> {
    let mut prefix: Vec<Uuid> = Vec::new();
    let mut last = None;
    for part in path.split("::") {
        let tag = app
            .tags
            .iter()
            .find(|t| t.name == part && t.prefix == prefix)?;
        last = Some(tag.id);
        prefix.push(tag.id);
    }
    last
}

#[test]
fn reimport_updates_existing_event_and_does_not_duplicate_source() {
    let (mut app, dir) = temp_app();
    let t1 = DateTime::from_timestamp(1_000, 0).unwrap();
    let t2 = DateTime::from_timestamp(2_000, 0).unwrap();
    let data = ImportData {
        source_name: "Samsung".into(),
        source_id: "src-1".into(),
        events: vec![event("Galaxy", Some(t1), &["phone::android"], "old")],
        connections: vec![],
    };
    let (added, _) = app.import_from_plugin(data, Some("testplugin"));
    assert_eq!(added, 1);
    let original_id = app.events()[0].info.id;

    let data = ImportData {
        source_name: "Samsung".into(),
        source_id: "src-1".into(),
        events: vec![
            event("Galaxy", Some(t2), &["phone::ios"], "new"),
            event("Galaxy 2", None, &[], ""),
        ],
        connections: vec![],
    };
    let (added, _) = app.import_from_plugin(data, Some("testplugin"));
    assert_eq!(added, 1);

    assert_eq!(app.events().len(), 2);
    let galaxy = app
        .events()
        .iter()
        .find(|e| e.info.id == original_id)
        .expect("existing event id preserved");
    assert_eq!(galaxy.info.name, "Galaxy");
    assert_eq!(galaxy.time, Some(t2));
    assert_eq!(galaxy.info.description, "new");
    assert!(
        galaxy
            .info
            .tags
            .contains(&tag_id(&app, "phone::ios").unwrap())
    );
    assert!(
        !galaxy
            .info
            .tags
            .contains(&tag_id(&app, "phone::android").unwrap())
    );

    let sources: Vec<_> = app
        .sources
        .iter()
        .filter(|s| s.source_id.as_deref() == Some("src-1"))
        .collect();
    assert_eq!(sources.len(), 1);
    assert!(sources[0].last_synced.is_some());
    cleanup(dir);
}

#[test]
fn import_multi_resolves_cross_source_connections_and_stamps_sources() {
    let (mut app, dir) = temp_app();
    let all_data = vec![
        ImportData {
            source_name: "Author A".into(),
            source_id: "yt-a".into(),
            events: vec![event("Video A", None, &["yt::topic"], "desc a")],
            connections: vec![],
        },
        ImportData {
            source_name: "Author B".into(),
            source_id: "yt-b".into(),
            events: vec![event("Video B", None, &[], "desc b")],
            connections: vec![ConnectionImport {
                name: "Reply".into(),
                tags: vec!["yt::reply".into()],
                event_names: vec!["Video A".into(), "Video B".into()],
            }],
        },
    ];

    let (events_added, connections_added) = app.import_from_plugin_multi(all_data, "yt_comments");
    assert_eq!(events_added, 2);
    assert_eq!(connections_added, 1);
    assert_eq!(app.events().len(), 2);
    assert_eq!(app.connections().len(), 1);

    let ev_ids: Vec<Uuid> = app.events().iter().map(|e| e.info.id).collect();
    let conn = &app.connections()[0];
    assert!(conn.events.contains(&ev_ids[0]));
    assert!(conn.events.contains(&ev_ids[1]));
    assert!(conn.info.tags.contains(&tag_id(&app, "yt::reply").unwrap()));

    let plugin_tag = tag_id(&app, "plugin::yt_comments").unwrap();
    let sources: Vec<_> = app
        .sources
        .iter()
        .filter(|s| matches!(s.source_id.as_deref(), Some("yt-a" | "yt-b")))
        .collect();
    assert_eq!(sources.len(), 2);
    for source in sources {
        assert!(source.last_synced.is_some());
        assert!(source.tags.contains(&plugin_tag));
    }
    cleanup(dir);
}

#[test]
fn import_multi_reimport_updates_existing_events_and_connections() {
    let (mut app, dir) = temp_app();
    let t1 = DateTime::from_timestamp(1_000, 0).unwrap();
    let t2 = DateTime::from_timestamp(2_000, 0).unwrap();
    let make_data = |time, description, tags: &[&str], conn_tags: &[&str]| ImportData {
        source_name: "Author".into(),
        source_id: "yt-a".into(),
        events: vec![
            event("Video A", Some(time), tags, description),
            event("Video B", None, &[], ""),
        ],
        connections: vec![ConnectionImport {
            name: "Reply".into(),
            tags: conn_tags.iter().map(|s| (*s).into()).collect(),
            event_names: vec!["Video A".into(), "Video B".into()],
        }],
    };

    let (added, conns) = app.import_from_plugin_multi(
        vec![make_data(t1, "old", &["yt::old"], &["yt::old"])],
        "yt_comments",
    );
    assert_eq!((added, conns), (2, 1));
    let ids: Vec<Uuid> = app.events().iter().map(|e| e.info.id).collect();
    let conn_id = app.connections()[0].info.id;

    let (added, conns) = app.import_from_plugin_multi(
        vec![make_data(t2, "new", &["yt::new"], &["yt::new"])],
        "yt_comments",
    );
    assert_eq!((added, conns), (0, 0));
    assert_eq!(app.events().len(), 2);
    assert_eq!(app.connections().len(), 1);

    let updated_ids: Vec<Uuid> = app.events().iter().map(|e| e.info.id).collect();
    assert_eq!(updated_ids, ids);
    let video_a = app
        .events()
        .iter()
        .find(|e| e.info.name == "Video A")
        .unwrap();
    assert_eq!(video_a.time, Some(t2));
    assert_eq!(video_a.info.description, "new");
    assert!(
        video_a
            .info
            .tags
            .contains(&tag_id(&app, "yt::new").unwrap())
    );
    assert!(
        !video_a
            .info
            .tags
            .contains(&tag_id(&app, "yt::old").unwrap())
    );

    let conn = &app.connections()[0];
    assert_eq!(conn.info.id, conn_id);
    assert!(conn.info.tags.contains(&tag_id(&app, "yt::new").unwrap()));
    assert!(!conn.info.tags.contains(&tag_id(&app, "yt::old").unwrap()));
    cleanup(dir);
}

#[test]
fn import_multi_reuses_source_for_same_source_id() {
    let (mut app, dir) = temp_app();
    let all_data = vec![
        ImportData {
            source_name: "First".into(),
            source_id: "shared".into(),
            events: vec![event("A", None, &[], "")],
            connections: vec![],
        },
        ImportData {
            source_name: "Second".into(),
            source_id: "shared".into(),
            events: vec![event("B", None, &[], "")],
            connections: vec![],
        },
    ];

    let (events_added, _) = app.import_from_plugin_multi(all_data, "testplugin");
    assert_eq!(events_added, 2);
    let sources: Vec<_> = app
        .sources
        .iter()
        .filter(|s| s.source_id.as_deref() == Some("shared"))
        .collect();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].name, "First");
    cleanup(dir);
}
