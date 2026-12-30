#[cfg(not(target_arch = "wasm32"))]
use bonsaidb::core::schema::Collection;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(Collection))]
#[cfg_attr(not(target_arch = "wasm32"), collection(name = "tags"))]
pub struct TagDoc {
    pub id: Uuid,
    pub name: String,
    pub prefix: Vec<Uuid>, // ordered parent tag IDs forming the path
    #[serde(default)]
    pub order: u32, // lower = lower priority; last (highest) wins
    #[serde(default)]
    pub bg_color: Option<[u8; 3]>,
    #[serde(default)]
    pub text_color: Option<[u8; 3]>,
}

impl TagDoc {
    pub fn full_name(&self, all_tags: &[TagDoc]) -> String {
        let by_id: HashMap<Uuid, &TagDoc> = all_tags.iter().map(|t| (t.id, t)).collect();
        self.full_name_with(&by_id)
    }

    /// Build the full `A::B::C` path using a prebuilt id→tag index.
    pub fn full_name_with(&self, by_id: &HashMap<Uuid, &TagDoc>) -> String {
        let mut parts: Vec<&str> = self
            .prefix
            .iter()
            .filter_map(|pid| by_id.get(pid).map(|t| t.name.as_str()))
            .collect();
        parts.push(&self.name);
        parts.join("::")
    }
}

// Embedded in every Event and Connection — not a separate collection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InfoPart {
    pub id: Uuid,
    pub name: String,
    pub tags: HashSet<Uuid>,
    pub description: String, // markdown
}

impl InfoPart {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            tags: HashSet::new(),
            description: String::new(),
        }
    }
}

/// before: IDs of events this event must come BEFORE (this → before_id)
/// after:  IDs of events that must come BEFORE this event (after_id → this)
/// time:   optional absolute timestamp; displayed in canvas, does not override DAG order yet
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(Collection))]
#[cfg_attr(not(target_arch = "wasm32"), collection(name = "events"))]
pub struct EventDoc {
    pub info: InfoPart,
    #[serde(default)]
    pub time: Option<DateTime<Utc>>,
    pub before: HashSet<Uuid>,
    pub after: HashSet<Uuid>,
    #[serde(default)]
    pub sources: HashSet<Uuid>,
    /// BonsaiDB primary key — set after loading, never persisted to DB.
    #[serde(skip)]
    pub bonsai_key: u64,
}

impl EventDoc {
    pub fn new(name: impl Into<String>, source_id: Uuid) -> Self {
        Self {
            info: InfoPart::new(name),
            time: None,
            before: HashSet::new(),
            after: HashSet::new(),
            sources: HashSet::from([source_id]),
            bonsai_key: 0,
        }
    }

    pub fn is_unplaced(&self) -> bool {
        self.before.is_empty() && self.after.is_empty()
    }
}

/// Display order used by the canvas/navbar: newest timed events first,
/// timeless events last sorted by name.
pub fn event_display_order(a: &EventDoc, b: &EventDoc) -> Ordering {
    match (a.time, b.time) {
        (Some(ta), Some(tb)) => tb.cmp(&ta).then(a.info.id.cmp(&b.info.id)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.info.name.cmp(&b.info.name),
    }
}

fn default_conn_color() -> [u8; 3] {
    [100, 180, 255]
}

/// Dynamic connection type — user defines these in the DB.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(Collection))]
#[cfg_attr(not(target_arch = "wasm32"), collection(name = "connection-types"))]
pub struct ConnectionTypeDoc {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_conn_color")]
    pub color: [u8; 3],
}

impl ConnectionTypeDoc {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            color: default_conn_color(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(Collection))]
#[cfg_attr(not(target_arch = "wasm32"), collection(name = "connections"))]
pub struct ConnectionDoc {
    pub info: InfoPart,
    pub events: HashSet<Uuid>,
    pub connection_type: Uuid,
}

impl ConnectionDoc {
    pub fn new(name: impl Into<String>, connection_type: Uuid) -> Self {
        Self {
            info: InfoPart::new(name),
            events: HashSet::new(),
            connection_type,
        }
    }
}

/// Source — represents a data origin (local editing, RSS, etc.).
/// update_fn is not serialized; concrete sources implement it in code.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(Collection))]
#[cfg_attr(not(target_arch = "wasm32"), collection(name = "sources"))]
pub struct SourceDoc {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub source_id: Option<String>, // external identifier used by plugins
    pub last_synced: Option<DateTime<Utc>>,
    pub default_folder: Option<String>,
    #[serde(default)]
    pub tags: HashSet<Uuid>,
}

impl SourceDoc {
    pub fn local() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "Local".into(),
            source_id: None,
            last_synced: None,
            default_folder: None,
            tags: HashSet::new(),
        }
    }
}

/// Spacing of events along the time axis.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub enum TimeSpacing {
    /// Fixed pixel gap between every event (current default).
    #[default]
    Constant,
    /// Gap proportional to actual time difference between events.
    Proportional,
    /// Events spread evenly across the available viewport — no time-axis scrolling.
    Spread,
}

fn default_source_gap() -> f32 {
    20.0
}

fn default_compact_source_cols() -> bool {
    true
}

fn default_time_format() -> String {
    "%Y-%m-%d".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FilterState {
    pub tag_query: String,
    pub name_query: String,
    pub desc_query: String,
    pub show_events: bool,
    pub show_connections: bool,
    #[serde(default)]
    pub source_ids: HashSet<Uuid>, // empty = all sources
    #[serde(default)]
    pub partial_conn_match: bool,
    #[serde(default)]
    pub graph_horizontal: bool,
    #[serde(default)]
    pub time_spacing: TimeSpacing,
    /// Pixel gap between adjacent source lanes.
    #[serde(default = "default_source_gap")]
    pub source_gap: f32,
    /// Show non-linear timestamp labels next to each event on the time axis.
    #[serde(default)]
    pub show_time_axis: bool,
    /// false = left side (vertical) / top (horizontal); true = right / bottom.
    #[serde(default)]
    pub time_axis_right: bool,
    /// chrono format string for time axis labels. Default: date only.
    #[serde(default = "default_time_format")]
    pub time_format: String,
    /// Show a fixed bar below the timeline with source names.
    #[serde(default)]
    pub show_source_bar: bool,
    /// Allow multiple sources to share one column (compact layout).
    /// Forced false when show_source_bar is true.
    #[serde(default = "default_compact_source_cols")]
    pub compact_source_cols: bool,
    /// Show a column of star/useless quick-action buttons next to each event row.
    #[serde(default)]
    pub show_star_axis: bool,
    /// Show a column with aukro price + cheapest shipping total next to each event row.
    #[serde(default)]
    pub show_price_axis: bool,
    /// Show a column with aukro watchers/bidders count next to each event row.
    #[serde(default)]
    pub show_watchers_axis: bool,
    /// Show inline YouTube thumbnails below event labels (increases row step to 90 px).
    #[serde(default)]
    pub show_yt_thumbnails: bool,
    /// Display order of view plugin axes (by plugin name). Empty = registration order.
    #[serde(default)]
    pub axis_order: Vec<String>,
}

impl FilterState {
    /// Returns true if the fields that drive layout (column/row assignment) differ.
    /// Excludes render-only fields: time_format, show_time_axis, time_axis_right.
    pub fn layout_changed_vs(&self, other: &FilterState) -> bool {
        self.tag_query != other.tag_query
            || self.name_query != other.name_query
            || self.desc_query != other.desc_query
            || self.show_events != other.show_events
            || self.show_connections != other.show_connections
            || self.source_ids != other.source_ids
            || self.partial_conn_match != other.partial_conn_match
            || self.graph_horizontal != other.graph_horizontal
            || self.time_spacing != other.time_spacing
            || self.source_gap != other.source_gap
            || self.show_source_bar != other.show_source_bar
            || self.compact_source_cols != other.compact_source_cols
            || self.show_star_axis != other.show_star_axis
            || self.show_price_axis != other.show_price_axis
            || self.show_watchers_axis != other.show_watchers_axis
            || self.show_yt_thumbnails != other.show_yt_thumbnails
            || self.axis_order != other.axis_order
    }
}

impl Default for FilterState {
    fn default() -> Self {
        Self {
            tag_query: String::new(),
            name_query: String::new(),
            desc_query: String::new(),
            show_events: false,
            show_connections: false,
            source_ids: HashSet::new(),
            partial_conn_match: false,
            graph_horizontal: false,
            time_spacing: TimeSpacing::Constant,
            source_gap: 20.0,
            show_time_axis: false,
            time_axis_right: false,
            time_format: default_time_format(),
            show_source_bar: false,
            compact_source_cols: true,
            show_star_axis: false,
            show_price_axis: false,
            show_watchers_axis: false,
            show_yt_thumbnails: false,
            axis_order: Vec::new(),
        }
    }
}

impl FilterState {
    pub fn show_all() -> Self {
        Self {
            show_events: true,
            show_connections: true,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(Collection))]
#[cfg_attr(not(target_arch = "wasm32"), collection(name = "saved-views"))]
pub struct SavedViewDoc {
    pub id: Uuid,
    pub name: String,
    pub filter: FilterState,
}
