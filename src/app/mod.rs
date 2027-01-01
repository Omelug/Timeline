use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use egui::{CentralPanel, Color32, FontId, ScrollArea, SidePanel, TopBottomPanel};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use egui_extras::DatePickerButton;
use uuid::Uuid;

#[cfg(not(target_arch = "wasm32"))]
use crate::{
    db,
    plugin::{ImportData, ImportQueue},
    workers::WorkerRegistry,
};
use crate::{
    filter::{connection_visible, event_visible, tag_by_id},
    keybinds::KeybindsConfig,
    model::*,
    profiler::Profiler,
    snapshot::ProjectSnapshot,
    sort::sort_events,
    store::{MemoryStore, Store},
};

mod canvas;
mod connections;
mod graph_layout;
mod github_panel;
#[cfg(not(target_arch = "wasm32"))]
pub mod importer;
mod navbar;
mod picker;
#[cfg(not(target_arch = "wasm32"))]
mod plugins_panel;
mod right_panel;
mod settings;
mod sources_panel;
mod tags;
#[cfg(not(target_arch = "wasm32"))]
mod tests;
mod top_bar;
#[cfg(not(target_arch = "wasm32"))]
mod workers_panel;

// ── Shared types ──────────────────────────────────────────────────────────────

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub(super) struct AppSettings {
    pub restart_workers_on_startup: bool,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
pub(super) struct ExternalPluginRepo {
    pub url: String,
    pub dir: String,
    pub branch: String,
    pub last_synced: Option<chrono::DateTime<chrono::Utc>>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub(super) enum BgJobState {
    #[default]
    Idle,
    Running {
        label: String,
        result: std::sync::Arc<std::sync::Mutex<Option<(bool, String)>>>,
    },
    Done {
        success: bool,
        msg: String,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) enum Tab {
    #[default]
    File,
    Tags,
    Connections,
    Sources,
    #[cfg(not(target_arch = "wasm32"))]
    Plugins,
    #[cfg(not(target_arch = "wasm32"))]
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
    CreateTag(Uuid),
    DeleteTag(TagDoc),
    Multi(Vec<UndoOp>),
}

/// Returns a small icon prefix for a source based on its `source_id` prefix.
pub(super) fn source_icon(source_id: Option<&str>) -> &'static str {
    match source_id.and_then(|s| s.split("::").next()) {
        Some("github") => "🐙 ",
        Some("yt_channel") | Some("yt_author") => "▶ ",
        _ => "",
    }
}

pub(super) const MAX_UNDO: usize = 100;
pub(super) const FILTER_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);

/// State of a background thumbnail fetch. Only `Fetching` and `Ready`/`Failed`
/// live here — `TextureHandle` is not Send, so loaded textures go in `App::thumbnail_handles`.
pub(super) enum ThumbnailPending {
    Fetching,
    Ready { w: u32, h: u32, bytes: Vec<u8> },
    Failed,
}

#[derive(Clone, Copy)]
pub(super) struct TimelineEdge {
    pub from_col: usize,
    pub from_row: usize,
    pub to_col: usize,
    pub to_row: usize,
}

pub(super) type TagCacheEntry = (Uuid, String, Option<[u8; 3]>, Option<[u8; 3]>, usize, usize);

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
        self.primary
            .iter()
            .copied()
            .chain(self.extra.iter().copied())
    }
    pub fn click(&mut self, id: Uuid, ctrl: bool, shift: bool, ordered: &[Uuid]) {
        if ctrl {
            if self.primary == Some(id) {
                self.primary = self.extra.iter().next().cloned();
                if let Some(p) = self.primary {
                    self.extra.remove(&p);
                }
            } else if self.extra.contains(&id) {
                self.extra.remove(&id);
            } else {
                if let Some(p) = self.primary {
                    self.extra.insert(p);
                }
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
                        if Some(oid) != self.primary {
                            self.extra.insert(oid);
                        }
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
        Self {
            name: String::new(),
            source_id: String::new(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct TestRunner {
    pub scenario_idx: usize,
    pub step_idx: usize,
    // None = not run, Some(Ok(())) = pass, Some(Err(msg)) = fail
    pub results: Vec<Option<Result<(), String>>>,
    pub original_path: PathBuf, // restored when test panel closes
}

// ── GitHub sync state (web only) ──────────────────────────────────────────────

pub(super) enum GitHubState {
    NeedsSetup,
    Connected {
        config: crate::github::GitHubConfig,
        /// SHA of data.json on GitHub — used by the WASM REST-API path.
        file_sha: String,
        dirty: bool,
        last_edit: web_time::Instant,
        last_committed_data_version: u64,
        committing: bool,
        commit_result: Option<std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>>,
        merge_pending: Option<std::sync::Arc<std::sync::Mutex<Option<Result<crate::github::MergeResult, String>>>>>,
        last_error: Option<String>,
        conflict_url: Option<String>,
        // ── Native: local git clone ───────────────────────────────────────────
        #[cfg(not(target_arch = "wasm32"))]
        clone_path: std::path::PathBuf,
        #[cfg(not(target_arch = "wasm32"))]
        needs_push: bool,
        #[cfg(not(target_arch = "wasm32"))]
        pushing: bool,
        #[cfg(not(target_arch = "wasm32"))]
        push_result: Option<std::sync::Arc<std::sync::Mutex<Option<Result<(), String>>>>>,
    },
}

// ── App ───────────────────────────────────────────────────────────────────────

pub struct App {
    pub(super) store: Box<dyn Store>,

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
    #[cfg(not(target_arch = "wasm32"))]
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
    pub(super) scroll_to_tag: Option<Uuid>,
    pub(super) conn_type_panel_sel: PanelSel,
    pub(super) project_path: PathBuf,

    pub(super) active_tab: Tab,
    pub(super) tag_search: String,
    pub(super) tag_view_tree: bool,
    pub(super) tag_tree_collapsed: HashSet<Uuid>,
    pub(super) edit_tag_input: String,
    pub(super) tag_input_cursor: Option<usize>,
    pub(super) tag_query_draft: String,
    pub(super) tag_query_dirty_since: Option<web_time::Instant>,
    pub(super) name_query_draft: String,
    pub(super) name_query_dirty_since: Option<web_time::Instant>,
    pub(super) desc_query_draft: String,
    pub(super) desc_query_dirty_since: Option<web_time::Instant>,
    pub(super) view_save_dirty_since: Option<web_time::Instant>,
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
    pub(super) edit_view_filter: Option<FilterState>,

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) show_test_panel: bool,
    pub(super) show_profiler: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) test_runner: Option<TestRunner>,

    pub(super) keybinds: KeybindsConfig,
    pub(super) show_settings: bool,
    pub(super) settings_capturing: Option<String>,

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) plugin_settings: HashMap<String, String>, // persisted per-project
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) workers: WorkerRegistry,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) import_queue: ImportQueue,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) proxy_list_draft: Vec<crate::proxy::ProxyListSource>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) proxy_cache_version: u64,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) proxy_cache_enabled: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) proxy_cache_entries: std::sync::Arc<
        Vec<(
            String,
            bool,
            Option<chrono::DateTime<chrono::Utc>>,
            i32,
            bool,
            bool,
        )>,
    >,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) proxy_cache_stats: HashMap<String, crate::proxy::SourceStats>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) app_settings: AppSettings,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) external_repos: Vec<ExternalPluginRepo>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) ext_job: BgJobState,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) ext_add_open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) ext_url_input: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) ext_dir_input: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) ext_branch_input: String,
    /// Drag state for axis order list in the Views panel.
    pub(super) axis_drag_name: Option<String>,
    pub(super) axis_drag_insert: usize,
    pub(super) axis_row_tops: Vec<f32>,
    pub(super) right_panel_width: f32,
    pub(super) desc_search_open: bool,
    pub(super) desc_search: String,
    pub(super) profiler: Profiler,

    pub(super) scroll_to_event: Option<Uuid>,
    pub(super) scroll_to_source: Option<Uuid>,

    // Canvas cache — rebuilt only when data or filter changes
    pub(super) data_version: u64,
    pub(super) timeline_cache_ids: Vec<Uuid>,
    pub(super) timeline_cache_event_indices: Vec<usize>, // aligned with timeline_cache_ids → self.events index
    pub(super) timeline_cache_event_row: HashMap<Uuid, usize>,
    pub(super) timeline_cache_conn_ids: Vec<Uuid>,
    pub(super) timeline_cache_conn_indices: Vec<usize>, // aligned with timeline_cache_conn_ids → self.connections index
    pub(super) timeline_cache_src_lane_map: HashMap<Uuid, usize>, // src_id → assigned column
    pub(super) timeline_cache_conn_col_map: HashMap<Uuid, usize>, // conn_id → assigned column
    pub(super) timeline_cache_orphan_col: usize,
    pub(super) timeline_cache_orphan_rows: Vec<usize>,
    pub(super) timeline_cache_total_cols: usize,
    pub(super) timeline_cache_src_rows: HashMap<Uuid, Vec<usize>>,
    pub(super) timeline_cache_conn_rows: HashMap<Uuid, Vec<usize>>,
    pub(super) timeline_cache_primary_cols: Vec<usize>, // aligned with timeline_cache_ids
    pub(super) timeline_cache_edges: Vec<TimelineEdge>,
    pub(super) timeline_cache_visible_src_indices: Vec<usize>,
    pub(super) timeline_cache_src_colors: HashMap<Uuid, Color32>,
    pub(super) timeline_cache_conn_colors: HashMap<Uuid, Color32>,
    pub(super) timeline_cache_ev_src_cols: Vec<Vec<(Uuid, usize)>>, // aligned with rows
    pub(super) timeline_cache_event_sources: HashMap<Uuid, HashSet<Uuid>>,
    pub(super) timeline_cache_version: u64,
    pub(super) timeline_cache_filter: FilterState,
    pub(super) timeline_last_origin_x: f32, // canvas content origin.x, cached for source bar
    /// Map from source UUID → index in crate::plugins::all(), for plugin decoration lookups.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) timeline_cache_src_plugin_idx: HashMap<Uuid, usize>,
    /// View plugins (star, price axis, etc.) — initialised once at startup.
    pub(super) view_plugins: Vec<Box<dyn crate::plugin::ViewPlugin>>,
    /// Shared pending state for thumbnail fetches (accessible from fetch threads / spawn_local).
    pub(super) thumbnail_pending:
        std::sync::Arc<std::sync::Mutex<HashMap<String, ThumbnailPending>>>,
    /// Loaded egui texture handles — main thread only (TextureHandle is not Send).
    pub(super) thumbnail_handles: HashMap<String, egui::TextureHandle>,

    // Navbar cache — same invalidation, avoids per-frame sort + regex on descriptions
    pub(super) navbar_cache_version: u64,
    pub(super) navbar_cache_filter: FilterState,
    pub(super) navbar_cache_events:
        Vec<(Uuid, String, bool, bool, Option<[u8; 3]>, Option<[u8; 3]>)>,
    pub(super) navbar_cache_conns: Vec<(Uuid, String, bool)>,

    // Tags panel cache — avoids per-frame clone/sort/count on every tag panel frame
    pub(super) tags_cache_version: u64,
    // (id, full_name, bg, text_color, event_count, conn_count)
    pub(super) tags_cache: Vec<TagCacheEntry>,
    pub(super) tags_cache_index: HashMap<Uuid, usize>,
    pub(super) tags_view_cache_version: u64,
    pub(super) tags_view_cache_query: String,
    pub(super) tags_view_cache_tree: bool,
    pub(super) tags_view_cache_collapsed: HashSet<Uuid>,
    pub(super) tags_view_cache_tree_rows: Vec<tags::TagTreeRow>,
    pub(super) tags_view_cache_list_ids: Vec<Uuid>,
    pub(super) tags_view_cache_ordered_ids: Vec<Uuid>,

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) pending_open_project: Option<std::sync::mpsc::Receiver<Option<PathBuf>>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) pending_bg_import: Option<std::sync::mpsc::Receiver<()>>,

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) show_open_dialog: bool,
    /// Path picked via Browse but not yet opened (waiting for same/new window choice).
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) open_dialog_browse_result: Option<PathBuf>,

    // ── GitHub sync ───────────────────────────────────────────────────────────
    pub(super) github_state: GitHubState,
    pub(super) show_github_setup: bool,
    // Device Flow state
    pub(super) gh_start_result: Option<std::sync::Arc<std::sync::Mutex<Option<Result<crate::github::DeviceCodeResponse, String>>>>>,
    pub(super) gh_device: Option<crate::github::DeviceCodeResponse>,
    pub(super) gh_poll_result: Option<std::sync::Arc<std::sync::Mutex<Option<Result<crate::github::PollResult, String>>>>>,
    pub(super) gh_poll_interval: u32,
    // Post-auth state (token received, picking repo)
    pub(super) gh_authed_token: String,
    pub(super) gh_authed_login: String,
    pub(super) gh_login_result: Option<std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>>,
    pub(super) gh_repos: Vec<crate::github::RepoSummary>,
    pub(super) gh_repos_result: Option<std::sync::Arc<std::sync::Mutex<Option<Result<Vec<crate::github::RepoSummary>, String>>>>>,
    pub(super) gh_setup_branch: String,
    pub(super) gh_new_repo_name: String,
    pub(super) gh_new_repo_private: bool,
    pub(super) gh_create_result: Option<std::sync::Arc<std::sync::Mutex<Option<Result<crate::github::RepoSummary, String>>>>>,
    pub(super) gh_setup_error: String,
    pub(super) gh_repo_search: String,
    #[cfg(target_arch = "wasm32")]
    pub(super) gh_pat_input: String,
    pub(super) gh_branch_input: String,
    pub(super) gh_pending_branch: Option<String>,
    pub(super) gh_pending_merge: bool,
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
        if let Some(n) = next {
            extra.remove(&n);
        }
    } else {
        if let Some(cur) = selected.take() {
            extra.insert(cur);
        }
        extra.insert(s);
    }
}

impl App {
    fn base(
        store: Box<dyn Store>,
        project_path: PathBuf,
        local_source_id: Uuid,
        keybinds: KeybindsConfig,
    ) -> Self {
        Self {
            store,
            project_path,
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
            #[cfg(not(target_arch = "wasm32"))]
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
            scroll_to_tag: None,
            conn_type_panel_sel: PanelSel::default(),
            active_tab: Tab::File,
            tag_search: String::new(),
            tag_view_tree: true,
            tag_tree_collapsed: HashSet::new(),
            edit_tag_input: String::new(),
            tag_input_cursor: None,
            tag_query_draft: String::new(),
            tag_query_dirty_since: None,
            name_query_draft: String::new(),
            name_query_dirty_since: None,
            desc_query_draft: String::new(),
            desc_query_dirty_since: None,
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
            edit_view_filter: None,
            #[cfg(not(target_arch = "wasm32"))]
            show_test_panel: false,
            show_profiler: false,
            #[cfg(not(target_arch = "wasm32"))]
            test_runner: None,
            keybinds,
            show_settings: false,
            settings_capturing: None,
            #[cfg(not(target_arch = "wasm32"))]
            plugin_settings: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            workers: WorkerRegistry::default(),
            #[cfg(not(target_arch = "wasm32"))]
            import_queue: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            #[cfg(not(target_arch = "wasm32"))]
            proxy_list_draft: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            proxy_cache_version: u64::MAX,
            #[cfg(not(target_arch = "wasm32"))]
            proxy_cache_enabled: false,
            #[cfg(not(target_arch = "wasm32"))]
            proxy_cache_entries: std::sync::Arc::new(Vec::new()),
            #[cfg(not(target_arch = "wasm32"))]
            proxy_cache_stats: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            app_settings: AppSettings::default(),
            #[cfg(not(target_arch = "wasm32"))]
            external_repos: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            ext_job: BgJobState::Idle,
            #[cfg(not(target_arch = "wasm32"))]
            ext_add_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            ext_url_input: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            ext_dir_input: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            ext_branch_input: String::new(),
            axis_drag_name: None,
            axis_drag_insert: 0,
            axis_row_tops: Vec::new(),
            right_panel_width: 320.0,
            desc_search_open: false,
            desc_search: String::new(),
            profiler: Profiler::new(PathBuf::new()),
            scroll_to_event: None,
            scroll_to_source: None,
            data_version: 0,
            timeline_cache_ids: Vec::new(),
            timeline_cache_event_indices: Vec::new(),
            timeline_cache_event_row: HashMap::new(),
            timeline_cache_conn_ids: Vec::new(),
            timeline_cache_conn_indices: Vec::new(),
            timeline_cache_src_lane_map: HashMap::new(),
            timeline_cache_conn_col_map: HashMap::new(),
            timeline_cache_orphan_col: 0,
            timeline_cache_orphan_rows: Vec::new(),
            timeline_cache_total_cols: 1,
            timeline_cache_src_rows: HashMap::new(),
            timeline_cache_conn_rows: HashMap::new(),
            timeline_cache_primary_cols: Vec::new(),
            timeline_cache_edges: Vec::new(),
            timeline_cache_visible_src_indices: Vec::new(),
            timeline_cache_src_colors: HashMap::new(),
            timeline_cache_conn_colors: HashMap::new(),
            timeline_cache_ev_src_cols: Vec::new(),
            timeline_cache_event_sources: HashMap::new(),
            timeline_cache_version: u64::MAX, // force first build
            timeline_cache_filter: FilterState::show_all(),
            timeline_last_origin_x: 0.0,
            #[cfg(not(target_arch = "wasm32"))]
            timeline_cache_src_plugin_idx: HashMap::new(),
            view_plugins: crate::plugins::all_view_plugins(),
            thumbnail_pending: std::sync::Arc::new(std::sync::Mutex::new(HashMap::new())),
            thumbnail_handles: HashMap::new(),
            navbar_cache_version: u64::MAX,
            navbar_cache_filter: FilterState::show_all(),
            navbar_cache_events: Vec::new(),
            navbar_cache_conns: Vec::new(),
            tags_cache_version: u64::MAX,
            tags_cache: Vec::new(),
            tags_cache_index: HashMap::new(),
            tags_view_cache_version: u64::MAX,
            tags_view_cache_query: String::new(),
            tags_view_cache_tree: false,
            tags_view_cache_collapsed: HashSet::new(),
            tags_view_cache_tree_rows: Vec::new(),
            tags_view_cache_list_ids: Vec::new(),
            tags_view_cache_ordered_ids: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pending_open_project: None,
            #[cfg(not(target_arch = "wasm32"))]
            pending_bg_import: None,
            #[cfg(not(target_arch = "wasm32"))]
            show_open_dialog: false,
            #[cfg(not(target_arch = "wasm32"))]
            open_dialog_browse_result: None,
            github_state: GitHubState::NeedsSetup,
            show_github_setup: false,
            gh_start_result: None,
            gh_device: None,
            gh_poll_result: None,
            gh_poll_interval: 5,
            gh_authed_token: String::new(),
            gh_authed_login: String::new(),
            gh_login_result: None,
            gh_repos: Vec::new(),
            gh_repos_result: None,
            gh_setup_branch: String::from("dev"),
            gh_new_repo_name: String::new(),
            gh_new_repo_private: false,
            gh_create_result: None,
            gh_setup_error: String::new(),
            gh_repo_search: String::new(),
            #[cfg(target_arch = "wasm32")]
            gh_pat_input: String::new(),
            gh_branch_input: String::new(),
            gh_pending_branch: None,
            gh_pending_merge: false,
        }
    }

    /// Open (or create) a project at `path` without needing an egui context.
    /// Used both by `new()` and by tests.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: PathBuf) -> Self {
        std::fs::create_dir_all(&path).expect("cannot create project directory");
        let db = db::open_at(&path).expect("failed to open database");
        let store: Box<dyn Store> = Box::new(crate::store::BonsaiStore::new(db));
        let local_source_id = Self::ensure_local_source(store.as_ref());
        crate::proxy::load(&path);
        let keybinds = Self::load_keybinds(&path);
        let plugin_settings = Self::load_plugin_settings(&path);
        let app_settings = Self::load_app_settings(&path);
        let profiler_path = std::env::var_os("TIMELINE_DEBUG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| path.join("ai_dev/debug"))
            .join("profiler/profile_latest.json");

        let mut app = Self::base(store, path, local_source_id, keybinds);
        app.plugin_settings = plugin_settings;
        app.app_settings = app_settings;
        app.external_repos = Self::load_external_repos();
        app.proxy_list_draft = crate::proxy::get_list_sources();
        app.profiler = Profiler::new(profiler_path);
        app.reload();
        save_last_project(&app.project_path);

        // Load GitHub config for this project if it exists
        let dv = app.data_version;
        let clone_path = app.project_path.join(".timeline_git");
        if let Some(cfg) = crate::github::load_config(&app.project_path) {
            if !cfg.owner.is_empty() && !cfg.repo.is_empty() {
                app.github_state = GitHubState::Connected {
                    config: cfg,
                    file_sha: String::new(),
                    dirty: false,
                    last_edit: web_time::Instant::now(),
                    last_committed_data_version: dv,
                    committing: false,
                    commit_result: None,
                    merge_pending: None,
                    last_error: None,
                    conflict_url: None,
                    clone_path,
                    needs_push: false,
                    pushing: false,
                    push_result: None,
                };
            } else if !cfg.token.is_empty() {
                // Token saved but repo not yet selected — restore auth state
                app.gh_authed_token = cfg.token;
            }
        }

        // Restart workers that were active when the app last closed
        if app.app_settings.restart_workers_on_startup {
            app.respawn_saved_workers();
        }

        app
    }

    /// Create an app backed by an in-memory snapshot (used by the web build).
    pub fn from_snapshot(snapshot: ProjectSnapshot) -> Self {
        let project_name = if snapshot.project_name.trim().is_empty() {
            "Timeline".to_string()
        } else {
            snapshot.project_name.trim().to_string()
        };
        let store: Box<dyn Store> = Box::new(MemoryStore::new(snapshot));
        let local_source_id = Self::ensure_local_source(store.as_ref());
        let mut app = Self::base(
            store,
            PathBuf::from(project_name),
            local_source_id,
            KeybindsConfig::default(),
        );
        app.reload();
        #[cfg(target_arch = "wasm32")]
        if let Some(cfg) = crate::github::load_config() {
            let dv = app.data_version;
            if !cfg.owner.is_empty() && !cfg.repo.is_empty() {
                app.github_state = GitHubState::Connected {
                    config: cfg,
                    file_sha: String::new(),
                    dirty: false,
                    last_edit: web_time::Instant::now(),
                    last_committed_data_version: dv,
                    committing: false,
                    commit_result: None,
                    merge_pending: None,
                    last_error: None,
                    conflict_url: None,
                };
            } else if !cfg.token.is_empty() {
                app.gh_authed_token = cfg.token;
            }
        }
        app
    }

    /// Add Hack as a proportional fallback so arrow/triangle glyphs (▲▼▾▸↕↑↓),
    /// which exist in egui's bundled Hack font but not Ubuntu/emoji fonts, render
    /// instead of showing blank buttons.
    pub fn configure_fonts(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional)
            && !family.iter().any(|f| f == "Hack")
        {
            family.push("Hack".to_owned());
        }
        ctx.set_fonts(fonts);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::configure_fonts(&cc.egui_ctx);
        let cli_path = std::env::args()
            .nth(1)
            .map(PathBuf::from)
            .filter(|p| p.is_dir());
        let mut app = Self::open(cli_path.unwrap_or_else(default_project_path));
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

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_project(&mut self, path: PathBuf) {
        std::fs::create_dir_all(&path).ok();
        match db::open_at(&path) {
            Ok(new_db) => {
                save_last_project(&path);
                self.store = Box::new(crate::store::BonsaiStore::new(new_db));
                self.project_path = path;
                let local_source_id = Self::ensure_local_source(self.store.as_ref());
                self.local_source_id = local_source_id;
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
                let dv = self.data_version;
                let clone_path = self.project_path.join(".timeline_git");
                // Preserve token across project switch — it's per-user, not per-project
                let saved_token = match &self.github_state {
                    GitHubState::Connected { config, .. } => config.token.clone(),
                    _ => self.gh_authed_token.clone(),
                };
                self.github_state = GitHubState::NeedsSetup;
                if let Some(cfg) = crate::github::load_config(&self.project_path) {
                    if !cfg.owner.is_empty() && !cfg.repo.is_empty() {
                        self.github_state = GitHubState::Connected {
                            config: cfg,
                            file_sha: String::new(),
                            dirty: false,
                            last_edit: web_time::Instant::now(),
                            last_committed_data_version: dv,
                            committing: false,
                            commit_result: None,
                            merge_pending: None,
                            last_error: None,
                            conflict_url: None,
                            clone_path,
                            needs_push: false,
                            pushing: false,
                            push_result: None,
                        };
                    } else {
                        self.gh_authed_token = if cfg.token.is_empty() { saved_token } else { cfg.token };
                    }
                } else {
                    self.gh_authed_token = saved_token;
                }
            }
            Err(e) => eprintln!("Failed to open project: {e}"),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_in_new_window(path: &Path) {
        if let Ok(exe) = std::env::current_exe() {
            std::process::Command::new(exe).arg(path).spawn().ok();
        }
    }

    fn ensure_local_source(store: &dyn Store) -> Uuid {
        let sources = store.load_sources();
        if let Some(s) = sources.iter().find(|s| s.name == "Local") {
            return s.id;
        }
        let s = SourceDoc::local();
        let id = s.id;
        store.save_source(&s);
        id
    }

    /// Serialise the current in-memory store to JSON. Used by the web GitHub commit
    /// and by the export binary's snapshot path.
    pub(super) fn snapshot_json(&self) -> String {
        let name = self.project_path.to_string_lossy();
        let snap = ProjectSnapshot::from_store(self.store.as_ref(), name);
        snap.to_ndjson()
    }

    /// Commit debounced filter drafts (tag and description queries) to `self.filter`.
    pub(super) fn apply_filter_debounce(&mut self, ctx: &egui::Context) {
        let mut pending = false;
        if let Some(since) = self.tag_query_dirty_since {
            if since.elapsed() >= FILTER_DEBOUNCE {
                self.filter.tag_query = self.tag_query_draft.clone();
                self.tag_query_dirty_since = None;
            } else {
                pending = true;
            }
        }
        if let Some(since) = self.name_query_dirty_since {
            if since.elapsed() >= FILTER_DEBOUNCE {
                self.filter.name_query = self.name_query_draft.clone();
                self.name_query_dirty_since = None;
            } else {
                pending = true;
            }
        }
        if let Some(since) = self.desc_query_dirty_since {
            if since.elapsed() >= FILTER_DEBOUNCE {
                self.filter.desc_query = self.desc_query_draft.clone();
                self.desc_query_dirty_since = None;
            } else {
                pending = true;
            }
        }
        if pending {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    pub(super) fn reload(&mut self) {
        self.events = self.store.load_events();
        self.connections = self.store.load_connections();
        self.tags = self.store.load_tags();
        self.sources = self.store.load_sources();
        self.conn_types = self.store.load_conn_types();
        self.saved_views = self.store.load_saved_views();
        let (ordered, conflicts) = sort_events(&self.events);
        self.ordered_ids = ordered;
        self.conflict_ids = conflicts;
        self.data_version = self.data_version.wrapping_add(1);
        self.on_data_mutated();

        // Keep active_view_id pointing at an existing view; if stale or absent, pick first.
        let active_exists = self
            .active_view_id
            .is_some_and(|id| self.saved_views.iter().any(|v| v.id == id));
        if !active_exists {
            if let Some(first) = self.saved_views.first().cloned() {
                self.active_view_id = Some(first.id);
                self.edit_view_filter = Some(first.filter.clone());
                self.filter = first.filter.clone();
                self.prev_filter = self.filter.clone();
                self.all_sources_unchecked = false;
            } else {
                self.active_view_id = None;
                self.edit_view_filter = None;
            }
        }
    }

    // ── Mutation actions (logic, no egui dependency) ──────────────────────────

    pub fn create_event(
        &mut self,
        name: String,
        description: String,
        time: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Uuid {
        let mut ev = EventDoc::new(name, self.local_source_id);
        ev.info.description = description;
        ev.time = time;
        let id = ev.info.id;
        self.store.save_event(&ev);
        self.push_undo(UndoOp::CreateEvent(id));
        self.reload();
        id
    }

    pub fn create_connection_with(
        &mut self,
        name: String,
        description: String,
        type_id: Uuid,
        events: HashSet<Uuid>,
    ) -> Uuid {
        let mut conn = ConnectionDoc::new(name, type_id);
        conn.info.description = description;
        conn.events = events;
        let id = conn.info.id;
        self.store.save_connection(&conn);
        self.push_undo(UndoOp::CreateConnection(id));
        self.reload();
        id
    }

    pub fn delete_event_id(&mut self, id: Uuid) {
        if let Some(doc) = self.events.iter().find(|e| e.info.id == id).cloned() {
            self.push_undo(UndoOp::DeleteEvent(doc));
            self.store.delete_event(id);
        }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }

    pub fn delete_connection_id(&mut self, id: Uuid) {
        if let Some(doc) = self.connections.iter().find(|c| c.info.id == id).cloned() {
            self.push_undo(UndoOp::DeleteConnection(doc));
            self.store.delete_connection(id);
        }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }

    pub fn delete_tags(&mut self, ids: impl IntoIterator<Item = Uuid>) {
        let ids: HashSet<Uuid> = ids.into_iter().collect();
        if ids.is_empty() {
            return;
        }
        let mut ops: Vec<UndoOp> = Vec::new();
        for doc in self.tags.iter().filter(|t| ids.contains(&t.id)) {
            ops.push(UndoOp::DeleteTag(doc.clone()));
        }
        for id in &ids {
            self.store.delete_tag(*id);
        }
        match ops.len() {
            0 => {}
            1 => self.push_undo(ops.pop().unwrap()),
            _ => self.push_undo(UndoOp::Multi(ops)),
        }
        self.reload();
    }

    /// Find or create a tag by `::` path; returns its UUID.
    /// Creates missing path segments with no color and order = 0.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn find_or_create_tag_path(&mut self, path: &str) -> Option<Uuid> {
        let parts: Vec<&str> = path
            .split("::")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            return None;
        }
        let mut prefix: Vec<Uuid> = vec![];
        let mut final_id = Uuid::nil();
        for part in &parts {
            if let Some(t) = self
                .tags
                .iter()
                .find(|t| t.name == *part && t.prefix == prefix)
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
                self.push_undo(UndoOp::CreateTag(final_id));
                self.store.save_tag(&tag);
                self.tags.push(tag);
            }
            prefix.push(final_id);
        }
        Some(final_id).filter(|id| *id != Uuid::nil())
    }

    pub fn update_event(&mut self, id: Uuid, f: impl FnOnce(&mut EventDoc)) {
        if let Some(mut doc) = self.events.iter().find(|e| e.info.id == id).cloned() {
            self.push_undo(UndoOp::Event(doc.clone()));
            f(&mut doc);
            self.store.save_event(&doc);
            self.reload();
        }
    }

    /// Tag-only update: saves and patches in-memory without a full DB reload.
    /// Safe because tag changes don't affect ordering, connections, or sources.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn update_event_tags(&mut self, id: Uuid, f: impl FnOnce(&mut EventDoc)) {
        let Some(idx) = self.events.iter().position(|e| e.info.id == id) else {
            return;
        };
        let undo = UndoOp::Event(self.events[idx].clone());
        self.push_undo(undo);
        f(&mut self.events[idx]);
        self.store.save_event(&self.events[idx]);
        self.data_version = self.data_version.wrapping_add(1);
        self.on_data_mutated();
    }

    pub fn update_connection(&mut self, id: Uuid, f: impl FnOnce(&mut ConnectionDoc)) {
        if let Some(mut doc) = self.connections.iter().find(|c| c.info.id == id).cloned() {
            self.push_undo(UndoOp::Connection(doc.clone()));
            f(&mut doc);
            self.store.save_connection(&doc);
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
        let result = self.apply_op_raw(op);
        if result.is_some() {
            self.reload();
        }
        result
    }

    /// Apply one undo/redo op without reloading; `apply_op` reloads once at the end
    /// so composite `Multi` operations avoid repeated full-table reloads.
    fn apply_op_raw(&mut self, op: UndoOp) -> Option<UndoOp> {
        match op {
            UndoOp::Event(before) => {
                let id = before.info.id;
                if let Some(doc) = self.events.iter().find(|e| e.info.id == id).cloned() {
                    let inverse = UndoOp::Event(doc);
                    self.store.save_event(&before);
                    return Some(inverse);
                }
                None
            }
            UndoOp::Connection(before) => {
                let id = before.info.id;
                if let Some(doc) = self.connections.iter().find(|c| c.info.id == id).cloned() {
                    let inverse = UndoOp::Connection(doc);
                    self.store.save_connection(&before);
                    return Some(inverse);
                }
                None
            }
            UndoOp::CreateEvent(id) => {
                if let Some(doc) = self.events.iter().find(|e| e.info.id == id).cloned() {
                    self.store.delete_event(id);
                    return Some(UndoOp::DeleteEvent(doc));
                }
                None
            }
            UndoOp::CreateConnection(id) => {
                if let Some(doc) = self.connections.iter().find(|c| c.info.id == id).cloned() {
                    self.store.delete_connection(id);
                    return Some(UndoOp::DeleteConnection(doc));
                }
                None
            }
            UndoOp::DeleteEvent(doc) => {
                let id = doc.info.id;
                self.store.save_event(&doc);
                Some(UndoOp::CreateEvent(id))
            }
            UndoOp::DeleteConnection(doc) => {
                let id = doc.info.id;
                self.store.save_connection(&doc);
                Some(UndoOp::CreateConnection(id))
            }
            UndoOp::CreateTag(id) => {
                if let Some(doc) = self.tags.iter().find(|t| t.id == id).cloned() {
                    self.store.delete_tag(id);
                    return Some(UndoOp::DeleteTag(doc));
                }
                None
            }
            UndoOp::DeleteTag(doc) => {
                let id = doc.id;
                self.store.save_tag(&doc);
                Some(UndoOp::CreateTag(id))
            }
            UndoOp::Multi(ops) => {
                let mut inverses = Vec::new();
                for op in ops {
                    if let Some(inv) = self.apply_op_raw(op) {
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
        let ev_ids: HashSet<Uuid> = self
            .selected
            .iter()
            .chain(self.extra_selected.iter())
            .filter_map(|s| {
                if let Selected::Event(id) = s {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect();
        let conn_ids: HashSet<Uuid> = self
            .selected
            .iter()
            .chain(self.extra_selected.iter())
            .filter_map(|s| {
                if let Selected::Connection(id) = s {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect();
        if ev_ids.is_empty() && conn_ids.is_empty() {
            return;
        }

        let ev_docs: Vec<EventDoc> = self
            .events
            .iter()
            .filter(|e| ev_ids.contains(&e.info.id))
            .cloned()
            .collect();
        let conn_docs: Vec<ConnectionDoc> = self
            .connections
            .iter()
            .filter(|c| conn_ids.contains(&c.info.id))
            .cloned()
            .collect();

        let mut ops: Vec<UndoOp> = Vec::new();
        for doc in ev_docs {
            let id = doc.info.id;
            ops.push(UndoOp::DeleteEvent(doc));
            self.store.delete_event(id);
        }
        for doc in conn_docs {
            let id = doc.info.id;
            ops.push(UndoOp::DeleteConnection(doc));
            self.store.delete_connection(id);
        }
        if !ops.is_empty() {
            self.push_undo(UndoOp::Multi(ops));
        }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }

    // Select all currently visible events and connections.
    pub(super) fn select_all_visible(&mut self) {
        let by_id = tag_by_id(&self.tags);
        let mut all: Vec<Selected> = self
            .events
            .iter()
            .filter(|e| event_visible(e, &by_id, &self.filter))
            .map(|e| Selected::Event(e.info.id))
            .chain(
                self.connections
                    .iter()
                    .filter(|c| connection_visible(c, &by_id, &self.filter))
                    .map(|c| Selected::Connection(c.info.id)),
            )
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
        self.find_or_create_tag_impl(query, true)
    }

    /// Like `find_or_create_tag`, but new tags keep `order = 0` instead of
    /// receiving an increasing priority. Used for plugin imports so imported
    /// tags do not add ordering to the project.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn find_or_create_tag_unordered(&mut self, query: &str) -> Uuid {
        self.find_or_create_tag_impl(query, false)
    }

    fn find_or_create_tag_impl(&mut self, query: &str, assign_order: bool) -> Uuid {
        let parts: Vec<&str> = query
            .split("::")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if parts.is_empty() {
            return Uuid::nil();
        }
        let mut next_order = self.tags.iter().map(|t| t.order).max().unwrap_or(0) + 1;
        let mut prefix: Vec<Uuid> = vec![];
        let mut final_id = Uuid::nil();
        for part in &parts {
            if let Some(t) = self
                .tags
                .iter()
                .find(|t| t.name.as_str() == *part && t.prefix == prefix)
            {
                final_id = t.id;
            } else {
                let tag = TagDoc {
                    id: Uuid::new_v4(),
                    name: part.to_string(),
                    prefix: prefix.clone(),
                    order: if assign_order { next_order } else { 0 },
                    bg_color: None,
                    text_color: None,
                };
                next_order += 1;
                final_id = tag.id;
                self.store.save_tag(&tag);
                self.tags.push(tag); // update in-place; caller does reload()
            }
            prefix.push(final_id);
        }
        final_id
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ensure_source(&mut self, source_name: &str, source_id: &str) -> Uuid {
        if let Some(source) = self
            .sources
            .iter()
            .find(|s| s.source_id.as_deref() == Some(source_id))
        {
            return source.id;
        }
        let source = SourceDoc {
            id: Uuid::new_v4(),
            name: source_name.to_string(),
            source_id: Some(source_id.to_string()),
            last_synced: None,
            default_folder: None,
            tags: HashSet::new(),
        };
        let id = source.id;
        self.store.save_source(&source);
        self.sources.push(source);
        id
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn insert_import_tags(&mut self, tags: &mut HashSet<Uuid>, tag_paths: &[String]) {
        for tag_path in tag_paths {
            let tid = self.find_or_create_tag_unordered(tag_path);
            if tid != Uuid::nil() {
                tags.insert(tid);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn import_from_plugin(
        &mut self,
        data: ImportData,
        plugin_id: Option<&str>,
    ) -> (usize, usize) {
        let result = importer::apply_import(self.store.as_ref(), data, plugin_id);
        self.reload();
        result
    }

    // Multi-source import (e.g. YouTube: one ImportData per author).
    // Two-pass so connections can cross-reference events from different sources.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn import_from_plugin_multi(
        &mut self,
        all_data: Vec<ImportData>,
        plugin_id: &str,
    ) -> (usize, usize) {
        let plugin_tag = self.find_or_create_tag_unordered(&format!("plugin::{plugin_id}"));

        let mut name_to_uuid: HashMap<String, Uuid> = HashMap::new();
        let mut existing_ids: HashMap<(Uuid, String), Uuid> = self
            .events
            .iter()
            .flat_map(|e| {
                e.sources
                    .iter()
                    .map(move |sid| ((*sid, e.info.name.clone()), e.info.id))
            })
            .collect();
        let mut event_docs: HashMap<Uuid, EventDoc> =
            self.events.iter().map(|e| (e.info.id, e.clone())).collect();
        let mut source_ids: Vec<Uuid> = Vec::new();
        let mut events_added = 0;

        for data in &all_data {
            let source_id = self.ensure_source(&data.source_name, &data.source_id);
            if !source_ids.contains(&source_id) {
                source_ids.push(source_id);
            }

            for ev in &data.events {
                let mut tags_set = HashSet::new();
                self.insert_import_tags(&mut tags_set, &ev.tags);
                let key = (source_id, ev.name.clone());
                if let Some(&uid) = existing_ids.get(&key) {
                    name_to_uuid.insert(ev.name.clone(), uid);
                    if let Some(doc) = event_docs.get_mut(&uid) {
                        doc.time = ev.time;
                        doc.info.description = ev.description.clone();
                        doc.info.tags = tags_set;
                        self.store.save_event(doc);
                    }
                } else {
                    let mut doc = EventDoc::new(ev.name.clone(), source_id);
                    doc.time = ev.time;
                    doc.info.description = ev.description.clone();
                    doc.info.tags = tags_set;
                    let uid = doc.info.id;
                    existing_ids.insert(key, uid);
                    name_to_uuid.insert(ev.name.clone(), uid);
                    event_docs.insert(uid, doc.clone());
                    self.store.save_event(&doc);
                    events_added += 1;
                }
            }
        }

        // Stamp plugin tag + last_synced on all created/found sources
        let now = chrono::Utc::now();
        for doc in self.sources.iter_mut() {
            if source_ids.contains(&doc.id) {
                if plugin_tag != Uuid::nil() {
                    doc.tags.insert(plugin_tag);
                }
                doc.last_synced = Some(now);
                let snapshot = doc.clone();
                self.store.save_source(&snapshot);
            }
        }

        // Pass 2: connections — can reference events from any source via name_to_uuid
        let mut connections_added = 0;
        if let Some(ct) = self.conn_types.first().cloned() {
            for data in &all_data {
                for ci in &data.connections {
                    let resolved: HashSet<Uuid> = ci
                        .event_names
                        .iter()
                        .filter_map(|n| name_to_uuid.get(n).copied())
                        .collect();
                    let mut tags_set = HashSet::new();
                    self.insert_import_tags(&mut tags_set, &ci.tags);
                    if let Some(mut existing) = self
                        .connections
                        .iter()
                        .find(|c| c.info.name == ci.name && c.events == resolved)
                        .cloned()
                    {
                        existing.connection_type = ct.id;
                        existing.info.tags = tags_set;
                        self.store.save_connection(&existing);
                    } else {
                        let conn = ConnectionDoc {
                            info: InfoPart {
                                id: Uuid::new_v4(),
                                name: ci.name.clone(),
                                tags: tags_set,
                                description: String::new(),
                            },
                            connection_type: ct.id,
                            events: resolved,
                        };
                        self.store.save_connection(&conn);
                        self.connections.push(conn);
                        connections_added += 1;
                    }
                }
            }
        }

        self.reload();
        (events_added, connections_added)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn load_keybinds(path: &std::path::Path) -> KeybindsConfig {
        let p = path.join("keybinds.json");
        std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn save_keybinds(&self) {
        let p = self.project_path.join("keybinds.json");
        if let Ok(json) = serde_json::to_string_pretty(&self.keybinds) {
            std::fs::write(p, json).ok();
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn save_keybinds(&self) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn load_plugin_settings(path: &std::path::Path) -> HashMap<String, String> {
        let p = path.join("plugin_settings.json");
        std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn save_plugin_settings(&self) {
        let p = self.project_path.join("plugin_settings.json");
        if let Ok(json) = serde_json::to_string_pretty(&self.plugin_settings) {
            std::fs::write(p, json).ok();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn load_app_settings(path: &std::path::Path) -> AppSettings {
        std::fs::read_to_string(path.join("app_settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn save_app_settings(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.app_settings) {
            std::fs::write(self.project_path.join("app_settings.json"), json).ok();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn load_external_repos() -> Vec<ExternalPluginRepo> {
        let path =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("external_plugins.json");
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn save_external_repos(&self) {
        let path =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("external_plugins.json");
        if let Ok(json) = serde_json::to_string_pretty(&self.external_repos) {
            std::fs::write(path, json).ok();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_active_workers(&self) {
        let infos = self.workers.active_infos();
        if let Ok(json) = serde_json::to_string_pretty(&infos) {
            std::fs::write(self.project_path.join("active_workers.json"), json).ok();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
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
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_test_scenario(&mut self, idx: usize) {
        let original_path = self
            .test_runner
            .as_ref()
            .map(|r| r.original_path.clone())
            .unwrap_or_else(|| self.project_path.clone());

        let temp_path = std::env::temp_dir().join(format!("timeline_test_{idx}"));
        let _ = std::fs::remove_dir_all(&temp_path);
        self.open_project(temp_path);

        let steps = tests::scenarios::ALL
            .get(idx)
            .map(|s| s.steps.len())
            .unwrap_or(0);
        self.test_runner = Some(TestRunner {
            scenario_idx: idx,
            step_idx: 0,
            results: vec![None; steps],
            original_path,
        });
    }

    /// Restore the original project and close the test panel.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn close_test_panel(&mut self) {
        if let Some(runner) = self.test_runner.take() {
            self.open_project(runner.original_path);
        }
        self.show_test_panel = false;
    }

    pub fn clear_test_data(&mut self) {
        for doc in self.store.load_events() {
            self.store.delete_event(doc.info.id);
        }
        for doc in self.store.load_connections() {
            self.store.delete_connection(doc.info.id);
        }
        for doc in self.store.load_tags() {
            self.store.delete_tag(doc.id);
        }
        self.selected = None;
        self.extra_selected.clear();
        self.reload();
    }
}

#[cfg(test)]
impl App {
    pub fn events(&self) -> &[EventDoc] {
        &self.events
    }
    pub fn connections(&self) -> &[ConnectionDoc] {
        &self.connections
    }
    pub fn conn_types(&self) -> &[ConnectionTypeDoc] {
        &self.conn_types
    }
}

// ── eframe::App ───────────────────────────────────────────────────────────────

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.profiler.begin_frame();
        self.poll_github(ctx);
        // Poll worker status updates and drain import queue every frame
        #[cfg(not(target_arch = "wasm32"))]
        {
            // pending_open_project is now drained inside open_project_dialog()
            if let Some(rx) = &self.pending_bg_import {
                if rx.try_recv().is_ok() {
                    self.pending_bg_import = None;
                    self.reload();
                }
            }
            self.workers.poll();
            crate::proxy::save_if_dirty(&self.project_path);
            crate::proxy::check_auto_fetch(&self.project_path);
            let pending: Vec<_> = {
                let mut q = self.import_queue.lock().unwrap();
                q.drain(..).collect()
            };
            if !pending.is_empty() && self.pending_bg_import.is_none() {
                if let Some(db) = self.store.clone_bonsai_db() {
                    use crate::store::BonsaiStore;
                    let (tx, rx) = std::sync::mpsc::channel::<()>();
                    let egui_ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let store = BonsaiStore::new(db);
                        for (plugin_id, data) in pending {
                            crate::app::importer::apply_import(&store, data, Some(&plugin_id));
                        }
                        tx.send(()).ok();
                        egui_ctx.request_repaint();
                    });
                    self.pending_bg_import = Some(rx);
                } else {
                    for (plugin_id, data) in pending {
                        self.import_from_plugin(data, Some(&plugin_id));
                    }
                    self.reload();
                }
            }
            // Repaint while workers are active: 200ms for running, 2s for paused
            let active = self.workers.active_infos();
            if !active.is_empty() {
                let any_running = active
                    .iter()
                    .any(|i| i.status == crate::workers::WorkerStatus::Running);
                ctx.request_repaint_after(std::time::Duration::from_millis(if any_running {
                    200
                } else {
                    2000
                }));
            }
        }

        let no_focus = !ctx.memory(|m| m.focused().is_some());
        let (do_undo, do_redo, do_test_panel, do_select_all, do_delete_multi, do_profiler) = ctx
            .input(|i| {
                (
                    self.keybinds.undo.matches(i),
                    self.keybinds.redo.matches(i),
                    self.keybinds.test_panel.matches(i),
                    no_focus && i.modifiers.ctrl && i.key_pressed(egui::Key::A),
                    no_focus && !self.extra_selected.is_empty() && self.keybinds.delete.matches(i),
                    i.key_pressed(egui::Key::F12),
                )
            });
        if do_undo {
            self.undo();
        }
        if do_redo {
            self.redo();
        }
        if do_select_all {
            self.select_all_visible();
        }
        if do_delete_multi {
            self.delete_selected();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if do_test_panel {
            if self.show_test_panel {
                self.close_test_panel();
            } else {
                self.show_test_panel = true;
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = do_test_panel;
        if do_profiler {
            self.show_profiler = !self.show_profiler;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "Timeline — {}",
            self.project_path.display()
        )));

        self.apply_filter_debounce(ctx);

        // Auto-save filter to active view — debounced 1s to avoid DB writes on every keystroke/click
        if self.filter != self.prev_filter {
            // Keep edit_view_filter in sync so the live-apply block never overwrites
            // changes made outside the view panel (search boxes, source toggles, …).
            if let Some(ref mut draft) = self.edit_view_filter {
                *draft = self.filter.clone();
            }
            self.view_save_dirty_since
                .get_or_insert_with(web_time::Instant::now);
            self.prev_filter = self.filter.clone();
        }
        if let Some(since) = self.view_save_dirty_since {
            if since.elapsed() >= std::time::Duration::from_secs(1) {
                self.view_save_dirty_since = None;
                if let Some(vid) = self.active_view_id {
                    let filter = self.filter.clone();
                    if let Some(mut view) = self
                        .store
                        .load_saved_views()
                        .into_iter()
                        .find(|v| v.id == vid)
                    {
                        view.filter = filter.clone();
                        self.store.save_saved_view(&view);
                    }
                    if let Some(v) = self.saved_views.iter_mut().find(|v| v.id == vid) {
                        v.filter = filter;
                    }
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }
        }

        let t = web_time::Instant::now();
        self.top_bar(ctx);
        self.profiler.record("top_bar", t.elapsed());

        self.github_bottom_bar(ctx);
        self.github_setup_panel(ctx);

        #[cfg(not(target_arch = "wasm32"))]
        if self.show_test_panel {
            self.test_panel(ctx);
        }
        if self.show_settings {
            self.settings_window(ctx);
        }
        if self.show_profiler {
            self.profiler_window(ctx);
        }

        match self.active_tab {
            Tab::File => {
                let t = web_time::Instant::now();
                self.navbar(ctx);
                self.profiler.record("navbar", t.elapsed());

                let t = web_time::Instant::now();
                self.right_panel(ctx);
                self.profiler.record("right_panel", t.elapsed());

                let t = web_time::Instant::now();
                self.timeline_panel(ctx);
                self.profiler.record("timeline_panel", t.elapsed());
            }
            Tab::Tags => {
                let t = web_time::Instant::now();
                self.tags_panel(ctx);
                self.profiler.record("tags_panel", t.elapsed());
            }
            Tab::Connections => {
                let t = web_time::Instant::now();
                self.connections_panel(ctx);
                self.profiler.record("connections_panel", t.elapsed());
            }
            Tab::Sources => {
                let t = web_time::Instant::now();
                self.sources_panel(ctx);
                self.profiler.record("sources_panel", t.elapsed());
            }
            #[cfg(not(target_arch = "wasm32"))]
            Tab::Plugins => {
                let t = web_time::Instant::now();
                self.plugins_panel(ctx);
                self.profiler.record("plugins_panel", t.elapsed());
            }
            #[cfg(not(target_arch = "wasm32"))]
            Tab::Workers => {
                let t = web_time::Instant::now();
                self.workers_panel(ctx);
                self.profiler.record("workers_panel", t.elapsed());
            }
        }

        self.profiler.end_frame();
        self.profiler.maybe_dump();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.app_settings.restart_workers_on_startup {
                self.save_active_workers();
            } else {
                // clean up stale file
                std::fs::remove_file(self.project_path.join("active_workers.json")).ok();
            }
        }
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
                egui::Grid::new("prof_grid")
                    .striped(true)
                    .min_col_width(130.0)
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new("section").weak().small());
                        ui.label(egui::RichText::new("avg ms").weak().small());
                        ui.label(egui::RichText::new("max ms").weak().small());
                        ui.end_row();
                        for (name, avg, max) in &stats {
                            let hot = *avg > 5.0;
                            let color = if hot {
                                Color32::from_rgb(220, 100, 60)
                            } else {
                                Color32::WHITE
                            };
                            ui.label(egui::RichText::new(*name).monospace().small());
                            ui.label(
                                egui::RichText::new(format!("{avg:.2}"))
                                    .small()
                                    .color(color),
                            );
                            ui.label(egui::RichText::new(format!("{max:.2}")).small().weak());
                            ui.end_row();
                        }
                    });
            });
        self.show_profiler = open;
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

#[cfg(not(target_arch = "wasm32"))]
fn last_project_file() -> Option<PathBuf> {
    std::env::var("HOME").ok().map(|h| {
        PathBuf::from(h)
            .join(".config")
            .join("timeline")
            .join("last_project")
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn save_last_project(path: &Path) {
    if let Some(f) = last_project_file() {
        if let Some(parent) = f.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        std::fs::write(&f, path.to_string_lossy().as_bytes()).ok();
    }
    add_to_recent_projects(path);
}

#[cfg(not(target_arch = "wasm32"))]
fn recent_projects_file() -> Option<PathBuf> {
    std::env::var("HOME").ok().map(|h| {
        PathBuf::from(h)
            .join(".config")
            .join("timeline")
            .join("recent_projects.json")
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn load_recent_projects() -> Vec<PathBuf> {
    recent_projects_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .take(5)
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn add_to_recent_projects(path: &Path) {
    let mut list = recent_projects_file()
        .and_then(|f| std::fs::read_to_string(&f).ok())
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default();
    let key = path.to_string_lossy().into_owned();
    list.retain(|p| p != &key);
    list.insert(0, key);
    list.truncate(5);
    if let Some(f) = recent_projects_file() {
        std::fs::write(&f, serde_json::to_string(&list).unwrap_or_default()).ok();
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn default_project_path() -> PathBuf {
    let data_path = PathBuf::from("/data/default");
    if std::fs::create_dir_all(&data_path).is_ok() {
        return data_path;
    }
    if let Some(last) = last_project_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.exists())
    {
        return last;
    }
    std::env::var("HOME")
        .map(|h| PathBuf::from(h).join("timeline_data"))
        .unwrap_or_else(|_| PathBuf::from("timeline_data"))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn picker_start_dir() -> PathBuf {
    let data = PathBuf::from("/data");
    if data.exists() {
        data
    } else {
        std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."))
    }
}

pub(super) fn fmt_time(t: &chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%d %H:%M").to_string()
}

pub(super) const LANE_COLORS: &[Color32] = &[
    Color32::from_rgb(80, 140, 200),
    Color32::from_rgb(200, 115, 80),
    Color32::from_rgb(90, 160, 90),
    Color32::from_rgb(160, 115, 195),
    Color32::from_rgb(190, 165, 65),
    Color32::from_rgb(65, 155, 155),
];
