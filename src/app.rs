use std::collections::HashSet;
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
    model::*,
    sort::sort_events,
};

// ── Tabs ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Default)]
enum Tab { #[default] File, Tags, Connections }

// ── Right-panel mode ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum Selected {
    Event(Uuid),
    Connection(Uuid),
}

struct AddEvent {
    name: String,
    description: String,
    use_time: bool,
    date: chrono::NaiveDate,
    hour: u32,
    minute: u32,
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

struct AddConnection {
    name: String,
    description: String,
    type_id: Option<Uuid>,
    event_ids: HashSet<Uuid>,
    event_pick: Option<Uuid>,
    event_search: String,
}

impl AddConnection {
    fn new(default_type: Option<Uuid>) -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            type_id: default_type,
            event_ids: HashSet::new(),
            event_pick: None,
        }
    }
}

// ── App ───────────────────────────────────────────────────────────────────────

pub struct App {
    db: Database,

    events: Vec<EventDoc>,
    connections: Vec<ConnectionDoc>,
    tags: Vec<TagDoc>,
    sources: Vec<SourceDoc>,
    conn_types: Vec<ConnectionTypeDoc>,
    saved_views: Vec<SavedViewDoc>,

    ordered_ids: Vec<Uuid>,
    conflict_ids: HashSet<Uuid>,

    filter: FilterState,
    selected: Option<Selected>,
    md_cache: CommonMarkCache,
    local_source_id: Uuid,

    // Right-panel mode (None = show selected item)
    add_event: Option<AddEvent>,
    add_conn: Option<AddConnection>,

    // Edit buffers — synced from selected item on selection change
    edit_name: String,
    edit_desc: String,
    edit_date: chrono::NaiveDate,
    edit_hour: u32,
    edit_minute: u32,
    edit_conn_type: Option<Uuid>,
    before_pick: Option<Uuid>,
    after_pick: Option<Uuid>,
    conn_event_pick: Option<Uuid>,
    event_source_pick: Option<Uuid>,
    last_selected: Option<Selected>,

    show_views: bool,
    new_view_name: String,
    add_conn_type_name: String,
    add_source_name: String,
    project_path: PathBuf,

    active_tab: Tab,
    tag_search: String,
    edit_tag_input: String,
    conn_type_edit_id: Option<Uuid>,
    conn_type_edit_name: String,
    conn_type_edit_color: [u8; 3],

    tag_edit_id: Option<Uuid>,
    tag_edit_use_bg: bool,
    tag_edit_bg: [u8; 3],
    tag_edit_use_text: bool,
    tag_edit_text: [u8; 3],

    // true when the user has explicitly unchecked every source
    all_sources_unchecked: bool,
}

impl App {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let project_path = default_project_path();
        std::fs::create_dir_all(&project_path).expect("cannot create project directory");
        let db = db::open_at(&project_path).expect("failed to open database");
        let local_source_id = Self::ensure_local_source(&db);
        Self::ensure_default_conn_type(&db);

        let mut app = Self {
            db,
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
            md_cache: CommonMarkCache::default(),
            local_source_id,
            add_event: None,
            add_conn: None,
            edit_name: String::new(),
            edit_desc: String::new(),
            edit_date: chrono::Utc::now().date_naive(),
            edit_hour: 0,
            edit_minute: 0,
            edit_conn_type: None,
            before_pick: None,
            after_pick: None,
            conn_event_pick: None,
            event_source_pick: None,
            last_selected: None,
            show_views: false,
            new_view_name: String::new(),
            add_conn_type_name: String::new(),
            add_source_name: String::new(),
            active_tab: Tab::File,
            tag_search: String::new(),
            edit_tag_input: String::new(),
            conn_type_edit_id: None,
            conn_type_edit_name: String::new(),
            conn_type_edit_color: [100, 180, 255],
            tag_edit_id: None,
            tag_edit_use_bg: false,
            tag_edit_bg: [80, 80, 80],
            tag_edit_use_text: false,
            tag_edit_text: [220, 220, 220],
            all_sources_unchecked: false,
        };
        app.reload();
        app
    }

    fn open_project(&mut self, path: PathBuf) {
        std::fs::create_dir_all(&path).ok();
        match db::open_at(&path) {
            Ok(new_db) => {
                self.db = new_db;
                self.project_path = path;
                self.local_source_id = Self::ensure_local_source(&self.db);
                Self::ensure_default_conn_type(&self.db);
                self.selected = None;
                self.last_selected = None;
                self.add_event = None;
                self.add_conn = None;
                self.all_sources_unchecked = false;
                self.reload();
            }
            Err(e) => eprintln!("Failed to open project: {e}"),
        }
    }

    fn ensure_local_source(db: &Database) -> Uuid {
        let docs = SourceDoc::all(db).query().unwrap_or_default();
        if let Some(doc) = docs.into_iter().find(|d| d.contents.name == "Local") {
            return doc.contents.id;
        }
        let src = SourceDoc::local();
        let id = src.id;
        src.push_into(db).ok();
        id
    }

    fn ensure_default_conn_type(db: &Database) {
        if ConnectionTypeDoc::all(db).query().unwrap_or_default().is_empty() {
            for (name, color) in [
                ("relates to",    [120u8, 220, 120]),
                ("causes",        [255,   150, 100]),
                ("concurrent with",[200,  150, 255]),
            ] {
                ConnectionTypeDoc { id: Uuid::new_v4(), name: name.into(), color }
                    .push_into(db).ok();
            }
        }
    }

    fn reload(&mut self) {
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
        self.events = load!(EventDoc);
        self.connections = load!(ConnectionDoc);
        self.tags = load!(TagDoc);
        self.sources = load!(SourceDoc);
        self.conn_types = load!(ConnectionTypeDoc);
        self.saved_views = load!(SavedViewDoc);
        let (ordered, conflicts) = sort_events(&self.events);
        self.ordered_ids = ordered;
        self.conflict_ids = conflicts;
    }

    fn update_event(&mut self, id: Uuid, f: impl FnOnce(&mut EventDoc)) {
        let docs = EventDoc::all(&self.db).query().unwrap_or_default();
        if let Some(mut doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
            f(&mut doc.contents);
            doc.update(&self.db).ok();
            self.reload();
        }
    }

    fn update_connection(&mut self, id: Uuid, f: impl FnOnce(&mut ConnectionDoc)) {
        let docs = ConnectionDoc::all(&self.db).query().unwrap_or_default();
        if let Some(mut doc) = docs.into_iter().find(|d| d.contents.info.id == id) {
            f(&mut doc.contents);
            doc.update(&self.db).ok();
            self.reload();
        }
    }
}

// ── eframe::App ───────────────────────────────────────────────────────────────

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(
            format!("Timeline — {}", self.project_path.display())
        ));
        self.top_bar(ctx);
        match self.active_tab {
            Tab::File => {
                self.navbar(ctx);
                self.right_panel(ctx);
                self.timeline_panel(ctx);
            }
            Tab::Tags => self.tags_panel(ctx),
            Tab::Connections => self.connections_panel(ctx),
        }
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn default_project_path() -> PathBuf {
    let data_path = PathBuf::from("/data/default");
    if std::fs::create_dir_all(&data_path).is_ok() {
        return data_path;
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("timeline").join("default")
}

fn picker_start_dir() -> PathBuf {
    let data = PathBuf::from("/data");
    if data.exists() {
        data
    } else {
        std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
    }
}

fn fmt_time(t: &chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%d %H:%M").to_string()
}

// ── Top bar ───────────────────────────────────────────────────────────────────

impl App {
    fn top_bar(&mut self, ctx: &egui::Context) {
        TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let proj_name = self.project_path.file_name()
                    .and_then(|n| n.to_str()).unwrap_or("?");
                ui.strong(format!("📁 {proj_name}"));
                if ui.button("Open Project…").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_directory(picker_start_dir()).pick_folder()
                    {
                        self.open_project(path);
                    }
                }
                ui.separator();
                for (label, tab) in [("File", Tab::File), ("Tags", Tab::Tags), ("Connections", Tab::Connections)] {
                    if ui.selectable_label(self.active_tab == tab, label).clicked() {
                        self.active_tab = tab;
                    }
                }
                if self.active_tab == Tab::File {
                    ui.separator();
                    if ui.selectable_label(self.show_views, "Views").clicked() {
                        self.show_views = !self.show_views;
                        self.add_event = None;
                        self.add_conn = None;
                        self.selected = None;
                    }
                }
            });
        });
    }
}

// ── Left navbar ───────────────────────────────────────────────────────────────

impl App {
    fn navbar(&mut self, ctx: &egui::Context) {
        // Pre-collect to avoid holding immutable borrows during show()
        type EvRow = (Uuid, String, bool, bool, Option<[u8; 3]>, Option<[u8; 3]>);
        let mut sorted_events: Vec<&EventDoc> = if self.all_sources_unchecked {
            vec![]
        } else {
            self.events.iter()
                .filter(|e| event_visible(e, &self.tags, &self.filter))
                .collect()
        };
        sorted_events.sort_by_key(|e| (e.time.is_none(), e.time));
        let all_events: Vec<EvRow> = sorted_events.iter()
            .map(|e| {
                let tags = &self.tags;
                let mut styled: Vec<&TagDoc> = e.info.tags.iter()
                    .filter_map(|tid| tags.iter().find(|t| t.id == *tid))
                    .filter(|t| t.bg_color.is_some() || t.text_color.is_some())
                    .collect();
                styled.sort_by_key(|t| t.order);
                let (bg, tc) = styled.last()
                    .map(|t| (t.bg_color, t.text_color)).unwrap_or((None, None));
                (e.info.id, e.info.name.clone(),
                 e.is_unplaced(), self.conflict_ids.contains(&e.info.id), bg, tc)
            })
            .collect();

        let all_conns: Vec<(Uuid, String, bool)> = {
            let evs = &self.events;
            let tags = &self.tags;
            let filter = &self.filter;
            self.connections.iter()
                .filter(|c| {
                    if connection_visible(c, tags, filter) { return true; }
                    if filter.partial_conn_match && filter.show_connections {
                        return c.events.iter()
                            .filter(|eid| evs.iter().any(|e| &e.info.id == *eid && event_visible(e, tags, filter)))
                            .count() >= 2;
                    }
                    false
                })
                .map(|c| (c.info.id, c.info.name.clone(), c.events.len() < 2))
                .collect()
        };

        let sources: Vec<(Uuid, String)> = self.sources.iter()
            .map(|s| (s.id, s.name.clone())).collect();

        SidePanel::left("navbar").default_width(220.0).show(ctx, |ui| {
            // Filter controls
            ui.add(egui::TextEdit::singleline(&mut self.filter.tag_query)
                .hint_text("tags: colors::(red|blue)").desired_width(f32::INFINITY));
            ui.add(egui::TextEdit::singleline(&mut self.filter.name_query)
                .hint_text("name…").desired_width(f32::INFINITY));
            ui.add(egui::TextEdit::singleline(&mut self.filter.desc_query)
                .hint_text("description…").desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.filter.show_events, "Events");
                ui.checkbox(&mut self.filter.show_connections, "Conn.");
                if ui.selectable_label(self.filter.partial_conn_match, "partial").clicked() {
                    self.filter.partial_conn_match = !self.filter.partial_conn_match;
                }
            });
            ui.separator();

            // Sources
            ui.label(egui::RichText::new("Sources").strong());
            let all_shown = self.filter.source_ids.is_empty() && !self.all_sources_unchecked;
            let mut toggle: Option<(Uuid, bool)> = None;
            for (sid, sname) in &sources {
                let mut shown = all_shown || self.filter.source_ids.contains(sid);
                if ui.checkbox(&mut shown, sname).changed() { toggle = Some((*sid, shown)); }
            }
            if let Some((sid, shown)) = toggle {
                if shown {
                    self.all_sources_unchecked = false;
                    self.filter.source_ids.insert(sid);
                    if self.sources.iter().all(|s| self.filter.source_ids.contains(&s.id)) {
                        self.filter.source_ids.clear(); // back to "show all"
                    }
                } else if all_shown {
                    self.filter.source_ids = self.sources.iter()
                        .filter(|s| s.id != sid).map(|s| s.id).collect();
                    self.all_sources_unchecked = self.filter.source_ids.is_empty();
                } else {
                    self.filter.source_ids.remove(&sid);
                    self.all_sources_unchecked = self.filter.source_ids.is_empty();
                }
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.add_source_name)
                    .hint_text("New source…").desired_width(120.0));
                if ui.small_button("+").clicked() && !self.add_source_name.is_empty() {
                    let id = Uuid::new_v4();
                    let name = std::mem::take(&mut self.add_source_name);
                    SourceDoc { id, name, last_synced: None, default_folder: None }
                        .push_into(&self.db).ok();
                    self.reload();
                }
            });
            ui.separator();

            ScrollArea::vertical().show(ui, |ui| {
                // ── Events ──
                ui.horizontal(|ui| {
                    ui.strong("Events");
                    if ui.small_button("+").clicked() {
                        self.add_event = Some(AddEvent::default());
                        self.add_conn = None;
                        self.selected = None;
                        self.show_views = false;
                    }
                });
                for (id, name, is_unplaced, is_conflict, bg, tc) in &all_events {
                    let prefix = if *is_conflict { "⚠ " } else if *is_unplaced { "○ " } else { "● " };
                    let mut rich = egui::RichText::new(format!("{prefix}{name}"));
                    if let Some(c) = bg { rich = rich.background_color(egui::Color32::from_rgb(c[0], c[1], c[2])); }
                    if let Some(c) = tc { rich = rich.color(egui::Color32::from_rgb(c[0], c[1], c[2])); }
                    let sel = self.selected == Some(Selected::Event(*id));
                    if ui.selectable_label(sel, rich).clicked() {
                        self.selected = Some(Selected::Event(*id));
                        self.add_event = None;
                        self.add_conn = None;
                        self.show_views = false;
                    }
                }

                ui.add_space(6.0);

                // ── Connections ──
                ui.horizontal(|ui| {
                    ui.strong("Connections");
                    if ui.small_button("+").clicked() {
                        self.add_conn = Some(AddConnection::new(self.conn_types.first().map(|t| t.id)));
                        self.add_event = None;
                        self.selected = None;
                        self.show_views = false;
                    }
                });
                for (id, name, is_sparse) in &all_conns {
                    let prefix = if *is_sparse { "⋯ " } else { "↔ " };
                    let sel = self.selected == Some(Selected::Connection(*id));
                    if ui.selectable_label(sel, format!("{prefix}{name}")).clicked() {
                        self.selected = Some(Selected::Connection(*id));
                        self.add_event = None;
                        self.add_conn = None;
                        self.show_views = false;
                    }
                }
            });
        });
    }
}

// ── Right panel ───────────────────────────────────────────────────────────────

impl App {
    fn right_panel(&mut self, ctx: &egui::Context) {
        // Sync edit buffers when selection changes
        if self.selected != self.last_selected {
            self.last_selected = self.selected.clone();
            match &self.selected {
                Some(Selected::Event(id)) => {
                    if let Some(e) = self.events.iter().find(|e| &e.info.id == id) {
                        self.edit_name = e.info.name.clone();
                        self.edit_desc = e.info.description.clone();
                        if let Some(t) = e.time {
                            self.edit_date = t.date_naive();
                            self.edit_hour = t.hour();
                            self.edit_minute = t.minute();
                        } else {
                            self.edit_date = chrono::Utc::now().date_naive();
                            self.edit_hour = 0;
                            self.edit_minute = 0;
                        }
                    }
                }
                Some(Selected::Connection(id)) => {
                    if let Some(c) = self.connections.iter().find(|c| &c.info.id == id) {
                        self.edit_name = c.info.name.clone();
                        self.edit_desc = c.info.description.clone();
                        self.edit_conn_type = Some(c.connection_type);
                    }
                }
                None => {}
            }
            self.before_pick = None;
            self.after_pick = None;
            self.conn_event_pick = None;
            self.event_source_pick = None;
        }

        // Collect what we need before borrow
        let mut do_create_event = false;
        let mut do_create_conn = false;
        let mut do_cancel = false;
        let mut do_save_conn: Option<Uuid> = None;
        let mut do_save_event: Option<Uuid> = None;
        let mut do_add_tag_event: Option<(Uuid, String)> = None;
        let mut do_add_tag_conn: Option<(Uuid, String)> = None;
        let mut do_delete_event: Option<Uuid> = None;
        let mut do_delete_conn: Option<Uuid> = None;
        let mut do_add_source: Option<(Uuid, Uuid)> = None; // (event_id, source_id)

        SidePanel::right("right_panel").default_width(320.0).show(ctx, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                if self.add_event.is_some() {
                    // ── Add Event form ────────────────────────────────
                    ui.heading("Add Event");
                    ui.separator();
                    let state = self.add_event.as_mut().unwrap();
                    ui.label("Name:");
                    ui.text_edit_singleline(&mut state.name);
                    ui.separator();
                    ui.checkbox(&mut state.use_time, "Set specific time");
                    if state.use_time {
                        ui.horizontal(|ui| {
                            ui.add(DatePickerButton::new(&mut state.date).id_salt("add_ev_date"));
                            ui.add(egui::DragValue::new(&mut state.hour).range(0u32..=23u32).suffix("h"));
                            ui.label(":");
                            ui.add(egui::DragValue::new(&mut state.minute).range(0u32..=59u32).suffix("m"));
                        });
                    }
                    ui.separator();
                    ui.label("Description (markdown):");
                    ui.text_edit_multiline(&mut state.description);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Create").clicked() && !state.name.is_empty() {
                            do_create_event = true;
                        }
                        if ui.button("Cancel").clicked() {
                            do_cancel = true;
                        }
                    });

                } else if self.add_conn.is_some() {
                    // ── Add Connection form ───────────────────────────
                    ui.heading("Add Connection");
                    ui.separator();

                    let conn_types = self.conn_types.clone();
                    let all_events: Vec<(Uuid, String)> = self.events.iter()
                        .map(|e| (e.info.id, e.info.name.clone())).collect();

                    let state = self.add_conn.as_mut().unwrap();
                    ui.label("Name:");
                    ui.text_edit_singleline(&mut state.name);
                    ui.label("Type:");
                    for ct in &conn_types {
                        if ui.selectable_label(state.type_id == Some(ct.id), &ct.name).clicked() {
                            state.type_id = Some(ct.id);
                        }
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("Events:").strong());
                    let ev_ids: Vec<Uuid> = state.event_ids.iter().copied().collect();
                    for eid in &ev_ids {
                        ui.horizontal(|ui| {
                            let ename = all_events.iter().find(|(id, _)| id == eid)
                                .map(|(_, n)| n.as_str()).unwrap_or("?");
                            ui.label(ename);
                            if ui.small_button("-").clicked() {
                                state.event_ids.remove(eid);
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        let pick_label = state.event_pick
                            .and_then(|p| all_events.iter().find(|(id, _)| *id == p))
                            .map(|(_, n)| n.as_str()).unwrap_or("— pick —");
                        egui::ComboBox::new("add_conn_ev_pick", "")
                            .selected_text(pick_label)
                            .show_ui(ui, |ui| {
                                for (eid, ename) in &all_events {
                                    if !state.event_ids.contains(eid) {
                                        ui.selectable_value(&mut state.event_pick, Some(*eid), ename);
                                    }
                                }
                            });
                        if ui.small_button("+").clicked() {
                            if let Some(p) = state.event_pick.take() {
                                state.event_ids.insert(p);
                            }
                        }
                    });
                    ui.separator();
                    ui.label("Description (markdown):");
                    ui.text_edit_multiline(&mut state.description);
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Create").clicked() && !state.name.is_empty() && state.type_id.is_some() {
                            do_create_conn = true;
                        }
                        if ui.button("Cancel").clicked() {
                            do_cancel = true;
                        }
                    });

                } else if self.show_views {
                    // ── Views + Connection Types ───────────────────────
                    ui.heading("Views");
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.new_view_name)
                            .hint_text("View name…").desired_width(160.0));
                        if ui.button("Save current").clicked() && !self.new_view_name.is_empty() {
                            let view = SavedViewDoc {
                                id: Uuid::new_v4(),
                                name: std::mem::take(&mut self.new_view_name),
                                filter: self.filter.clone(),
                            };
                            view.push_into(&self.db).ok();
                            self.reload();
                        }
                    });
                    ui.separator();
                    let views = self.saved_views.clone();
                    for view in &views {
                        ui.horizontal(|ui| {
                            if ui.button(&view.name).clicked() {
                                self.filter = view.filter.clone();
                            }
                            if ui.small_button("🗑").clicked() {
                                let docs = SavedViewDoc::all(&self.db).query().unwrap_or_default();
                                for doc in docs {
                                    if doc.contents.id == view.id {
                                        doc.delete(&self.db).ok();
                                        break;
                                    }
                                }
                                self.reload();
                            }
                        });
                    }
                    ui.add_space(8.0);
                    ui.collapsing("Connection Types", |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut self.add_conn_type_name)
                                .hint_text("New type…").desired_width(130.0));
                            if ui.small_button("Add").clicked() && !self.add_conn_type_name.is_empty() {
                                ConnectionTypeDoc::new(std::mem::take(&mut self.add_conn_type_name))
                                    .push_into(&self.db).ok();
                                self.reload();
                            }
                        });
                        for ct in &self.conn_types { ui.label(&ct.name); }
                    });

                } else {
                    match self.selected.clone() {
                        Some(Selected::Event(id)) => {
                            // ── Edit Event ────────────────────────────
                            let e = self.events.iter().find(|e| e.info.id == id).cloned();
                            if let Some(e) = e {
                                ui.heading(format!("Event: {}", e.info.name));
                                ui.separator();

                                ui.label("Name:");
                                ui.text_edit_singleline(&mut self.edit_name);
                                ui.label("Description (markdown):");
                                ui.text_edit_multiline(&mut self.edit_desc);
                                ui.horizontal(|ui| {
                                    if ui.button("Save").clicked() { do_save_event = Some(id); }
                                    if ui.button("🗑 Delete").clicked() { do_delete_event = Some(id); }
                                });
                                ui.separator();

                                // Sources
                                ui.collapsing("📡 Sources", |ui| {
                                    let src_ids: Vec<Uuid> = e.sources.iter().copied().collect();
                                    let all_srcs = self.sources.clone();
                                    for sid in &src_ids {
                                        ui.horizontal(|ui| {
                                            let sname = all_srcs.iter().find(|s| s.id == *sid)
                                                .map(|s| s.name.as_str()).unwrap_or("?");
                                            ui.label(sname);
                                            if ui.small_button("-").clicked() {
                                                self.update_event(id, |ev| { ev.sources.remove(sid); });
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        let pick_label = self.event_source_pick
                                            .and_then(|p| all_srcs.iter().find(|s| s.id == p))
                                            .map(|s| s.name.as_str()).unwrap_or("— pick —");
                                        egui::ComboBox::new("ev_src_pick", "")
                                            .selected_text(pick_label)
                                            .show_ui(ui, |ui| {
                                                for src in &all_srcs {
                                                    if !e.sources.contains(&src.id) {
                                                        ui.selectable_value(&mut self.event_source_pick, Some(src.id), &src.name);
                                                    }
                                                }
                                            });
                                        if ui.small_button("+").clicked() {
                                            if let Some(p) = self.event_source_pick.take() {
                                                do_add_source = Some((id, p));
                                            }
                                        }
                                    });
                                });

                                // Time section
                                ui.collapsing("⏱ Time", |ui| {
                                    if let Some(t) = e.time {
                                        ui.label(egui::RichText::new(fmt_time(&t)).monospace());
                                    }
                                    ui.horizontal(|ui| {
                                        ui.add(DatePickerButton::new(&mut self.edit_date).id_salt("ev_date"));
                                        ui.add(egui::DragValue::new(&mut self.edit_hour).range(0u32..=23u32).suffix("h"));
                                        ui.label(":");
                                        ui.add(egui::DragValue::new(&mut self.edit_minute).range(0u32..=59u32).suffix("m"));
                                    });
                                    ui.horizontal(|ui| {
                                        if ui.button("Set time").clicked() {
                                            let ndt = self.edit_date.and_hms_opt(self.edit_hour, self.edit_minute, 0).unwrap();
                                            self.update_event(id, |ev| { ev.time = Some(ndt.and_utc()); });
                                        }
                                        if e.time.is_some() && ui.button("Clear").clicked() {
                                            self.update_event(id, |ev| { ev.time = None; });
                                        }
                                    });
                                });

                                // Ordering section
                                ui.collapsing("🔗 Ordering", |ui| {
                                    let all_other: Vec<(Uuid, String)> = self.events.iter()
                                        .filter(|ev| ev.info.id != id)
                                        .map(|ev| (ev.info.id, ev.info.name.clone()))
                                        .collect();

                                    ui.label(egui::RichText::new("Comes after:").strong());
                                    let after_ids: Vec<Uuid> = e.after.iter().copied().collect();
                                    for aid in &after_ids {
                                        ui.horizontal(|ui| {
                                            let name = all_other.iter().find(|(i, _)| i == aid)
                                                .map(|(_, n)| n.as_str()).unwrap_or("?");
                                            ui.label(name);
                                            if ui.small_button("-").clicked() {
                                                self.update_event(id, |ev| { ev.after.remove(aid); });
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        let pl = self.after_pick.and_then(|p| all_other.iter().find(|(i, _)| *i == p))
                                            .map(|(_, n)| n.as_str()).unwrap_or("— pick —");
                                        egui::ComboBox::new("after_pick", "").selected_text(pl).show_ui(ui, |ui| {
                                            for (eid, en) in &all_other {
                                                ui.selectable_value(&mut self.after_pick, Some(*eid), en);
                                            }
                                        });
                                        if ui.small_button("+").clicked() {
                                            if let Some(p) = self.after_pick.take() {
                                                self.update_event(id, |ev| { ev.after.insert(p); });
                                            }
                                        }
                                    });

                                    ui.add_space(4.0);
                                    ui.label(egui::RichText::new("Comes before:").strong());
                                    let before_ids: Vec<Uuid> = e.before.iter().copied().collect();
                                    for bid in &before_ids {
                                        ui.horizontal(|ui| {
                                            let name = all_other.iter().find(|(i, _)| i == bid)
                                                .map(|(_, n)| n.as_str()).unwrap_or("?");
                                            ui.label(name);
                                            if ui.small_button("-").clicked() {
                                                self.update_event(id, |ev| { ev.before.remove(bid); });
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        let pl = self.before_pick.and_then(|p| all_other.iter().find(|(i, _)| *i == p))
                                            .map(|(_, n)| n.as_str()).unwrap_or("— pick —");
                                        egui::ComboBox::new("before_pick", "").selected_text(pl).show_ui(ui, |ui| {
                                            for (eid, en) in &all_other {
                                                ui.selectable_value(&mut self.before_pick, Some(*eid), en);
                                            }
                                        });
                                        if ui.small_button("+").clicked() {
                                            if let Some(p) = self.before_pick.take() {
                                                self.update_event(id, |ev| { ev.before.insert(p); });
                                            }
                                        }
                                    });
                                });

                                // Tags
                                ui.collapsing("🏷 Tags", |ui| {
                                    let tag_ids: Vec<Uuid> = e.info.tags.iter().copied().collect();
                                    let all_tags = self.tags.clone();
                                    for tid in &tag_ids {
                                        ui.horizontal(|ui| {
                                            let tname = all_tags.iter().find(|t| t.id == *tid)
                                                .map(|t| t.full_name(&all_tags))
                                                .unwrap_or_else(|| "?".into());
                                            ui.label(&tname);
                                            if ui.small_button("-").clicked() {
                                                self.update_event(id, |ev| { ev.info.tags.remove(tid); });
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        ui.add(egui::TextEdit::singleline(&mut self.edit_tag_input)
                                            .hint_text("tag or a::b::c").desired_width(140.0));
                                        if ui.small_button("+").clicked() && !self.edit_tag_input.is_empty() {
                                            do_add_tag_event = Some((id, std::mem::take(&mut self.edit_tag_input)));
                                        }
                                    });
                                });

                                ui.separator();
                                ui.label(egui::RichText::new("Preview:").weak().small());
                                let desc = e.info.description.clone();
                                CommonMarkViewer::new().show(ui, &mut self.md_cache, &desc);
                            }
                        }

                        Some(Selected::Connection(id)) => {
                            // ── Edit Connection ───────────────────────
                            let c = self.connections.iter().find(|c| c.info.id == id).cloned();
                            if let Some(c) = c {
                                ui.heading(format!("Connection: {}", c.info.name));
                                ui.separator();

                                ui.label("Name:");
                                ui.text_edit_singleline(&mut self.edit_name);

                                ui.label("Type:");
                                let conn_types = self.conn_types.clone();
                                for ct in &conn_types {
                                    if ui.selectable_label(self.edit_conn_type == Some(ct.id), &ct.name).clicked() {
                                        self.edit_conn_type = Some(ct.id);
                                    }
                                }

                                ui.label("Description (markdown):");
                                ui.text_edit_multiline(&mut self.edit_desc);
                                ui.horizontal(|ui| {
                                    if ui.button("Save").clicked() { do_save_conn = Some(id); }
                                    if ui.button("🗑 Delete").clicked() { do_delete_conn = Some(id); }
                                });

                                ui.separator();
                                ui.label(egui::RichText::new("Events in connection:").strong());
                                let all_events: Vec<(Uuid, String)> = self.events.iter()
                                    .map(|e| (e.info.id, e.info.name.clone())).collect();
                                let ev_ids: Vec<Uuid> = c.events.iter().copied().collect();
                                for eid in &ev_ids {
                                    ui.horizontal(|ui| {
                                        let ename = all_events.iter().find(|(i, _)| i == eid)
                                            .map(|(_, n)| n.as_str()).unwrap_or("?");
                                        ui.label(ename);
                                        if ui.small_button("-").clicked() {
                                            self.update_connection(id, |conn| { conn.events.remove(eid); });
                                        }
                                    });
                                }
                                ui.horizontal(|ui| {
                                    let pick_label = self.conn_event_pick
                                        .and_then(|p| all_events.iter().find(|(i, _)| *i == p))
                                        .map(|(_, n)| n.as_str()).unwrap_or("— pick —");
                                    egui::ComboBox::new("conn_ev_pick", "")
                                        .selected_text(pick_label)
                                        .show_ui(ui, |ui| {
                                            for (eid, ename) in &all_events {
                                                if !c.events.contains(eid) {
                                                    ui.selectable_value(&mut self.conn_event_pick, Some(*eid), ename);
                                                }
                                            }
                                        });
                                    if ui.small_button("+").clicked() {
                                        if let Some(p) = self.conn_event_pick.take() {
                                            self.update_connection(id, |conn| { conn.events.insert(p); });
                                        }
                                    }
                                });

                                // Tags
                                ui.collapsing("🏷 Tags", |ui| {
                                    let cid = id;
                                    let tag_ids: Vec<Uuid> = c.info.tags.iter().copied().collect();
                                    let all_tags = self.tags.clone();
                                    for tid in &tag_ids {
                                        ui.horizontal(|ui| {
                                            let tname = all_tags.iter().find(|t| t.id == *tid)
                                                .map(|t| t.full_name(&all_tags))
                                                .unwrap_or_else(|| "?".into());
                                            ui.label(&tname);
                                            if ui.small_button("-").clicked() {
                                                self.update_connection(cid, |conn| { conn.info.tags.remove(tid); });
                                            }
                                        });
                                    }
                                    ui.horizontal(|ui| {
                                        ui.add(egui::TextEdit::singleline(&mut self.edit_tag_input)
                                            .hint_text("tag or a::b::c").desired_width(140.0));
                                        if ui.small_button("+").clicked() && !self.edit_tag_input.is_empty() {
                                            do_add_tag_conn = Some((cid, std::mem::take(&mut self.edit_tag_input)));
                                        }
                                    });
                                });

                                ui.separator();
                                ui.label(egui::RichText::new("Preview:").weak().small());
                                let desc = c.info.description.clone();
                                CommonMarkViewer::new().show(ui, &mut self.md_cache, &desc);
                            }
                        }

                        None => {
                            ui.weak("Select an item or use + to add.");
                        }
                    }
                }
            });
        });

        // ── Apply deferred actions ─────────────────────────────────────────
        if do_create_event {
            let state = self.add_event.take().unwrap();
            let mut ev = EventDoc::new(state.name, self.local_source_id);
            ev.info.description = state.description;
            ev.time = state.use_time.then(|| {
                state.date.and_hms_opt(state.hour, state.minute, 0).unwrap().and_utc()
            });
            ev.push_into(&self.db).ok();
            self.reload();
        }
        if do_create_conn {
            let state = self.add_conn.take().unwrap();
            if let Some(tid) = state.type_id {
                let mut conn = ConnectionDoc::new(state.name, tid);
                conn.info.description = state.description;
                conn.events = state.event_ids;
                conn.push_into(&self.db).ok();
            }
            self.reload();
        }
        if do_cancel {
            self.add_event = None;
            self.add_conn = None;
        }
        if let Some(id) = do_save_event {
            let name = self.edit_name.clone();
            let desc = self.edit_desc.clone();
            self.update_event(id, |ev| {
                ev.info.name = name;
                ev.info.description = desc;
            });
        }
        if let Some(id) = do_save_conn {
            let name = self.edit_name.clone();
            let desc = self.edit_desc.clone();
            let typ = self.edit_conn_type;
            self.update_connection(id, |conn| {
                conn.info.name = name;
                conn.info.description = desc;
                if let Some(t) = typ { conn.connection_type = t; }
            });
        }
        if let Some((eid, tag_name)) = do_add_tag_event {
            let tid = self.find_or_create_tag(&tag_name);
            if tid != Uuid::nil() {
                self.update_event(eid, |ev| { ev.info.tags.insert(tid); });
            }
        }
        if let Some((cid, tag_name)) = do_add_tag_conn {
            let tid = self.find_or_create_tag(&tag_name);
            if tid != Uuid::nil() {
                self.update_connection(cid, |conn| { conn.info.tags.insert(tid); });
            }
        }
        if let Some((eid, sid)) = do_add_source {
            self.update_event(eid, |ev| { ev.sources.insert(sid); });
        }
        if let Some(id) = do_delete_event {
            let docs = EventDoc::all(&self.db).query().unwrap_or_default();
            for doc in docs {
                if doc.contents.info.id == id { doc.delete(&self.db).ok(); break; }
            }
            self.selected = None;
            self.reload();
        }
        if let Some(id) = do_delete_conn {
            let docs = ConnectionDoc::all(&self.db).query().unwrap_or_default();
            for doc in docs {
                if doc.contents.info.id == id { doc.delete(&self.db).ok(); break; }
            }
            self.selected = None;
            self.reload();
        }
    }
}

impl App {
    fn find_or_create_tag(&mut self, query: &str) -> Uuid {
        let parts: Vec<&str> = query.split("::").map(str::trim).filter(|s| !s.is_empty()).collect();
        if parts.is_empty() { return Uuid::nil(); }
        let mut local_tags = self.tags.clone();
        let mut next_order = local_tags.iter().map(|t| t.order).max().unwrap_or(0) + 1;
        let mut prefix: Vec<Uuid> = vec![];
        let mut final_id = Uuid::nil();
        for part in &parts {
            if let Some(t) = local_tags.iter().find(|t| t.name.as_str() == *part && t.prefix == prefix) {
                final_id = t.id;
            } else {
                let tag = TagDoc {
                    id: Uuid::new_v4(), name: part.to_string(), prefix: prefix.clone(),
                    order: next_order, bg_color: None, text_color: None,
                };
                next_order += 1;
                final_id = tag.id;
                local_tags.push(tag.clone());
                tag.push_into(&self.db).ok();
            }
            prefix.push(final_id);
        }
        self.reload();
        final_id
    }

    fn reorder_tag(&mut self, moved_id: Uuid, delta: i32) {
        let mut sorted: Vec<Uuid> = self.tags.iter()
            .map(|t| (t.id, t.order))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        // sort by order, then by id for stability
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

// ── Tags panel ────────────────────────────────────────────────────────────────

impl App {
    fn tags_panel(&mut self, ctx: &egui::Context) {
        let mut do_edit: Option<Uuid> = None;
        let mut do_save: Option<Uuid> = None;
        let mut do_cancel = false;
        let mut do_move_up: Option<Uuid> = None;
        let mut do_move_down: Option<Uuid> = None;

        CentralPanel::default().show(ctx, |ui| {
            ui.heading("Tags");
            ui.label(egui::RichText::new("List is ordered lowest → highest priority. Last (bottom) tag wins.").weak().small());
            ui.add(egui::TextEdit::singleline(&mut self.tag_search)
                .hint_text("Search…").desired_width(300.0));
            ui.separator();

            let query = self.tag_search.to_lowercase();
            let mut sorted_tags = self.tags.clone();
            sorted_tags.sort_by_key(|t| t.order);

            ScrollArea::vertical().show(ui, |ui| {
                for tag in &sorted_tags {
                    let full = tag.full_name(&sorted_tags);
                    if !query.is_empty() && !full.to_lowercase().contains(&query) { continue; }

                    let event_count = self.events.iter().filter(|e| e.info.tags.contains(&tag.id)).count();
                    let conn_count = self.connections.iter().filter(|c| c.info.tags.contains(&tag.id)).count();
                    let is_editing = self.tag_edit_id == Some(tag.id);

                    ui.horizontal(|ui| {
                        // Colored preview swatch
                        let bg = tag.bg_color.map(|c| egui::Color32::from_rgb(c[0], c[1], c[2]))
                            .unwrap_or(egui::Color32::TRANSPARENT);
                        let tc = tag.text_color.map(|c| egui::Color32::from_rgb(c[0], c[1], c[2]))
                            .unwrap_or(egui::Color32::WHITE);
                        let mut rich = egui::RichText::new(&full);
                        if tag.bg_color.is_some() { rich = rich.background_color(bg); }
                        if tag.text_color.is_some() { rich = rich.color(tc); }
                        if ui.selectable_label(false, rich).clicked() {
                            self.filter.tag_query = full.clone();
                            self.active_tab = Tab::File;
                        }
                        ui.weak(format!("({event_count}E {conn_count}C)"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.selectable_label(is_editing, "Style").clicked() {
                                if is_editing { do_cancel = true; } else { do_edit = Some(tag.id); }
                            }
                            if ui.small_button("↓").clicked() { do_move_down = Some(tag.id); }
                            if ui.small_button("↑").clicked() { do_move_up = Some(tag.id); }
                        });
                    });

                    if is_editing {
                        ui.indent("tag_edit", |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.tag_edit_use_bg, "Background:");
                                if self.tag_edit_use_bg {
                                    let mut c32 = egui::Color32::from_rgb(
                                        self.tag_edit_bg[0], self.tag_edit_bg[1], self.tag_edit_bg[2]);
                                    ui.color_edit_button_srgba(&mut c32);
                                    self.tag_edit_bg = [c32.r(), c32.g(), c32.b()];
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.tag_edit_use_text, "Text:");
                                if self.tag_edit_use_text {
                                    let mut c32 = egui::Color32::from_rgb(
                                        self.tag_edit_text[0], self.tag_edit_text[1], self.tag_edit_text[2]);
                                    ui.color_edit_button_srgba(&mut c32);
                                    self.tag_edit_text = [c32.r(), c32.g(), c32.b()];
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.button("Save").clicked() { do_save = Some(tag.id); }
                                if ui.button("Cancel").clicked() { do_cancel = true; }
                                if ui.button("Clear").clicked() {
                                    self.tag_edit_use_bg = false;
                                    self.tag_edit_use_text = false;
                                    do_save = Some(tag.id);
                                }
                            });
                        });
                    }
                }
            });
        });

        if let Some(id) = do_edit {
            if let Some(t) = self.tags.iter().find(|t| t.id == id) {
                self.tag_edit_id = Some(id);
                self.tag_edit_use_bg = t.bg_color.is_some();
                self.tag_edit_bg = t.bg_color.unwrap_or([80, 80, 80]);
                self.tag_edit_use_text = t.text_color.is_some();
                self.tag_edit_text = t.text_color.unwrap_or([220, 220, 220]);
            }
        }
        if do_cancel { self.tag_edit_id = None; }
        if let Some(id) = do_save {
            let bg = self.tag_edit_use_bg.then_some(self.tag_edit_bg);
            let tc = self.tag_edit_use_text.then_some(self.tag_edit_text);
            let docs = TagDoc::all(&self.db).query().unwrap_or_default();
            for mut doc in docs {
                if doc.contents.id == id {
                    doc.contents.bg_color = bg;
                    doc.contents.text_color = tc;
                    doc.update(&self.db).ok();
                    break;
                }
            }
            self.tag_edit_id = None;
            self.reload();
        }
        if let Some(id) = do_move_up   { self.reorder_tag(id, -1); }
        if let Some(id) = do_move_down { self.reorder_tag(id,  1); }
    }
}

// ── Connections panel ─────────────────────────────────────────────────────────

impl App {
    fn connections_panel(&mut self, ctx: &egui::Context) {
        let mut do_edit: Option<Uuid> = None;
        let mut do_save: Option<Uuid> = None;
        let mut do_delete: Option<Uuid> = None;
        let mut do_add = false;

        CentralPanel::default().show(ctx, |ui| {
            ui.heading("Connection Types");
            ui.separator();
            let types = self.conn_types.clone();
            for ct in &types {
                let is_editing = self.conn_type_edit_id == Some(ct.id);
                ui.horizontal(|ui| {
                    let c = ct.color;
                    ui.colored_label(egui::Color32::from_rgb(c[0], c[1], c[2]), "■");
                    ui.label(&ct.name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("🗑").clicked() { do_delete = Some(ct.id); }
                        if ui.selectable_label(is_editing, "Edit").clicked() {
                            if is_editing {
                                self.conn_type_edit_id = None;
                            } else {
                                do_edit = Some(ct.id);
                            }
                        }
                    });
                });
                if is_editing {
                    ui.indent("ct_edit", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Name:");
                            ui.text_edit_singleline(&mut self.conn_type_edit_name);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Color:");
                            let mut c32 = egui::Color32::from_rgb(
                                self.conn_type_edit_color[0],
                                self.conn_type_edit_color[1],
                                self.conn_type_edit_color[2],
                            );
                            ui.color_edit_button_srgba(&mut c32);
                            self.conn_type_edit_color = [c32.r(), c32.g(), c32.b()];
                        });
                        ui.horizontal(|ui| {
                            if ui.button("Save").clicked() { do_save = Some(ct.id); }
                            if ui.button("Cancel").clicked() { self.conn_type_edit_id = None; }
                        });
                    });
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.add_conn_type_name)
                    .hint_text("New type name…").desired_width(200.0));
                if ui.button("+ Add").clicked() && !self.add_conn_type_name.is_empty() {
                    do_add = true;
                }
            });
        });

        if let Some(id) = do_edit {
            if let Some(ct) = self.conn_types.iter().find(|c| c.id == id) {
                self.conn_type_edit_id = Some(id);
                self.conn_type_edit_name = ct.name.clone();
                self.conn_type_edit_color = ct.color;
            }
        }
        if let Some(id) = do_save {
            let name = self.conn_type_edit_name.clone();
            let color = self.conn_type_edit_color;
            let docs = ConnectionTypeDoc::all(&self.db).query().unwrap_or_default();
            for mut doc in docs {
                if doc.contents.id == id {
                    doc.contents.name = name;
                    doc.contents.color = color;
                    doc.update(&self.db).ok();
                    break;
                }
            }
            self.conn_type_edit_id = None;
            self.reload();
        }
        if let Some(id) = do_delete {
            let docs = ConnectionTypeDoc::all(&self.db).query().unwrap_or_default();
            for doc in docs {
                if doc.contents.id == id { doc.delete(&self.db).ok(); break; }
            }
            if self.conn_type_edit_id == Some(id) { self.conn_type_edit_id = None; }
            self.reload();
        }
        if do_add {
            ConnectionTypeDoc::new(std::mem::take(&mut self.add_conn_type_name))
                .push_into(&self.db).ok();
            self.reload();
        }
    }
}

// ── Timeline canvas ───────────────────────────────────────────────────────────

impl App {
    fn timeline_panel(&mut self, ctx: &egui::Context) {
        CentralPanel::default().show(ctx, |ui| {
            if self.all_sources_unchecked {
                ui.centered_and_justified(|ui| {
                    ui.label("Select Sources with Events to show timeline");
                });
            } else {
                ScrollArea::both().show(ui, |ui| {
                    self.paint_timeline(ui);
                });
            }
        });
    }

    fn paint_timeline(&mut self, ui: &mut egui::Ui) {
        // ── Single time-aware ordered list (from sort.rs, cycles excluded) ────
        let conflict_ids = &self.conflict_ids;
        let timeline_events: Vec<&EventDoc> = self.ordered_ids.iter()
            .filter_map(|id| self.events.iter().find(|e| &e.info.id == id))
            .filter(|e| !conflict_ids.contains(&e.info.id))
            .filter(|e| event_visible(e, &self.tags, &self.filter))
            .collect();

        // ── Lanes: sources (git branches) + connections ───────────────────────
        let visible_conns: Vec<&ConnectionDoc> = {
            let evs = &self.events;
            let tags = &self.tags;
            let filter = &self.filter;
            self.connections.iter()
                .filter(|c| c.events.len() >= 2)
                .filter(|c| {
                    if connection_visible(c, tags, filter) { return true; }
                    if filter.partial_conn_match && filter.show_connections {
                        return c.events.iter()
                            .filter(|eid| evs.iter().any(|e| &e.info.id == *eid && event_visible(e, tags, filter)))
                            .count() >= 2;
                    }
                    false
                })
                .collect()
        };

        let num_src        = self.sources.len();
        let orphan_lane    = num_src;
        let num_conn_lanes = visible_conns.len();
        let num_lanes      = num_src + 1 + num_conn_lanes;

        let src_lane_map: std::collections::HashMap<Uuid, usize> = self.sources.iter()
            .enumerate().map(|(i, s)| (s.id, i)).collect();
        let src_color = |i: usize| LANE_COLORS[i % LANE_COLORS.len()];

        let lane_w   = 22.0_f32;
        let row_h    = 34.0_f32;
        let node_r   = 7.0_f32;
        let left_pad = 10.0_f32;
        let header_h = if num_src > 0 || num_conn_lanes > 0 { 80.0_f32 } else { 22.0_f32 };

        let canvas_w = ui.available_width()
            .max(left_pad + num_lanes as f32 * lane_w + 400.0);
        let canvas_h = (timeline_events.len() as f32 * row_h + header_h + 20.0).max(120.0);

        let (response, painter) =
            ui.allocate_painter(egui::vec2(canvas_w, canvas_h), egui::Sense::click());

        let origin = response.rect.min;
        let click  = response.interact_pointer_pos().filter(|_| response.clicked());

        let lane_x   = |i: usize| origin.x + left_pad + i as f32 * lane_w + node_r;
        let conn_x   = |li: usize| lane_x(orphan_lane + 1 + li);
        let row_y    = |r: usize| origin.y + header_h + r as f32 * row_h;
        let text_x0  = origin.x + left_pad + num_lanes as f32 * lane_w + 8.0;

        // ── Source lane headers ───────────────────────────────────────────────
        for (i, src) in self.sources.iter().enumerate() {
            let galley = painter.ctx().fonts(|f| f.layout_no_wrap(
                src.name.clone(),
                FontId::proportional(10.0),
                src_color(i),
            ));
            let mut ts = egui::epaint::TextShape::new(
                egui::pos2(lane_x(i), origin.y + header_h - 4.0),
                galley,
                src_color(i),
            );
            ts.angle = -std::f32::consts::FRAC_PI_2;
            painter.add(ts);
        }

        // ── Source vertical lane lines ────────────────────────────────────────
        for (i, src) in self.sources.iter().enumerate() {
            let rows: Vec<usize> = timeline_events.iter().enumerate()
                .filter(|(_, e)| e.sources.contains(&src.id))
                .map(|(r, _)| r).collect();
            if rows.len() >= 2 {
                painter.line_segment(
                    [egui::pos2(lane_x(i), row_y(*rows.first().unwrap())),
                     egui::pos2(lane_x(i), row_y(*rows.last().unwrap()))],
                    egui::Stroke::new(2.0, src_color(i)));
            }
        }

        // ── Orphan lane ───────────────────────────────────────────────────────
        {
            let rows: Vec<usize> = timeline_events.iter().enumerate()
                .filter(|(_, e)| e.sources.is_empty())
                .map(|(r, _)| r).collect();
            if rows.len() >= 2 {
                painter.line_segment(
                    [egui::pos2(lane_x(orphan_lane), row_y(*rows.first().unwrap())),
                     egui::pos2(lane_x(orphan_lane), row_y(*rows.last().unwrap()))],
                    egui::Stroke::new(1.5, Color32::from_gray(80)));
            }
        }

        // ── Connection lane headers + lines + member dots ─────────────────────
        let event_row: std::collections::HashMap<Uuid, usize> = timeline_events.iter()
            .enumerate().map(|(i, e)| (e.info.id, i)).collect();

        // Pre-compute each row's event-node x (for horizontal connectors)
        let event_primary_x: std::collections::HashMap<usize, f32> = timeline_events.iter()
            .enumerate()
            .map(|(r, ev)| {
                let mut lanes: Vec<usize> = ev.sources.iter()
                    .filter_map(|sid| src_lane_map.get(sid)).copied().collect();
                lanes.sort_unstable();
                let x = if let Some(&li) = lanes.first() { lane_x(li) } else { lane_x(orphan_lane) };
                (r, x)
            })
            .collect();

        for (li, conn) in visible_conns.iter().enumerate() {
            let ct_color = self.conn_types.iter()
                .find(|ct| ct.id == conn.connection_type)
                .map(|ct| Color32::from_rgb(ct.color[0], ct.color[1], ct.color[2]))
                .unwrap_or(LANE_COLORS[li % LANE_COLORS.len()]);
            let cx = conn_x(li);

            // Header (clickable → select connection)
            let hdr = egui::Rect::from_min_size(
                egui::pos2(cx - node_r, origin.y),
                egui::vec2(lane_w, header_h - 2.0),
            );
            let conn_id   = conn.info.id;
            let conn_name = conn.info.name.clone();
            let is_sel = self.selected == Some(Selected::Connection(conn_id));
            if is_sel { painter.rect_filled(hdr, 2.0, ct_color.linear_multiply(0.25)); }

            // Vertical label — rotate text -90° so it reads bottom-to-top
            {
                let galley = painter.ctx().fonts(|f| f.layout_no_wrap(
                    conn_name,
                    FontId::proportional(10.0),
                    ct_color,
                ));
                let mut ts = egui::epaint::TextShape::new(
                    egui::pos2(cx, origin.y + header_h - 4.0),
                    galley,
                    ct_color,
                );
                ts.angle = -std::f32::consts::FRAC_PI_2;
                painter.add(ts);
            }

            if let Some(pos) = click {
                if hdr.contains(pos) {
                    self.selected = Some(Selected::Connection(conn_id));
                    self.add_event = None;
                    self.add_conn = None;
                    self.show_views = false;
                }
            }

            // Vertical line + member dots + thin horizontal connectors to event nodes
            let mut rows: Vec<usize> = conn.events.iter()
                .filter_map(|eid| event_row.get(eid)).copied().collect();
            rows.sort_unstable();
            if rows.len() >= 2 {
                painter.line_segment(
                    [egui::pos2(cx, row_y(*rows.first().unwrap())),
                     egui::pos2(cx, row_y(*rows.last().unwrap()))],
                    egui::Stroke::new(2.0, ct_color));
            }
            for &r in &rows {
                painter.circle_filled(egui::pos2(cx, row_y(r)), node_r * 0.55, ct_color);
                // Thin horizontal line from event node to connection dot
                if let Some(&ex) = event_primary_x.get(&r) {
                    painter.line_segment(
                        [egui::pos2(ex + node_r, row_y(r)),
                         egui::pos2(cx - node_r * 0.55, row_y(r))],
                        egui::Stroke::new(0.5, ct_color.linear_multiply(0.4)),
                    );
                }
            }
        }

        // ── Event nodes ───────────────────────────────────────────────────────
        for (row, ev) in timeline_events.iter().enumerate() {
            let is_dim = ev.is_unplaced() && ev.time.is_none();
            let y = row_y(row);
            let is_sel = self.selected == Some(Selected::Event(ev.info.id));

            let mut ev_src_lanes: Vec<usize> = ev.sources.iter()
                .filter_map(|sid| src_lane_map.get(sid)).copied().collect();
            ev_src_lanes.sort_unstable();
            ev_src_lanes.dedup();

            let (primary_lane, primary_color) = if let Some(&li) = ev_src_lanes.first() {
                let base = src_color(li);
                let c = if is_dim { base.linear_multiply(0.4) } else { base };
                (li, c)
            } else {
                let c = if is_dim { Color32::from_gray(60) } else { Color32::from_gray(160) };
                (orphan_lane, c)
            };

            let x = lane_x(primary_lane);

            // Merge: horizontal bar + secondary dots on other source lanes
            if ev_src_lanes.len() >= 2 {
                let x_last = lane_x(*ev_src_lanes.last().unwrap());
                painter.line_segment([egui::pos2(x, y), egui::pos2(x_last, y)],
                    egui::Stroke::new(2.0, Color32::from_gray(180)));
                for &li in ev_src_lanes.iter().skip(1) {
                    let base = src_color(li);
                    let c = if is_dim { base.linear_multiply(0.4) } else { base };
                    painter.circle_filled(egui::pos2(lane_x(li), y), node_r * 0.65, c);
                }
            }

            // Primary node
            let fill = if is_sel { Color32::WHITE } else { primary_color };
            painter.circle_filled(egui::pos2(x, y), node_r, fill);
            if is_sel {
                painter.circle_stroke(egui::pos2(x, y), node_r + 2.0,
                    egui::Stroke::new(2.0, Color32::LIGHT_BLUE));
            }

            // Label
            let label = match ev.time {
                Some(t) => format!("{} · {}", ev.info.name, t.format("%Y-%m-%d")),
                None => ev.info.name.clone(),
            };
            let text_color = if is_dim { Color32::from_gray(120) } else { Color32::WHITE };
            painter.text(egui::pos2(text_x0, y - 7.0), egui::Align2::LEFT_TOP,
                &label, FontId::proportional(14.0), text_color);

            // Click: node
            if let Some(pos) = click {
                if (pos - egui::pos2(x, y)).length() < node_r + 6.0 {
                    self.selected = Some(Selected::Event(ev.info.id));
                    self.add_event = None;
                    self.add_conn = None;
                    self.show_views = false;
                }
            }
        }
    }
}

const LANE_COLORS: &[Color32] = &[
    Color32::from_rgb(100, 180, 255),
    Color32::from_rgb(255, 150, 100),
    Color32::from_rgb(120, 220, 120),
    Color32::from_rgb(200, 150, 255),
    Color32::from_rgb(255, 220, 80),
    Color32::from_rgb(80, 200, 200),
];

