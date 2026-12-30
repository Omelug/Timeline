use crate::model::*;
use crate::plugin::ImportData;
use crate::store::Store;
use chrono::Utc;
/// Standalone import function: applies an ImportData batch to any Store backend.
///
/// Used by the aukro_scheduler binary so it can write to BonsaiDB without
/// instantiating the full App (which needs an egui Context).
///
/// App::import_from_plugin delegates to this, then calls self.reload().
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub fn apply_import(
    store: &dyn Store,
    data: ImportData,
    plugin_id: Option<&str>,
) -> (usize, usize) {
    let mut sources = store.load_sources();
    let mut tags = store.load_tags();
    let events = store.load_events();
    let conn_types = store.load_conn_types();

    let source_id = ensure_source(store, &mut sources, &data.source_name, &data.source_id);

    let now = Utc::now();
    let plugin_tag =
        plugin_id.map(|pid| find_or_create_tag(store, &mut tags, &format!("plugin::{pid}")));

    if let Some(src) = sources.iter_mut().find(|s| s.id == source_id) {
        src.last_synced = Some(now);
        if let Some(tid) = plugin_tag {
            if tid != Uuid::nil() {
                src.tags.insert(tid);
            }
        }
        store.save_source(src);
    }

    let existing_ids: HashMap<String, Uuid> = events
        .iter()
        .filter(|e| e.sources.contains(&source_id))
        .map(|e| (e.info.name.clone(), e.info.id))
        .collect();

    let mut name_to_uuid: HashMap<String, Uuid> = HashMap::new();
    let mut events_added = 0usize;
    let mut batch: Vec<EventDoc> = Vec::new();

    for ev in data.events {
        let mut tag_set = HashSet::new();
        for path in &ev.tags {
            let tid = find_or_create_tag(store, &mut tags, path);
            if tid != Uuid::nil() {
                tag_set.insert(tid);
            }
        }
        if let Some(&uid) = existing_ids.get(&ev.name) {
            name_to_uuid.insert(ev.name.clone(), uid);
            if let Some(mut doc) = events.iter().find(|e| e.info.id == uid).cloned() {
                doc.time = ev.time;
                doc.info.description = ev.description;
                doc.info.tags = tag_set;
                batch.push(doc);
            }
        } else {
            let mut doc = EventDoc::new(ev.name.clone(), source_id);
            doc.time = ev.time;
            doc.info.description = ev.description;
            doc.info.tags = tag_set;
            name_to_uuid.insert(ev.name.clone(), doc.info.id);
            batch.push(doc);
            events_added += 1;
        }
    }
    store.save_events_batch(&batch);

    let mut connections_added = 0usize;
    if let Some(ct) = conn_types.first() {
        for ci in &data.connections {
            let mut conn = ConnectionDoc::new(ci.name.clone(), ct.id);
            for path in &ci.tags {
                let tid = find_or_create_tag(store, &mut tags, path);
                if tid != Uuid::nil() {
                    conn.info.tags.insert(tid);
                }
            }
            for ev_name in &ci.event_names {
                if let Some(&uid) = name_to_uuid.get(ev_name) {
                    conn.events.insert(uid);
                }
            }
            store.save_connection(&conn);
            connections_added += 1;
        }
    }

    (events_added, connections_added)
}

fn ensure_source(
    store: &dyn Store,
    sources: &mut Vec<SourceDoc>,
    name: &str,
    source_id: &str,
) -> Uuid {
    if let Some(s) = sources
        .iter()
        .find(|s| s.source_id.as_deref() == Some(source_id))
    {
        return s.id;
    }
    let doc = SourceDoc {
        id: Uuid::new_v4(),
        name: name.to_string(),
        source_id: Some(source_id.to_string()),
        last_synced: None,
        default_folder: None,
        tags: HashSet::new(),
    };
    let id = doc.id;
    store.save_source(&doc);
    sources.push(doc);
    id
}

/// Create missing tag path segments, keeping order = 0 (plugin import convention).
fn find_or_create_tag(store: &dyn Store, tags: &mut Vec<TagDoc>, path: &str) -> Uuid {
    let parts: Vec<&str> = path
        .split("::")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Uuid::nil();
    }
    let mut prefix: Vec<Uuid> = vec![];
    let mut final_id = Uuid::nil();
    for part in &parts {
        if let Some(t) = tags
            .iter()
            .find(|t| t.name.as_str() == *part && t.prefix == prefix)
        {
            final_id = t.id;
        } else {
            let tag = TagDoc {
                id: Uuid::new_v4(),
                name: part.to_string(),
                prefix: prefix.clone(),
                order: 0,
                bg_color: None,
                text_color: None,
            };
            final_id = tag.id;
            store.save_tag(&tag);
            tags.push(tag);
        }
        prefix.push(final_id);
    }
    final_id
}
