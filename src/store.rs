use std::cell::RefCell;

use uuid::Uuid;

use crate::model::*;
use crate::snapshot::ProjectSnapshot;

/// Storage backend used by `App`.
///
/// The desktop build persists to BonsaiDB; the web build uses an in-memory
/// snapshot loaded from `data.json`.
pub trait Store {
    fn load_events(&self) -> Vec<EventDoc>;
    fn load_connections(&self) -> Vec<ConnectionDoc>;
    fn load_tags(&self) -> Vec<TagDoc>;
    fn load_sources(&self) -> Vec<SourceDoc>;
    fn load_conn_types(&self) -> Vec<ConnectionTypeDoc>;
    fn load_saved_views(&self) -> Vec<SavedViewDoc>;

    fn save_event(&self, doc: &EventDoc);
    fn save_connection(&self, doc: &ConnectionDoc);
    fn save_tag(&self, doc: &TagDoc);
    fn save_source(&self, doc: &SourceDoc);
    fn save_conn_type(&self, doc: &ConnectionTypeDoc);
    fn save_saved_view(&self, doc: &SavedViewDoc);

    /// Batch upsert. Default is a loop; backends may override for O(N) performance.
    fn save_events_batch(&self, items: &[EventDoc]) {
        for item in items {
            self.save_event(item);
        }
    }

    /// Returns a cloned DB handle for spawning background import threads.
    /// Only BonsaiStore returns Some; MemoryStore returns None.
    #[cfg(not(target_arch = "wasm32"))]
    fn clone_bonsai_db(&self) -> Option<bonsaidb::local::Database> {
        None
    }

    fn delete_event(&self, id: Uuid);
    fn delete_connection(&self, id: Uuid);
    fn delete_tag(&self, id: Uuid);
    fn delete_source(&self, id: Uuid);
    fn delete_conn_type(&self, id: Uuid);
    fn delete_saved_view(&self, id: Uuid);
}

/// In-memory store used by the web build. Mutations work for the current
/// browser session but are not persisted anywhere.
pub struct MemoryStore {
    snapshot: RefCell<ProjectSnapshot>,
}

impl MemoryStore {
    pub fn new(snapshot: ProjectSnapshot) -> Self {
        Self {
            snapshot: RefCell::new(snapshot),
        }
    }

    pub fn snapshot(&self) -> ProjectSnapshot {
        self.snapshot.borrow().clone()
    }
}

macro_rules! memory_collection {
    ($load:ident, $save:ident, $delete:ident, $field:ident, $ty:ty, $get_id:expr) => {
        fn $load(&self) -> Vec<$ty> {
            self.snapshot.borrow().$field.clone()
        }

        fn $save(&self, item: &$ty) {
            let mut snap = self.snapshot.borrow_mut();
            if let Some(existing) = snap
                .$field
                .iter_mut()
                .find(|d| ($get_id)(d) == ($get_id)(item))
            {
                *existing = item.clone();
            } else {
                snap.$field.push(item.clone());
            }
        }

        fn $delete(&self, id: Uuid) {
            self.snapshot
                .borrow_mut()
                .$field
                .retain(|d| ($get_id)(d) != id);
        }
    };
}

impl Store for MemoryStore {
    fn load_events(&self) -> Vec<EventDoc> {
        self.snapshot.borrow().events.clone()
    }

    fn save_event(&self, item: &EventDoc) {
        let mut snap = self.snapshot.borrow_mut();
        if let Some(existing) = snap.events.iter_mut().find(|d| d.info.id == item.info.id) {
            *existing = item.clone();
        } else {
            snap.events.push(item.clone());
        }
    }

    fn delete_event(&self, id: Uuid) {
        self.snapshot
            .borrow_mut()
            .events
            .retain(|d| d.info.id != id);
    }

    memory_collection!(
        load_connections,
        save_connection,
        delete_connection,
        connections,
        ConnectionDoc,
        |d: &ConnectionDoc| d.info.id
    );
    memory_collection!(
        load_tags,
        save_tag,
        delete_tag,
        tags,
        TagDoc,
        |d: &TagDoc| d.id
    );
    memory_collection!(
        load_sources,
        save_source,
        delete_source,
        sources,
        SourceDoc,
        |d: &SourceDoc| d.id
    );
    memory_collection!(
        load_conn_types,
        save_conn_type,
        delete_conn_type,
        conn_types,
        ConnectionTypeDoc,
        |d: &ConnectionTypeDoc| d.id
    );
    memory_collection!(
        load_saved_views,
        save_saved_view,
        delete_saved_view,
        saved_views,
        SavedViewDoc,
        |d: &SavedViewDoc| d.id
    );
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::BonsaiStore;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use bonsaidb::core::schema::SerializedCollection;
    use bonsaidb::local::Database;

    use super::*;

    /// BonsaiDB-backed store for the desktop build.
    pub struct BonsaiStore {
        pub(crate) db: Database,
    }

    impl BonsaiStore {
        pub fn new(db: Database) -> Self {
            Self { db }
        }

        pub fn clone_db(&self) -> Database {
            self.db.clone()
        }
    }

    macro_rules! bonsai_collection {
        ($load:ident, $save:ident, $delete:ident, $ty:ty, $get_id:expr) => {
            fn $load(&self) -> Vec<$ty> {
                <$ty>::all(&self.db)
                    .query()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| d.contents)
                    .collect()
            }

            fn $save(&self, item: &$ty) {
                let docs = <$ty>::all(&self.db).query().unwrap_or_default();
                for mut doc in docs {
                    if ($get_id)(&doc.contents) == ($get_id)(item) {
                        doc.contents = item.clone();
                        doc.update(&self.db).ok();
                        return;
                    }
                }
                item.clone().push_into(&self.db).ok();
            }

            fn $delete(&self, id: Uuid) {
                let docs = <$ty>::all(&self.db).query().unwrap_or_default();
                for doc in docs {
                    if ($get_id)(&doc.contents) == id {
                        doc.delete(&self.db).ok();
                        break;
                    }
                }
            }
        };
    }

    impl Store for BonsaiStore {
        fn clone_bonsai_db(&self) -> Option<Database> {
            Some(self.db.clone())
        }

        fn load_events(&self) -> Vec<EventDoc> {
            EventDoc::all(&self.db)
                .query()
                .unwrap_or_default()
                .into_iter()
                .map(|d| {
                    let mut event = d.contents;
                    event.bonsai_key = d.header.id;
                    event
                })
                .collect()
        }

        fn save_event(&self, item: &EventDoc) {
            if item.bonsai_key != 0 {
                if let Ok(Some(mut doc)) = EventDoc::get(&item.bonsai_key, &self.db) {
                    doc.contents = item.clone();
                    doc.update(&self.db).ok();
                    return;
                }
            }
            // bonsai_key unknown (new event) — scan to avoid duplicates
            let docs = EventDoc::all(&self.db).query().unwrap_or_default();
            for mut doc in docs {
                if doc.contents.info.id == item.info.id {
                    doc.contents = item.clone();
                    doc.update(&self.db).ok();
                    return;
                }
            }
            item.clone().push_into(&self.db).ok();
        }

        fn save_events_batch(&self, items: &[EventDoc]) {
            if items.is_empty() {
                return;
            }
            let existing: std::collections::HashMap<Uuid, _> = EventDoc::all(&self.db)
                .query()
                .unwrap_or_default()
                .into_iter()
                .map(|d| (d.contents.info.id, d))
                .collect();
            let mut to_insert = Vec::new();
            for item in items {
                if let Some(mut doc) = existing.get(&item.info.id).cloned() {
                    doc.contents = item.clone();
                    doc.update(&self.db).ok();
                } else {
                    to_insert.push(item.clone());
                }
            }
            if !to_insert.is_empty() {
                EventDoc::push_all(to_insert, &self.db).ok();
            }
        }

        fn delete_event(&self, id: Uuid) {
            let docs = EventDoc::all(&self.db).query().unwrap_or_default();
            for doc in docs {
                if doc.contents.info.id == id {
                    doc.delete(&self.db).ok();
                    break;
                }
            }
        }

        bonsai_collection!(
            load_connections,
            save_connection,
            delete_connection,
            ConnectionDoc,
            |d: &ConnectionDoc| d.info.id
        );
        bonsai_collection!(load_tags, save_tag, delete_tag, TagDoc, |d: &TagDoc| d.id);
        bonsai_collection!(
            load_sources,
            save_source,
            delete_source,
            SourceDoc,
            |d: &SourceDoc| d.id
        );
        bonsai_collection!(
            load_conn_types,
            save_conn_type,
            delete_conn_type,
            ConnectionTypeDoc,
            |d: &ConnectionTypeDoc| d.id
        );
        bonsai_collection!(
            load_saved_views,
            save_saved_view,
            delete_saved_view,
            SavedViewDoc,
            |d: &SavedViewDoc| d.id
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn sample() -> ProjectSnapshot {
        let source = SourceDoc::local();
        let tag = TagDoc {
            id: Uuid::new_v4(),
            name: "Science".into(),
            prefix: vec![],
            order: 1,
            bg_color: None,
            text_color: None,
        };
        let mut event = EventDoc::new("Discovery", source.id);
        event.info.tags.insert(tag.id);
        let mut conn_type = ConnectionTypeDoc::new("causes");
        conn_type.color = [1, 2, 3];
        let conn = ConnectionDoc::new("links", conn_type.id);
        ProjectSnapshot {
            project_name: "Test".into(),
            events: vec![event],
            connections: vec![conn],
            tags: vec![tag],
            sources: vec![source],
            conn_types: vec![conn_type],
            saved_views: vec![SavedViewDoc {
                id: Uuid::new_v4(),
                name: "View".into(),
                filter: FilterState::show_all(),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn memory_store_crud_all_collections() {
        let snap = sample();
        let store = MemoryStore::new(snap.clone());

        assert_eq!(store.load_events(), snap.events);
        assert_eq!(store.load_connections(), snap.connections);
        assert_eq!(store.load_tags(), snap.tags);
        assert_eq!(store.load_sources(), snap.sources);
        assert_eq!(store.load_conn_types(), snap.conn_types);
        assert_eq!(store.load_saved_views(), snap.saved_views);

        // Update existing by UUID.
        let mut event = snap.events[0].clone();
        event.info.name = "Renamed".into();
        store.save_event(&event);
        assert_eq!(store.load_events().len(), 1);
        assert_eq!(store.load_events()[0].info.name, "Renamed");

        // Insert new.
        let new_tag = TagDoc {
            id: Uuid::new_v4(),
            name: "Art".into(),
            prefix: vec![],
            order: 2,
            bg_color: None,
            text_color: None,
        };
        store.save_tag(&new_tag);
        let mut source = snap.sources[0].clone();
        source.name = "Other".into();
        store.save_source(&source);
        let mut conn = snap.connections[0].clone();
        conn.events = HashSet::from([event.info.id]);
        store.save_connection(&conn);
        let mut ct = snap.conn_types[0].clone();
        ct.name = "enhances".into();
        store.save_conn_type(&ct);
        let mut view = snap.saved_views[0].clone();
        view.name = "Renamed view".into();
        store.save_saved_view(&view);

        assert_eq!(store.load_tags().len(), 2);
        assert_eq!(store.load_sources()[0].name, "Other");
        assert_eq!(store.load_connections()[0].events.len(), 1);
        assert_eq!(store.load_conn_types()[0].name, "enhances");
        assert_eq!(store.load_saved_views()[0].name, "Renamed view");

        // Delete.
        store.delete_event(event.info.id);
        store.delete_tag(snap.tags[0].id);
        store.delete_source(snap.sources[0].id);
        store.delete_connection(snap.connections[0].info.id);
        store.delete_conn_type(snap.conn_types[0].id);
        store.delete_saved_view(snap.saved_views[0].id);

        let after = store.snapshot();
        assert!(after.events.is_empty());
        assert_eq!(after.tags.len(), 1);
        assert_eq!(after.tags[0].name, "Art");
        assert!(after.sources.is_empty());
        assert!(after.connections.is_empty());
        assert!(after.conn_types.is_empty());
        assert!(after.saved_views.is_empty());
    }
}
