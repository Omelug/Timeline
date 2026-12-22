use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::store::Store;

/// Portable, versioned snapshot of all project collections.
///
/// This is the data format consumed by the web build and written by
/// `timeline-export`. It intentionally contains no BonsaiDB internal keys.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectSnapshot {
    #[serde(default = "default_format_version")]
    pub format_version: u32,
    #[serde(default)]
    pub project_name: String,
    #[serde(default)]
    pub exported_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub events: Vec<EventDoc>,
    #[serde(default)]
    pub connections: Vec<ConnectionDoc>,
    #[serde(default)]
    pub tags: Vec<TagDoc>,
    #[serde(default)]
    pub sources: Vec<SourceDoc>,
    #[serde(default)]
    pub conn_types: Vec<ConnectionTypeDoc>,
    #[serde(default)]
    pub saved_views: Vec<SavedViewDoc>,
}

fn default_format_version() -> u32 {
    1
}

impl Default for ProjectSnapshot {
    fn default() -> Self {
        Self {
            format_version: default_format_version(),
            project_name: String::new(),
            exported_at: None,
            events: Vec::new(),
            connections: Vec::new(),
            tags: Vec::new(),
            sources: Vec::new(),
            conn_types: Vec::new(),
            saved_views: Vec::new(),
        }
    }
}

impl ProjectSnapshot {
    pub fn new(project_name: impl Into<String>) -> Self {
        Self {
            project_name: project_name.into(),
            exported_at: Some(Utc::now()),
            ..Default::default()
        }
    }

    /// Build a snapshot by loading every collection from a `Store`.
    pub fn from_store(store: &dyn Store, project_name: impl Into<String>) -> Self {
        Self {
            project_name: project_name.into(),
            exported_at: Some(Utc::now()),
            events: store.load_events(),
            connections: store.load_connections(),
            tags: store.load_tags(),
            sources: store.load_sources(),
            conn_types: store.load_conn_types(),
            saved_views: store.load_saved_views(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use uuid::Uuid;

    fn sample_snapshot() -> ProjectSnapshot {
        let tag = TagDoc {
            id: Uuid::new_v4(),
            name: "History".into(),
            prefix: vec![],
            order: 2,
            bg_color: Some([10, 20, 30]),
            text_color: Some([200, 210, 220]),
        };
        let source = SourceDoc {
            id: Uuid::new_v4(),
            name: "Local".into(),
            source_id: Some("local".into()),
            last_synced: Some(Utc::now()),
            default_folder: Some("/tmp".into()),
            tags: HashSet::from([tag.id]),
        };
        let mut event = EventDoc::new("Timeline launch", source.id);
        event.info.description = "**hello**".into();
        event.info.tags.insert(tag.id);
        event.time = Some(DateTime::from_timestamp(1_700_000_000, 0).unwrap());

        let conn_type = ConnectionTypeDoc::new("causes");
        let mut conn = ConnectionDoc::new("related", conn_type.id);
        conn.info.tags.insert(tag.id);
        conn.events.insert(event.info.id);

        let view = SavedViewDoc {
            id: Uuid::new_v4(),
            name: "Everything".into(),
            filter: FilterState::show_all(),
        };

        ProjectSnapshot {
            project_name: "My project".into(),
            events: vec![event],
            connections: vec![conn],
            tags: vec![tag],
            sources: vec![source],
            conn_types: vec![conn_type],
            saved_views: vec![view],
            ..Default::default()
        }
    }

    #[test]
    fn snapshot_json_roundtrip_preserves_all_collections() {
        let mut original = sample_snapshot();
        original.format_version = 1;
        let json = serde_json::to_string_pretty(&original).unwrap();
        let decoded: ProjectSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, original);
        assert_eq!(decoded.format_version, 1);
        assert_eq!(decoded.project_name, "My project");
    }

    #[test]
    fn missing_collections_default_to_empty() {
        let decoded: ProjectSnapshot = serde_json::from_str("{}").unwrap();
        assert_eq!(decoded.format_version, 1);
        assert!(decoded.events.is_empty());
        assert!(decoded.connections.is_empty());
        assert!(decoded.tags.is_empty());
        assert!(decoded.sources.is_empty());
        assert!(decoded.conn_types.is_empty());
        assert!(decoded.saved_views.is_empty());
    }

    #[test]
    fn bonsai_key_is_not_serialized() {
        let mut snap = sample_snapshot();
        snap.events[0].bonsai_key = 42;
        let json = serde_json::to_string(&snap).unwrap();
        assert!(!json.contains("bonsai_key"));
    }

    #[test]
    fn from_store_copies_every_collection() {
        use crate::store::MemoryStore;

        let snap = sample_snapshot();
        let store = MemoryStore::new(snap.clone());
        let loaded = ProjectSnapshot::from_store(&store, "copy");
        assert_eq!(loaded.project_name, "copy");
        assert_eq!(loaded.events, snap.events);
        assert_eq!(loaded.connections, snap.connections);
        assert_eq!(loaded.tags, snap.tags);
        assert_eq!(loaded.sources, snap.sources);
        assert_eq!(loaded.conn_types, snap.conn_types);
        assert_eq!(loaded.saved_views, snap.saved_views);
    }
}
