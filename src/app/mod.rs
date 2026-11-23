use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use bonsaidb::{core::schema::SerializedCollection, local::Database};
use chrono::Timelike;
use egui::{CentralPanel, Color32, FontId, ScrollArea, SidePanel, TopBottomPanel};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use egui_extras::DatePickerButton;
use uuid::Uuid;

use crate::{
    db,
    filter::{connection_visible, event_visible},
    keybinds::KeybindsConfig,
    model::*,
    plugin::{ImportData, ImportQueue},
    profiler::Profiler,
    sort::sort_events,
    workers::WorkerRegistry,
};

mod canvas;
mod graph_layout;
mod connections;
mod navbar;
mod right_panel;
mod settings;
mod sources_panel;
mod plugins_panel;
mod tags;
mod top_bar;
mod workers_panel;
mod tests;

// ── Shared types ──────────────────────────────────────────────────────────────

#[derive(serde::Serialize, serde::Deserialize, Default)]
pub(super) struct AppSettings {
    pub restart_workers_on_startup: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) enum Tab {
    #[default]
    File,
    Tags,
    Connections,
    Sources,
    Plugins,
    Workers,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Selected {
    Event(Uuid),
    Connection(Uuid),
}

pub(super) enum UndoOp {
    Event(EventDoc),
    Connection(ConnectionDoc),
    CreateEvent(Uuid),
    CreateConnection(Uuid),
    DeleteEvent(EventDoc),
    DeleteConnection(ConnectionDoc),
    Multi(Vec<UndoOp>),
}

pub(super) const MAX_UNDO: usize = 100;

// Shared Ctrl/Shift selection state for UUID-keyed panels (Tags, Connection Types).
#[derive(Default)]
pub(super) struct PanelSel {
    pub primary: Option<Uuid>,
    pub extra: HashSet<Uuid>,
}

impl PanelSel {
    pub fn is_sel(&self, id: Uuid) -> bool {
        self.primary == Some(id) || self.extra.contains(&id)
    }
    pub fn count(&self) -> usize {
        usize::from(self.primary.is_some()) + self.extra.len()
    }
    pub fn all_selected(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.primary.iter().copied().chain(self.extra.iter().copied())
    }
    pub fn click(&mut self, id: Uuid, ctrl: bool, shift: bool, ordered: &[Uuid]) {
        if ctrl {
            if self.primary == Some(id) {
                self.primary = self.extra.iter().next().cloned();
                if let Some(p) = self.primary { self.extra.remove(&p); }
            } else if self.extra.contains(&id) {
                self.extra.remove(&id);
            } else {
                if let Some(p) = self.primary { self.extra.insert(p); }
                self.primary = Some(id);
            }
        } else if shift {
            if let Some(anchor) = self.primary {
                let ai = ordered.iter().position(|x| *x == anchor);
                let bi = ordered.iter().position(|x| *x == id);
                if let (Some(ai), Some(bi)) = (ai, bi) {
                    let (lo, hi) = if ai <= bi { (ai, bi) } else { (bi, ai) };
                    self.extra.clear();
                    for i in lo..=hi {
                        let oid = ordered[i];
                        if Some(oid) != self.primary { self.extra.insert(oid); }
                    }
                }
            } else {
                self.primary = Some(id);
            }
        } else {
            self.primary = Some(id);
            self.extra.clear();
        }
    }
    pub fn clear(&mut self) {
        self.primary = None;
        self.extra.clear();
    }
}

pub(super) struct AddEvent {
    pub name: String,
    pub description: String,
    pub use_time: bool,
    pub date: chrono::NaiveDate,
    pub hour: u32,
    pub minute: u32,
}

impl Default for AddEvent {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            use_time: false,
            date: chrono::Utc::now().date_naive(),
            hour: 0,
            minute: 0,
        }
    }
}

pub(super) struct AddConnection {
    pub name: String,
    pub description: String,
    pub type_id: Option<Uuid>,
    pub event_ids: HashSet<Uuid>,
    pub event_search: String,
    pub ev_cursor: Option<usize>,
}

impl AddConnection {
    pub fn new(default_type: Option<Uuid>) -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            type_id: default_type,
            event_ids: HashSet::new(),
            event_search: String::new(),
            ev_cursor: None,
        }
    }
}

pub(super) struct AddSource {
    pub name: String,
    pub source_id: String,
}

impl Default for AddSource {
    fn default() -> Self {
        Self { name: String::new(), source_id: String::new() }
    }
}

pub(super) struct TestRunner {
    pub scenario_idx: usize,
    pub step_idx: usize,
    // None = not run, Some(Ok(())) = pass, Some(Err(msg)) = fail
    pub results: Vec<Option<Result<(), String>>>,
    pub original_path: PathBuf, // restored when test panel closes
}

// ── App ───────────────────────────────────────────────────────────────────────

pub struct App {
    pub(super) db: Database,

    pub(super) events: Vec<EventDoc>,
    pub(super) connections: Vec<ConnectionDoc>,
    pub(super) tags: Vec<TagDoc>,
    pub(super) sources: Vec<SourceDoc>,
    pub(super) conn_types: Vec<ConnectionTypeDoc>,
    pub(super) saved_views: Vec<SavedViewDoc>,

    pub(super) ordered_ids: Vec<Uuid>,
    pub(super) conflict_ids: HashSet<Uuid>,

    pub(super) filter: FilterState,
    pub(super) selected: Option<Selected>,
    pub(super) extra_selected: HashSet<Selected>,
    pub(super) md_cache: CommonMarkCache,
    pub(super) local_source_id: Uuid,

    pub(super) add_event: Option<AddEvent>,
    pub(super) add_conn: Option<AddConnection>,
    pub(super) add_source: Option<AddSource>,
    pub(super) selected_source: Option<Uuid>,
    pub(super) last_selected_source: Option<Uuid>,
    pub(super) edit_source_id: String,
    pub(super) import_msg: String,
    pub(super) show_views: bool,

    pub(super) edit_name: String,
    pub(super) edit_desc: String,
    pub(super) edit_date: chrono::NaiveDate,
    pub(super) edit_hour: u32,
    pub(super) edit_minute: u32,
    pub(super) edit_conn_type: Option<Uuid>,
    pub(super) after_search: String,
    pub(super) after_cursor: Option<usize>,
    pub(super) before_search: String,
    pub(super) before_cursor: Option<usize>,
    pub(super) conn_event_search: String,
    pub(super) conn_ev_cursor: Option<usize>,
    pub(super) event_source_search: String,
    pub(super) ev_src_cursor: Option<usize>,
    pub(super) last_selected: Option<Selected>,

    pub(super) new_view_name: String,
    pub(super) add_conn_type_name: String,
    pub(super) add_conn_type_color: [u8; 3],
    pub(super) tag_panel_sel: PanelSel,
    pub(super) conn_type_panel_sel: PanelSel,
    pub(super) project_path: PathBuf,

    pub(super) active_tab: Tab,
    pub(super) tag_search: String,
    pub(super) edit_tag_input: String,
    pub(super) tag_input_cursor: Option<usize>,
    pub(super) tag_query_draft: String,
    pub(super) tag_query_dirty_since: Option<std::time::Instant>,
    pub(super) view_save_dirty_since: Option<std::time::Instant>,
    pub(super) conn_type_edit_id: Option<Uuid>,
    pub(super) conn_type_edit_name: String,
    pub(super) conn_type_edit_color: [u8; 3],

    pub(super) tag_edit_id: Option<Uuid>,
    pub(super) tag_edit_use_bg: bool,
    pub(super) tag_edit_bg: [u8; 3],
    pub(super) tag_edit_use_text: bool,
    pub(super) tag_edit_text: [u8; 3],

    pub(super) all_sources_unchecked: bool,
    pub(super) request_name_focus: bool,
    pub(super) undo_stack: Vec<UndoOp>,
    pub(super) redo_stack: Vec<UndoOp>,

    pub(super) active_view_id: Option<Uuid>,
    pub(super) prev_filter: FilterState,

    pub(super) show_test_panel: bool,
    pub(super) show_profiler: bool,
    pub(super) test_runner: Option<TestRunner>,

    pub(super) keybinds: KeybindsConfig,
    pub(super) show_settings: bool,
    pub(super) settings_capturing: Option<String>,

    pub(super) plugin_settings: HashMap<String, String>, // persisted per-project
    pub(super) workers: WorkerRegistry,
    pub(super) import_queue: ImportQueue,
    pub(super) proxy_list_draft: Vec<crate::proxy::ProxyListSource>,
    pub(super) proxy_cache_version: u64,
    pub(super) proxy_cache_enabled: bool,
    pub(super) proxy_cache_entries: std::sync::Arc<Vec<(String, bool, Option<chrono::DateTime<chrono::Utc>>, i32, bool, bool)>>,
    pub(super) proxy_cache_stats: std::collections::HashMap<String, crate::proxy::SourceStats>,
    pub(super) app_settings: AppSettings,
    pub(super) right_panel_width: f32,
    pub(super) desc_search_open: bool,
    pub(super) desc_search: String,
    pub(super) profiler: Profiler,

    pub(super) scroll_to_event: Option<Uuid>,

    // Canvas cache — rebuilt only when data or filter changes
    pub(super) data_version: u64,
    pub(super) timeline_cache_ids: Vec<Uuid>,
    pub(super) timeline_cache_event_row: HashMap<Uuid, usize>,
    pub(super) timeline_cache_conn_ids: Vec<Uuid>,
    pub(super) timeline_cache_src_lane_map: HashMap<Uuid, usize>,  // src_id → assigned column
    pub(super) timeline_cache_conn_col_map: HashMap<Uuid, usize>,  // conn_id → assigned column
    pub(super) timeline_cache_orphan_col: usize,
    pub(super) timeline_cache_orphan_rows: Vec<usize>,
    pub(super) timeline_cache_total_cols: usize,
    pub(super) timeline_cache_src_rows: HashMap<Uuid, Vec<usize>>,
    pub(super) timeline_cache_conn_rows: HashMap<Uuid, Vec<usize>>,
    pub(super) timeline_cache_version: u64,
    pub(super) timeline_cache_filter: FilterState,

    // Navbar cache — same invalidation, avoids per-frame sort + regex on descriptions
    pub(super) navbar_cache_version: u64,
    pub(super) navbar_cache_filter: FilterState,
    pub(super) navbar_cache_events: Vec<(Uuid, String, bool, bool, Option<[u8; 3]>, Option<[u8; 3]>)>,
    pub(super) navbar_cache_conns: Vec<(Uuid, String, bool)>,
}

// Free function so canvas.rs can call with explicit field refs (avoids &mut self conflict
// while Vec<&EventDoc> borrows self.events).
pub(super) fn toggle_multi(
    (selected, extra): (&mut Option<Selected>, &mut HashSet<Selected>),
    s: Selected,
) {
    if extra.contains(&s) {
        extra.remove(&s);
    } else if *selected == Some(s.clone()) && extra.is_empty() {
        *selected = None;
    } else if *selected == Some(s.clone()) {
        let next = extra.iter().next().cloned();
        *selected = next.clone();
        if let Some(n) = next { extra.remove(&n); }
    } else {
        if let Some(cur) = selected.take() { extra.insert(cur); }
        extra.insert(s);
    }
}

impl App {
    /// Open (or create) a project at `path` without needing an egui context.
    /// Used both by `new()` and by tests.
    pub fn open(path: PathBuf) -> Self {
        std::fs::create_dir_all(&path).expect("cannot create project directory");
        let db = db::open_at(&path).expect("failed to open database");
        let local_source_id = Self::ensure_local_source(&db);
        Self::ensure_default_conn_type(&db);
        crate::proxy::load(&path);
        let keybinds = Self::load_keybinds(&path);
        let plugin_settings = Self::load_plugin_settings(&path);
        let app_settings = Self::load_app_settings(&path);
        let workers = WorkerRegistry::default();
        let import_queue: ImportQueue = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let profiler_path = std::env::var_os("TIMELINE_DEBUG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| path.join(".claude/debug"))
            .join("profiler/profile_latest.json");

        let mut app = Self {
            db,
            project_path: path,
            events: vec![],
            connections: vec![],
            tags: vec![],
            sources: vec![],
            conn_types: vec![],
            saved_views: vec![],
            ordered_ids: vec![],
            conflict_ids: HashSet::new(),
            filter: FilterState::show_all(),
            selected: None,
            extra_selected: HashSet::new(),
            md_cache: CommonMarkCache::default(),
            local_source_id,
            add_event: None,
            add_conn: None,
            add_source: None,
            selected_source: None,
            last_selected_source: None,
            edit_source_id: String::new(),
            import_msg: String::new(),
            show_views: false,
            edit_name: String::new(),
            edit_desc: String::new(),
            edit_date: chrono::Utc::now().date_naive(),
            edit_hour: 0,
            edit_minute: 0,
            edit_conn_type: None,
            after_search: String::new(),
            after_cursor: None,
            before_search: String::new(),
            before_cursor: None,
            conn_event_search: String::new(),
            conn_ev_cursor: None,
            event_source_search: String::new(),
            ev_src_cursor: None,
            last_selected: None,
            new_view_name: String::new(),
            add_conn_type_name: String::new(),
            add_conn_type_color: [100, 180, 255],
            tag_panel_sel: PanelSel::default(),
            conn_type_panel_sel: PanelSel::default(),
            active_tab: Tab::File,
            tag_search: String::new(),
            edit_tag_input: String::new(),
            tag_input_cursor: None,
            tag_query_draft: String::new(),
            tag_query_dirty_since: None,
            view_save_dirty_since: None,
            conn_type_edit_id: None,
            conn_type_edit_name: String::new(),
            conn_type_edit_color: [100, 180, 255],
            tag_edit_id: None,
            tag_edit_use_bg: false,
            tag_edit_bg: [80, 80, 80],
            tag_edit_use_text: false,
            tag_edit_text: [220, 220, 220],
            all_sources_unchecked: false,
            request_name_focus: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            active_view_id: None,
            prev_filter: FilterState::show_all(),
            show_test_panel: false,
            show_profiler: false,
            test_runner: None,
            keybinds,
            show_settings: false,
            settings_capturing: None,
            plugin_settings,
            workers,
            import_queue,
            proxy_list_draft: crate::proxy::get_list_sources(),
            proxy_cache_version: u64::MAX,
            proxy_cache_enabled: false,
            proxy_cache_entries: std::sync::Arc::new(Vec::new()),
            proxy_cache_stats: std::collections::HashMap::new(),
            app_settings,
            right_panel_width: 320.0,
            desc_search_open: false,
            desc_search: String::new(),
            profiler: Profiler::new(profiler_path),
            scroll_to_event: None,
            data_version: 0,
            timeline_cache_ids: Vec::new(),
            timeline_cache_event_row: HashMap::new(),
            timeline_cache_conn_ids: Vec::new(),
            timeline_cache_src_lane_map: HashMap::new(),
            timeline_cache_conn_col_map: HashMap::new(),
            timeline_cache_orphan_col: 0,
            timeline_cache_orphan_rows: Vec::new(),
            timeline_cache_total_cols: 1,
            timeline_cache_src_rows: HashMap::new(),
            timeline_cache_conn_rows: HashMap::new(),
            timeline_cache_version: u64::MAX, // force first build
            timeline_cache_filter: FilterState::show_all(),
            navbar_cache_version: u64::MAX,
            navbar_cache_filter: FilterState::show_all(),
            navbar_cache_events: Vec::new(),
            navbar_cache_conns: Vec::new(),
        };
        app.reload();

        // Restart workers that were active when the app last closed
        if app.app_settings.restart_workers_on_startup {
            app.respawn_saved_workers();
        }

        app
    }

    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::open(default_project_path());
        if std::env::var("TIMELINE_TEST_PANEL").is_ok() {
            app.show_test_panel = true;
            let first = std::env::var("TIMELINE_TEST_SCENARIOS")
                .ok()
                .and_then(|v| v.split(',').next()?.trim().parse().ok())
                .unwrap_or(0);
            app.open_test_scenario(first);
        }
        app
    }

    pub(super) fn open_project(&mut self, path: PathBuf) {
        std::fs::create_dir_all(&path).ok();
        match db::open_at(&path) {
            Ok(new_db) => {
                self.db = new_db;
                self.project_path = path;
                self.local_source_id = Self::ensure_local_source(&self.db);
                Self::ensure_default_conn_type(&self.db);
                self.plugin_settings = Self::load_plugin_settings(&self.project_path);
                self.app_settings = Self::load_app_settings(&self.project_path);
                crate::proxy::load(&self.project_path);
                self.proxy_list_draft = crate::proxy::get_list_sources();
                self.selected = None;
                self.extra_selected.clear();
                self.add_event = None;
                self.add_conn = None;
                self.add_source = None;
                self.selected_source = None;
                self.show_views = false;
                self.import_msg.clear();
                self.active_view_id = None;
                self.reload();
            }
            Err(e) => eprintln!("Failed to open project: {e}"),
        }
    }

    fn ensure_local_source(db: &Database) -> Uuid {
        let sources: Vec<SourceDoc> = SourceDoc::all(db).query()
            .unwrap_or_default().into_iter().map(|d| d.contents).collect();
        if let Some(s) = sources.iter().find(|s| s.name == "Local") {
            return s.id;
        }
        let s = SourceDoc::local();
        let id = s.id;
        s.push_into(db).ok();
        id
    }

    fn ensure_default_conn_type(db: &Database) {
        let types: Vec<ConnectionTypeDoc> = ConnectionTypeDoc::all(db).query()
            .unwrap_or_default().into_iter().map(|d| d.contents).collect();
        if types.is_empty() {
            for name in ["relates to", "causes", "concurrent with"] {
                ConnectionTypeDoc::new(name).push_into(db).ok();
            }
        }
    }

    pub(super) fn reload(&mut self) {
        macro_rules! load {
            ($T:ty) => {
                <$T>::all(&self.db)
                    .query()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| d.contents)
                    .collect()
            };
        }
        self.events = EventDoc::all(&self.db).query().unwrap_or_default()
            .into_iter().map(|d| { let mut e = d.contents; e.bonsai_key = d.header.id; e }).collect();
        self.connections = load!(ConnectionDoc);
        self.tags = load!(TagDoc);
        self.sources = load!(SourceDoc);
        self.conn_types = load!(ConnectionTypeDoc);
        self.saved_views = load!(SavedViewDoc);
        let (ordered, conflicts) = sort_events(&self.events);
        self.ordered_ids = ordered;
        self.conflict_ids = conflicts;
        self.data_version = self.data_version.wrapping_add(1);
    }

    // ── Mutation actions (logic, no egui dependency) ──────────────────────────

    pub fn create_event(&mut self, name: String, description: String, time: Option<chrono::DateTime<chrono::Utc>>) -> Uuid {
        let mut ev = EventDoc::new(name, self.local_source_id);
        ev.info.description = description;
        ev.time = time;
        let id = ev.info.id;
        ev.push_into(&self.db).ok();
        self.push_undo(UndoOp::CreateEvent(id));
        self.reload();
        id
    }

    pub fn create_connection_with(&mut self, name: String, description: String, type_id: Uuid, events: HashSet<Uuid>) -> Uuid {
        let mut conn = ConnectionDoc::new(name, type_id);
        conn.info.description = description;
        conn.events = events;
        let id = conn.info.id;
        conn.push_into(&self.db).ok();
        self.push_undo(UndoOp::CreateConnection(id));
        self.reload();
        id
    }

    pub fn delete_event_id(&mut self, id: Uuid) {
        let docs = EventDoc::all(&self.db).query().unwrap_or_default();
        for doc in docs {
            if doc.contents.info.id == id {
                self.push_undo(UndoOp::DeleteEvent(doc.contents.clone()));
                doc.delete(&self.db).ok();
                break;
            }
        }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }

    pub fn delete_connection_id(&mut self, id: Uuid) {
        let docs = ConnectionDoc::all(&self.db).query().unwrap_or_default();
        for doc in docs {
            if doc.contents.info.id == id {
                self.push_undo(UndoOp::DeleteConnection(doc.contents.clone()));
                doc.delete(&self.db).ok();
                break;
            }
        }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }

    pub fn update_event(&mut self, id: Uuid, f: impl FnOnce(&mut EventDoc)) {
        let docs = EventDoc::all(&self.db).query().unwrap_or_default();
        if let Some(mut doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
            self.push_undo(UndoOp::Event(doc.contents.clone()));
            f(&mut doc.contents);
            doc.update(&self.db).ok();
            self.reload();
        }
    }

    pub fn update_connection(&mut self, id: Uuid, f: impl FnOnce(&mut ConnectionDoc)) {
        let docs = ConnectionDoc::all(&self.db).query().unwrap_or_default();
        if let Some(mut doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
            self.push_undo(UndoOp::Connection(doc.contents.clone()));
            f(&mut doc.contents);
            doc.update(&self.db).ok();
            self.reload();
        }
    }

    pub(super) fn push_undo(&mut self, op: UndoOp) {
        self.redo_stack.clear();
        self.undo_stack.push(op);
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
    }

    pub(super) fn apply_op(&mut self, op: UndoOp) -> Option<UndoOp> {
        match op {
            UndoOp::Event(before) => {
                let id = before.info.id;
                let docs = EventDoc::all(&self.db).query().unwrap_or_default();
                if let Some(mut doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
                    let inverse = UndoOp::Event(doc.contents.clone());
                    doc.contents = before;
                    doc.update(&self.db).ok();
                    self.reload();
                    return Some(inverse);
                }
                None
            }
            UndoOp::Connection(before) => {
                let id = before.info.id;
                let docs = ConnectionDoc::all(&self.db).query().unwrap_or_default();
                if let Some(mut doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
                    let inverse = UndoOp::Connection(doc.contents.clone());
                    doc.contents = before;
                    doc.update(&self.db).ok();
                    self.reload();
                    return Some(inverse);
                }
                None
            }
            UndoOp::CreateEvent(id) => {
                let docs = EventDoc::all(&self.db).query().unwrap_or_default();
                if let Some(doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
                    let snapshot = doc.contents.clone();
                    doc.delete(&self.db).ok();
                    self.reload();
                    return Some(UndoOp::DeleteEvent(snapshot));
                }
                None
            }
            UndoOp::CreateConnection(id) => {
                let docs = ConnectionDoc::all(&self.db).query().unwrap_or_default();
                if let Some(doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
                    let snapshot = doc.contents.clone();
                    doc.delete(&self.db).ok();
                    self.reload();
                    return Some(UndoOp::DeleteConnection(snapshot));
                }
                None
            }
            UndoOp::DeleteEvent(doc) => {
                let id = doc.info.id;
                doc.push_into(&self.db).ok();
                self.reload();
                Some(UndoOp::CreateEvent(id))
            }
            UndoOp::DeleteConnection(doc) => {
                let id = doc.info.id;
                doc.push_into(&self.db).ok();
                self.reload();
                Some(UndoOp::CreateConnection(id))
            }
            UndoOp::Multi(ops) => {
                let mut inverses = Vec::new();
                for op in ops {
                    if let Some(inv) = self.apply_op(op) {
                        inverses.push(inv);
                    }
                }
                inverses.reverse();
                Some(UndoOp::Multi(inverses))
            }
        }
    }

    // Toggle an item in/out of the multi-selection (use when no conflicting borrow of self.events).
    pub(super) fn toggle_multi_select(&mut self, s: Selected) {
        toggle_multi((&mut self.selected, &mut self.extra_selected), s);
    }

    // Delete everything in the current multi-selection as one undo step.
    pub(super) fn delete_selected(&mut self) {
        let ev_ids: Vec<Uuid> = self.selected.iter().chain(self.extra_selected.iter())
            .filter_map(|s| if let Selected::Event(id) = s { Some(*id) } else { None })
            .collect();
        let conn_ids: Vec<Uuid> = self.selected.iter().chain(self.extra_selected.iter())
            .filter_map(|s| if let Selected::Connection(id) = s { Some(*id) } else { None })
            .collect();
        if ev_ids.is_empty() && conn_ids.is_empty() { return; }

        let mut ops: Vec<UndoOp> = Vec::new();
        for doc in EventDoc::all(&self.db).query().unwrap_or_default() {
            if ev_ids.contains(&doc.contents.info.id) {
                ops.push(UndoOp::DeleteEvent(doc.contents.clone()));
                doc.delete(&self.db).ok();
            }
        }
        for doc in ConnectionDoc::all(&self.db).query().unwrap_or_default() {
            if conn_ids.contains(&doc.contents.info.id) {
                ops.push(UndoOp::DeleteConnection(doc.contents.clone()));
                doc.delete(&self.db).ok();
            }
        }
        if !ops.is_empty() { self.push_undo(UndoOp::Multi(ops)); }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }

    // Select all currently visible events and connections.
    pub(super) fn select_all_visible(&mut self) {
        let mut all: Vec<Selected> = self.events.iter()
            .filter(|e| event_visible(e, &self.tags, &self.filter))
            .map(|e| Selected::Event(e.info.id))
            .chain(self.connections.iter()
                .filter(|c| connection_visible(c, &self.tags, &self.filter))
                .map(|c| Selected::Connection(c.info.id)))
            .collect();
        self.selected = all.pop();
        self.extra_selected = all.into_iter().collect();
    }

    pub fn undo(&mut self) {
        if let Some(op) = self.undo_stack.pop() {
            if let Some(inv) = self.apply_op(op) {
                self.redo_stack.push(inv);
            }
        }
    }

    pub fn redo(&mut self) {
        if let Some(op) = self.redo_stack.pop() {
            if let Some(inv) = self.apply_op(op) {
                self.undo_stack.push(inv);
            }
        }
    }

    pub(super) fn find_or_create_tag(&mut self, query: &str) -> Uuid {
        let parts: Vec<&str> = query.split("::").map(str::trim).filter(|s| !s.is_empty()).collect();
        if parts.is_empty() { return Uuid::nil(); }
        let mut next_order = self.tags.iter().map(|t| t.order).max().unwrap_or(0) + 1;
        let mut prefix: Vec<Uuid> = vec![];
        let mut final_id = Uuid::nil();
        for part in &parts {
            if let Some(t) = self.tags.iter().find(|t| t.name.as_str() == *part && t.prefix == prefix) {
                final_id = t.id;
            } else {
                let tag = TagDoc {
                    id: Uuid::new_v4(), name: part.to_string(), prefix: prefix.clone(),
                    order: next_order, bg_color: None, text_color: None,
                };
                next_order += 1;
                final_id = tag.id;
                self.tags.push(tag.clone()); // update in-place; caller does reload()
                tag.push_into(&self.db).ok();
            }
            prefix.push(final_id);
        }
        final_id
    }

    pub fn import_from_plugin(&mut self, data: ImportData, plugin_id: Option<&str>) -> (usize, usize) {
        let source_doc = self.sources.iter()
            .find(|s| s.source_id.as_deref() == Some(&data.source_id))
            .cloned()
            .unwrap_or_else(|| {
                let s = SourceDoc {
                    id: Uuid::new_v4(),
                    name: data.source_name.clone(),
                    source_id: Some(data.source_id.clone()),
                    last_synced: None,
                    default_folder: None,
                    tags: HashSet::new(),
                };
                let copy = s.clone();
                s.push_into(&self.db).ok();
                copy
            });

        let now = chrono::Utc::now();
        let plugin_tag = plugin_id.map(|pid| self.find_or_create_tag(&format!("plugin::{pid}")));

        let docs = SourceDoc::all(&self.db).query().unwrap_or_default();
        for mut doc in docs {
            if doc.contents.id == source_doc.id {
                doc.contents.last_synced = Some(now);
                if let Some(tid) = plugin_tag { if tid != Uuid::nil() { doc.contents.tags.insert(tid); } }
                doc.update(&self.db).ok();
                break;
            }
        }

        // Use in-memory events for existence check (O(1) per event, no full DB scan).
        let existing_keys: HashMap<String, (Uuid, u64)> = self.events.iter()
            .filter(|e| e.sources.contains(&source_doc.id))
            .map(|e| (e.info.name.clone(), (e.info.id, e.bonsai_key)))
            .collect();

        let mut name_to_uuid: HashMap<String, Uuid> = HashMap::new();
        let mut events_added = 0;
        for ev_import in data.events {
            let mut tags_set = std::collections::HashSet::new();
            for tag_path in &ev_import.tags {
                let tid = self.find_or_create_tag(tag_path);
                if tid != Uuid::nil() { tags_set.insert(tid); }
            }
            if let Some(&(uid, bk)) = existing_keys.get(&ev_import.name) {
                name_to_uuid.insert(ev_import.name, uid);
                if let Ok(Some(mut doc)) = EventDoc::get(&bk, &self.db) {
                    doc.contents.time = ev_import.time;
                    doc.contents.info.description = ev_import.description;
                    doc.contents.info.tags = tags_set;
                    doc.update(&self.db).ok();
                }
            } else {
                let mut ev = EventDoc::new(ev_import.name.clone(), source_doc.id);
                ev.time = ev_import.time;
                ev.info.description = ev_import.description;
                ev.info.tags = tags_set;
                name_to_uuid.insert(ev_import.name, ev.info.id);
                ev.push_into(&self.db).ok();
                events_added += 1;
            }
        }

        let mut connections_added = 0;
        if let Some(ct) = self.conn_types.first().cloned() {
            for ci in data.connections {
                let mut conn = ConnectionDoc::new(ci.name, ct.id);
                for tag_path in &ci.tags {
                    let tid = self.find_or_create_tag(tag_path);
                    if tid != Uuid::nil() { conn.info.tags.insert(tid); }
                }
                for ev_name in &ci.event_names {
                    if let Some(&uid) = name_to_uuid.get(ev_name) { conn.events.insert(uid); }
                }
                conn.push_into(&self.db).ok();
                connections_added += 1;
            }
        }

        (events_added, connections_added)
    }

    // Multi-source import (e.g. YouTube: one ImportData per author).
    // Two-pass so connections can cross-reference events from different sources.
    pub fn import_from_plugin_multi(&mut self, all_data: Vec<ImportData>, plugin_id: &str) -> (usize, usize) {
        let plugin_tag = self.find_or_create_tag(&format!("plugin::{plugin_id}"));

        let mut name_to_uuid: HashMap<String, Uuid> = HashMap::new();
        let mut source_ids: Vec<Uuid> = Vec::new();
        let mut events_added = 0;

        for data in &all_data {
            let existing = self.sources.iter()
                .find(|s| s.source_id.as_deref() == Some(&data.source_id))
                .map(|s| s.id);
            let source_id = existing.unwrap_or_else(|| {
                let s = SourceDoc {
                    id: Uuid::new_v4(),
                    name: data.source_name.clone(),
                    source_id: Some(data.source_id.clone()),
                    last_synced: None,
                    default_folder: None,
                    tags: HashSet::new(),
                };
                let id = s.id;
                s.push_into(&self.db).ok();
                id
            });
            source_ids.push(source_id);

            for ev in &data.events {
                let mut doc = EventDoc::new(ev.name.clone(), source_id);
                doc.time = ev.time;
                for tag_path in &ev.tags {
                    let tid = self.find_or_create_tag(tag_path); // internally calls reload
                    if tid != Uuid::nil() { doc.info.tags.insert(tid); }
                }
                name_to_uuid.insert(ev.name.clone(), doc.info.id);
                doc.push_into(&self.db).ok();
                events_added += 1;
            }
        }

        // Stamp plugin tag + last_synced on all created/found sources
        let now = chrono::Utc::now();
        let db_docs = SourceDoc::all(&self.db).query().unwrap_or_default();
        for mut doc in db_docs {
            if source_ids.contains(&doc.contents.id) {
                if plugin_tag != Uuid::nil() { doc.contents.tags.insert(plugin_tag); }
                doc.contents.last_synced = Some(now);
                doc.update(&self.db).ok();
            }
        }

        // Pass 2: connections — can reference events from any source via name_to_uuid
        let mut connections_added = 0;
        if let Some(ct) = self.conn_types.first().cloned() {
            for data in &all_data {
                for ci in &data.connections {
                    let mut conn = ConnectionDoc::new(ci.name.clone(), ct.id);
                    for tag_path in &ci.tags {
                        let tid = self.find_or_create_tag(tag_path);
                        if tid != Uuid::nil() { conn.info.tags.insert(tid); }
                    }
                    for ev_name in &ci.event_names {
                        if let Some(&uid) = name_to_uuid.get(ev_name) { conn.events.insert(uid); }
                    }
                    conn.push_into(&self.db).ok();
                    connections_added += 1;
                }
            }
        }

        self.reload();
        (events_added, connections_added)
    }

    pub(super) fn load_keybinds(path: &std::path::Path) -> KeybindsConfig {
        let p = path.join("keybinds.json");
        std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub(super) fn save_keybinds(&self) {
        let p = self.project_path.join("keybinds.json");
        if let Ok(json) = serde_json::to_string_pretty(&self.keybinds) {
            std::fs::write(p, json).ok();
        }
    }

    pub(super) fn load_plugin_settings(path: &std::path::Path) -> HashMap<String, String> {
        let p = path.join("plugin_settings.json");
        std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub(super) fn save_plugin_settings(&self) {
        let p = self.project_path.join("plugin_settings.json");
        if let Ok(json) = serde_json::to_string_pretty(&self.plugin_settings) {
            std::fs::write(p, json).ok();
        }
    }

    pub(super) fn load_app_settings(path: &std::path::Path) -> AppSettings {
        std::fs::read_to_string(path.join("app_settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub(super) fn save_app_settings(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.app_settings) {
            std::fs::write(self.project_path.join("app_settings.json"), json).ok();
        }
    }

    fn save_active_workers(&self) {
        let infos = self.workers.active_infos();
        if let Ok(json) = serde_json::to_string_pretty(&infos) {
            std::fs::write(self.project_path.join("active_workers.json"), json).ok();
        }
    }

    fn respawn_saved_workers(&mut self) {
        use crate::plugins;
        let p = self.project_path.join("active_workers.json");
        let infos: Vec<crate::workers::WorkerInfo> = std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let pctx_data = (self.project_path.clone(), self.import_queue.clone());
        self.workers.set_start_paused(true);
        for info in infos {
            for plugin in plugins::all() {
                if plugin.plugin_id() == info.plugin_id {
                    let ctx = crate::plugin::PluginCtx {
                        workers: &self.workers,
                        project_path: &pctx_data.0,
                        import_queue: &pctx_data.1,
                    };
                    plugin.try_respawn(&info.name, &info.spawn_args, &ctx);
                    break;
                }
            }
        }
        self.workers.set_start_paused(false);
    }

    /// Switch the app to a fresh temp DB for scenario `idx`, saving the current path.
    pub(super) fn open_test_scenario(&mut self, idx: usize) {
        let original_path = self.test_runner.as_ref()
            .map(|r| r.original_path.clone())
            .unwrap_or_else(|| self.project_path.clone());

        let temp_path = std::env::temp_dir().join(format!("timeline_test_{idx}"));
        let _ = std::fs::remove_dir_all(&temp_path);
        self.open_project(temp_path);

        let steps = tests::scenarios::ALL.get(idx).map(|s| s.steps.len()).unwrap_or(0);
        self.test_runner = Some(TestRunner {
            scenario_idx: idx,
            step_idx: 0,
            results: vec![None; steps],
            original_path,
        });
    }

    /// Restore the original project and close the test panel.
    pub(super) fn close_test_panel(&mut self) {
        if let Some(runner) = self.test_runner.take() {
            self.open_project(runner.original_path);
        }
        self.show_test_panel = false;
    }

    pub fn clear_test_data(&mut self) {
        let event_docs = EventDoc::all(&self.db).query().unwrap_or_default();
        for doc in event_docs { doc.delete(&self.db).ok(); }
        let conn_docs = ConnectionDoc::all(&self.db).query().unwrap_or_default();
        for doc in conn_docs { doc.delete(&self.db).ok(); }
        let tag_docs = TagDoc::all(&self.db).query().unwrap_or_default();
        for doc in tag_docs { doc.delete(&self.db).ok(); }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }

    pub(super) fn reorder_tag(&mut self, moved_id: Uuid, delta: i32) {
        let mut sorted: Vec<Uuid> = self.tags.iter().map(|t| t.id).collect();
        sorted.sort_by_key(|id| self.tags.iter().find(|t| t.id == *id).map(|t| t.order).unwrap_or(0));
        if let Some(pos) = sorted.iter().position(|id| *id == moved_id) {
            let new_pos = (pos as i32 + delta).clamp(0, sorted.len() as i32 - 1) as usize;
            if new_pos == pos { return; }
            sorted.remove(pos);
            sorted.insert(new_pos, moved_id);
            let docs = TagDoc::all(&self.db).query().unwrap_or_default();
            for mut doc in docs {
                if let Some(i) = sorted.iter().position(|id| *id == doc.contents.id) {
                    doc.contents.order = (i + 1) as u32;
                    doc.update(&self.db).ok();
                }
            }
            self.reload();
        }
    }
}

#[cfg(test)]
impl App {
    pub fn events(&self) -> &[EventDoc] { &self.events }
    pub fn connections(&self) -> &[ConnectionDoc] { &self.connections }
    pub fn conn_types(&self) -> &[ConnectionTypeDoc] { &self.conn_types }
}

// ── eframe::App ───────────────────────────────────────────────────────────────

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.app_settings.restart_workers_on_startup {
            self.save_active_workers();
        } else {
            // clean up stale file
            std::fs::remove_file(self.project_path.join("active_workers.json")).ok();
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.profiler.begin_frame();
        // Poll worker status updates and drain import queue every frame
        self.workers.poll();
        crate::proxy::save_if_dirty(&self.project_path);
        crate::proxy::check_auto_fetch(&self.project_path);
        let pending: Vec<_> = {
            let mut q = self.import_queue.lock().unwrap();
            q.drain(..).collect()
        };
        let had_imports = !pending.is_empty();
        for (plugin_id, data) in pending {
            self.import_from_plugin(data, Some(&plugin_id));
        }
        if had_imports { self.reload(); }
        // Repaint while workers are active: 200ms for running, 2s for paused
        let active = self.workers.active_infos();
        if !active.is_empty() {
            let any_running = active.iter().any(|i| i.status == crate::workers::WorkerStatus::Running);
            ctx.request_repaint_after(std::time::Duration::from_millis(if any_running { 200 } else { 2000 }));
        }

        let no_focus = !ctx.memory(|m| m.focused().is_some());
        let (do_undo, do_redo, do_test_panel, do_select_all, do_delete_multi, do_profiler) = ctx.input(|i| (
            self.keybinds.undo.matches(i),
            self.keybinds.redo.matches(i),
            self.keybinds.test_panel.matches(i),
            no_focus && i.modifiers.ctrl && i.key_pressed(egui::Key::A),
            no_focus && !self.extra_selected.is_empty() && self.keybinds.delete.matches(i),
            i.key_pressed(egui::Key::F12),
        ));
        if do_undo { self.undo(); }
        if do_redo { self.redo(); }
        if do_select_all { self.select_all_visible(); }
        if do_delete_multi { self.delete_selected(); }
        if do_test_panel {
            if self.show_test_panel { self.close_test_panel(); }
            else { self.show_test_panel = true; }
        }
        if do_profiler { self.show_profiler = !self.show_profiler; }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(
            format!("Timeline — {}", self.project_path.display())
        ));

        // Apply tag_query debounce: commit draft to filter after 400ms or Enter
        if let Some(since) = self.tag_query_dirty_since {
            if since.elapsed() >= std::time::Duration::from_millis(400) {
                self.filter.tag_query = self.tag_query_draft.clone();
                self.tag_query_dirty_since = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }

        // Auto-save filter to active view — debounced 1s to avoid DB writes on every keystroke/click
        if self.filter != self.prev_filter {
            self.view_save_dirty_since.get_or_insert_with(std::time::Instant::now);
            self.prev_filter = self.filter.clone();
        }
        if let Some(since) = self.view_save_dirty_since {
            if since.elapsed() >= std::time::Duration::from_secs(1) {
                self.view_save_dirty_since = None;
                if let Some(vid) = self.active_view_id {
                    let filter = self.filter.clone();
                    let docs = SavedViewDoc::all(&self.db).query().unwrap_or_default();
                    for mut doc in docs {
                        if doc.contents.id == vid {
                            doc.contents.filter = filter.clone();
                            doc.update(&self.db).ok();
                            break;
                        }
                    }
                    if let Some(v) = self.saved_views.iter_mut().find(|v| v.id == vid) {
                        v.filter = filter;
                    }
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }

        let t = std::time::Instant::now();
        self.top_bar(ctx);
        self.profiler.record("top_bar", t.elapsed());

        if self.show_test_panel { self.test_panel(ctx); }
        if self.show_settings   { self.settings_window(ctx); }
        if self.show_profiler   { self.profiler_window(ctx); }

        match self.active_tab {
            Tab::File => {
                let t = std::time::Instant::now();
                self.navbar(ctx);
                self.profiler.record("navbar", t.elapsed());

                let t = std::time::Instant::now();
                self.right_panel(ctx);
                self.profiler.record("right_panel", t.elapsed());

                let t = std::time::Instant::now();
                self.timeline_panel(ctx);
                self.profiler.record("timeline_panel", t.elapsed());
            }
            Tab::Tags => { let t = std::time::Instant::now(); self.tags_panel(ctx); self.profiler.record("tags_panel", t.elapsed()); }
            Tab::Connections => { let t = std::time::Instant::now(); self.connections_panel(ctx); self.profiler.record("connections_panel", t.elapsed()); }
            Tab::Sources => { let t = std::time::Instant::now(); self.sources_panel(ctx); self.profiler.record("sources_panel", t.elapsed()); }
            Tab::Plugins => { let t = std::time::Instant::now(); self.plugins_panel(ctx); self.profiler.record("plugins_panel", t.elapsed()); }
            Tab::Workers => { let t = std::time::Instant::now(); self.workers_panel(ctx); self.profiler.record("workers_panel", t.elapsed()); }
        }

        self.profiler.end_frame();
        self.profiler.maybe_dump();
    }
}

// ── Profiler window ───────────────────────────────────────────────────────────

impl App {
    pub(super) fn profiler_window(&mut self, ctx: &egui::Context) {
        let fps = self.profiler.fps();
        let frames = self.profiler.total_frames();
        let stats = self.profiler.stats();
        let mut open = self.show_profiler;
        egui::Window::new("Profiler")
            .open(&mut open)
            .resizable(false)
            .default_width(260.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{fps:.0} fps")).strong());
                    ui.label(format!("  {frames} frames"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.small("F12 to close");
                    });
                });
                ui.separator();
                egui::Grid::new("prof_grid").striped(true).min_col_width(130.0).show(ui, |ui| {
                    ui.label(egui::RichText::new("section").weak().small());
                    ui.label(egui::RichText::new("avg ms").weak().small());
                    ui.label(egui::RichText::new("max ms").weak().small());
                    ui.end_row();
                    for (name, avg, max) in &stats {
                        let hot = *avg > 5.0;
                        let color = if hot { egui::Color32::from_rgb(220, 100, 60) } else { egui::Color32::WHITE };
                        ui.label(egui::RichText::new(*name).monospace().small());
                        ui.label(egui::RichText::new(format!("{avg:.2}")).small().color(color));
                        ui.label(egui::RichText::new(format!("{max:.2}")).small().weak());
                        ui.end_row();
                    }
                });
            });
        self.show_profiler = open;
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

pub(super) fn default_project_path() -> PathBuf {
    let data_path = PathBuf::from("/data/default");
    if std::fs::create_dir_all(&data_path).is_ok() {
        return data_path;
    }
    std::env::var("HOME")
        .map(|h| PathBuf::from(h).join("timeline_data"))
        .unwrap_or_else(|_| PathBuf::from("timeline_data"))
}

pub(super) fn picker_start_dir() -> PathBuf {
    let data = PathBuf::from("/data");
    if data.exists() {
        data
    } else {
        std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
    }
}

pub(super) fn fmt_time(t: &chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%d %H:%M").to_string()
}

pub(super) const LANE_COLORS: &[Color32] = &[
    Color32::from_rgb( 80, 140, 200),
    Color32::from_rgb(200, 115,  80),
    Color32::from_rgb( 90, 160,  90),
    Color32::from_rgb(160, 115, 195),
    Color32::from_rgb(190, 165,  65),
    Color32::from_rgb( 65, 155, 155),
];
