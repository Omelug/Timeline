use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::*;
use crate::store::Store;

// ── NDJSON record type ─────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Record {
    Event(EventDoc),
    Tag(TagDoc),
    Source(SourceDoc),
    Connection(ConnectionDoc),
    ConnType(ConnectionTypeDoc),
    View(SavedViewDoc),
}

#[derive(Serialize, Deserialize)]
struct NdjsonHeader {
    #[serde(default = "default_format_version")]
    format_version: u32,
    #[serde(default)]
    project_name: String,
    #[serde(default)]
    exported_at: Option<DateTime<Utc>>,
}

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

    /// Serialize to NDJSON: one JSON object per line, type-tagged after the header.
    /// Git diffs show exactly which records changed.
    pub fn to_ndjson(&self) -> String {
        let header = NdjsonHeader {
            format_version: self.format_version,
            project_name: self.project_name.clone(),
            exported_at: self.exported_at,
        };
        let mut out = serde_json::to_string(&header).unwrap_or_default();
        let mut push = |r: Record| {
            out.push('\n');
            if let Ok(s) = serde_json::to_string(&r) { out.push_str(&s); }
        };
        for x in &self.tags       { push(Record::Tag(x.clone())); }
        for x in &self.sources    { push(Record::Source(x.clone())); }
        for x in &self.conn_types { push(Record::ConnType(x.clone())); }
        for x in &self.connections { push(Record::Connection(x.clone())); }
        for x in &self.saved_views { push(Record::View(x.clone())); }
        for x in &self.events     { push(Record::Event(x.clone())); }
        out
    }

    /// Parse NDJSON produced by `to_ndjson`, with fallback to the old single-object JSON.
    pub fn from_ndjson(text: &str) -> Result<Self, serde_json::Error> {
        // Detect NDJSON: multiple non-empty lines each starting with `{`
        let mut lines = text.lines().filter(|l| !l.is_empty());
        let first = lines.next().unwrap_or("");
        let is_ndjson = text.contains('\n') && !first.contains("\"events\"");
        if !is_ndjson {
            return serde_json::from_str(text);
        }

        let header: NdjsonHeader = serde_json::from_str(first)?;
        let mut snap = Self {
            format_version: header.format_version,
            project_name: header.project_name,
            exported_at: header.exported_at,
            ..Default::default()
        };
        for line in lines {
            match serde_json::from_str::<Record>(line) {
                Ok(Record::Event(x))      => snap.events.push(x),
                Ok(Record::Tag(x))        => snap.tags.push(x),
                Ok(Record::Source(x))     => snap.sources.push(x),
                Ok(Record::Connection(x)) => snap.connections.push(x),
                Ok(Record::ConnType(x))   => snap.conn_types.push(x),
                Ok(Record::View(x))       => snap.saved_views.push(x),
                Err(_) => {}  // skip unknown record types for forward compat
            }
        }
        Ok(snap)
    }

    /// Merge two snapshots: union all records by ID.
    /// For records with the same ID on both sides, the snapshot with the newer
    /// `exported_at` wins (last-writer wins per file timestamp).
    pub fn merge(mut local: Self, remote: Self) -> Self {
        use uuid::Uuid;
        use std::collections::HashSet as HSet;

        let prefer_local = local.exported_at.unwrap_or_default()
            >= remote.exported_at.unwrap_or_default();

        fn merge_vec<T: Clone>(
            base: &mut Vec<T>,
            other: Vec<T>,
            id_of: impl Fn(&T) -> Uuid,
            prefer_base: bool,
        ) {
            let existing: HSet<Uuid> = base.iter().map(|x| id_of(x)).collect();
            for item in other {
                let id = id_of(&item);
                if !existing.contains(&id) {
                    base.push(item);
                } else if !prefer_base {
                    if let Some(pos) = base.iter().position(|x| id_of(x) == id) {
                        base[pos] = item;
                    }
                }
            }
        }

        merge_vec(&mut local.events,      remote.events,      |e| e.info.id,  prefer_local);
        merge_vec(&mut local.connections, remote.connections,  |c| c.info.id,  prefer_local);
        merge_vec(&mut local.tags,        remote.tags,         |t| t.id,        prefer_local);
        merge_vec(&mut local.sources,     remote.sources,      |s| s.id,        prefer_local);
        merge_vec(&mut local.conn_types,  remote.conn_types,   |c| c.id,        prefer_local);
        merge_vec(&mut local.saved_views, remote.saved_views,  |v| v.id,        prefer_local);

        local.exported_at = Some(Utc::now());
        local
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
    fn ndjson_roundtrip_preserves_all_collections() {
        let original = sample_snapshot();
        let ndjson = original.to_ndjson();
        // Each line must be valid JSON
        for line in ndjson.lines() {
            assert!(serde_json::from_str::<serde_json::Value>(line).is_ok(), "bad line: {line}");
        }
        let decoded = ProjectSnapshot::from_ndjson(&ndjson).unwrap();
        assert_eq!(decoded.events, original.events);
        assert_eq!(decoded.tags, original.tags);
        assert_eq!(decoded.sources, original.sources);
        assert_eq!(decoded.connections, original.connections);
        assert_eq!(decoded.conn_types, original.conn_types);
        assert_eq!(decoded.saved_views, original.saved_views);
        assert_eq!(decoded.project_name, original.project_name);
    }

    #[test]
    fn ndjson_fallback_parses_old_json_format() {
        let original = sample_snapshot();
        let old_json = serde_json::to_string(&original).unwrap();
        let decoded = ProjectSnapshot::from_ndjson(&old_json).unwrap();
        assert_eq!(decoded.events, original.events);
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

    fn make_tag(id: Uuid, name: &str) -> TagDoc {
        TagDoc { id, name: name.into(), prefix: vec![], order: 0, bg_color: None, text_color: None }
    }

    #[test]
    fn merge_unions_disjoint_records() {
        let id_a = Uuid::new_v4();
        let id_b = Uuid::new_v4();
        let mut local = ProjectSnapshot::default();
        local.tags = vec![make_tag(id_a, "A")];
        let mut remote = ProjectSnapshot::default();
        remote.tags = vec![make_tag(id_b, "B")];
        let merged = ProjectSnapshot::merge(local, remote);
        assert_eq!(merged.tags.len(), 2);
        assert!(merged.tags.iter().any(|t| t.name == "A"));
        assert!(merged.tags.iter().any(|t| t.name == "B"));
    }

    #[test]
    fn merge_conflict_newer_exported_at_wins() {
        let old_time = DateTime::from_timestamp(1000, 0).unwrap();
        let new_time = DateTime::from_timestamp(2000, 0).unwrap();
        let shared_id = Uuid::new_v4();

        let mut local = ProjectSnapshot::default();
        local.exported_at = Some(new_time);
        local.tags = vec![make_tag(shared_id, "local-newer")];

        let mut remote = ProjectSnapshot::default();
        remote.exported_at = Some(old_time);
        remote.tags = vec![make_tag(shared_id, "remote-older")];

        let merged = ProjectSnapshot::merge(local, remote);
        assert_eq!(merged.tags.len(), 1);
        assert_eq!(merged.tags[0].name, "local-newer");
    }

    #[test]
    fn merge_conflict_older_local_loses() {
        let old_time = DateTime::from_timestamp(1000, 0).unwrap();
        let new_time = DateTime::from_timestamp(2000, 0).unwrap();
        let shared_id = Uuid::new_v4();

        let mut local = ProjectSnapshot::default();
        local.exported_at = Some(old_time);
        local.tags = vec![make_tag(shared_id, "local-older")];

        let mut remote = ProjectSnapshot::default();
        remote.exported_at = Some(new_time);
        remote.tags = vec![make_tag(shared_id, "remote-newer")];

        let merged = ProjectSnapshot::merge(local, remote);
        assert_eq!(merged.tags.len(), 1);
        assert_eq!(merged.tags[0].name, "remote-newer");
    }

    #[test]
    fn merge_keeps_additions_from_both_sides_regardless_of_timestamp() {
        let old_time = DateTime::from_timestamp(1000, 0).unwrap();
        let new_time = DateTime::from_timestamp(2000, 0).unwrap();
        let id_shared = Uuid::new_v4();
        let id_local_only = Uuid::new_v4();
        let id_remote_only = Uuid::new_v4();

        let mut local = ProjectSnapshot::default();
        local.exported_at = Some(old_time);
        local.tags = vec![make_tag(id_shared, "shared-local"), make_tag(id_local_only, "local-only")];

        let mut remote = ProjectSnapshot::default();
        remote.exported_at = Some(new_time);
        remote.tags = vec![make_tag(id_shared, "shared-remote"), make_tag(id_remote_only, "remote-only")];

        let merged = ProjectSnapshot::merge(local, remote);
        assert_eq!(merged.tags.len(), 3, "union of all three unique IDs");
        assert!(merged.tags.iter().any(|t| t.name == "local-only"), "local-only addition kept");
        assert!(merged.tags.iter().any(|t| t.name == "remote-only"), "remote-only addition kept");
        // remote wins on conflict because remote exported_at is newer
        assert!(merged.tags.iter().any(|t| t.name == "shared-remote"), "conflict resolved to newer remote");
    }
}
