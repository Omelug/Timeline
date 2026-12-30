use super::super::App;

pub struct Step {
    pub label: &'static str,
    pub run: fn(&mut App) -> Result<(), String>,
}

pub struct Scenario {
    pub name: &'static str,
    pub steps: &'static [Step],
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn assert_event_exists(app: &App, name: &str) -> Result<(), String> {
    if app.events.iter().any(|e| e.info.name == name) {
        Ok(())
    } else {
        Err(format!("event '{name}' not found"))
    }
}

fn assert_connection_exists(app: &App, name: &str) -> Result<(), String> {
    if app.connections.iter().any(|c| c.info.name == name) {
        Ok(())
    } else {
        Err(format!("connection '{name}' not found"))
    }
}

fn assert_tag_exists(app: &App, path: &str) -> Result<(), String> {
    let parts: Vec<&str> = path.split("::").collect();
    let leaf = parts.last().copied().unwrap_or("");
    if app.tags.iter().any(|t| t.name == leaf) {
        Ok(())
    } else {
        Err(format!("tag '{path}' not found"))
    }
}

// ── Scenario 1: create a single event ────────────────────────────────────────

static CREATE_EVENT_STEPS: &[Step] = &[
    Step {
        label: "Clear all data",
        run: |app| {
            app.clear_test_data();
            Ok(())
        },
    },
    Step {
        label: "Create event 'Alpha'",
        run: |app| {
            app.create_event("Alpha".into(), String::new(), None);
            Ok(())
        },
    },
    Step {
        label: "Assert event 'Alpha' exists",
        run: |app| assert_event_exists(app, "Alpha"),
    },
];

// ── Scenario 2: events + connection ──────────────────────────────────────────

fn timestamp(secs: i64) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::from_timestamp(secs, 0)
}

static EVENTS_AND_CONNECTION_STEPS: &[Step] = &[
    Step {
        label: "Clear all data",
        run: |app| {
            app.clear_test_data();
            Ok(())
        },
    },
    Step {
        label: "Create event 'Start'",
        run: |app| {
            app.create_event("Start".into(), String::new(), timestamp(1_700_000_000));
            Ok(())
        },
    },
    Step {
        label: "Create event 'End'",
        run: |app| {
            app.create_event("End".into(), String::new(), timestamp(1_700_100_000));
            Ok(())
        },
    },
    Step {
        label: "Create connection 'Arc'",
        run: |app| {
            let type_id = app.conn_types.first().ok_or("no connection types")?.id;
            let events = app.events.iter().map(|e| e.info.id).collect();
            app.create_connection_with("Arc".into(), String::new(), type_id, events);
            Ok(())
        },
    },
    Step {
        label: "Assert connection 'Arc' exists",
        run: |app| assert_connection_exists(app, "Arc"),
    },
    Step {
        label: "Assert 'Arc' has 2 events",
        run: |app| {
            let c = app
                .connections
                .iter()
                .find(|c| c.info.name == "Arc")
                .ok_or("no Arc")?;
            if c.events.len() == 2 {
                Ok(())
            } else {
                Err(format!("expected 2 events, got {}", c.events.len()))
            }
        },
    },
    Step {
        label: "Assert timeline shows 2 events and connection 'Arc'",
        run: |app| {
            app.rebuild_timeline_cache();
            let events = app.timeline_cache_event_indices.len();
            let conns = app.timeline_cache_conn_indices.len();
            if events == 2 && conns == 1 {
                Ok(())
            } else {
                Err(format!(
                    "timeline cache has {events} events, {conns} connections"
                ))
            }
        },
    },
];

// ── Scenario 3: tag creation ──────────────────────────────────────────────────

static TAG_CREATION_STEPS: &[Step] = &[
    Step {
        label: "Clear all data",
        run: |app| {
            app.clear_test_data();
            Ok(())
        },
    },
    Step {
        label: "Create tag 'colors::red'",
        run: |app| {
            app.find_or_create_tag("colors::red");
            Ok(())
        },
    },
    Step {
        label: "Assert tag 'red' exists",
        run: |app| assert_tag_exists(app, "colors::red"),
    },
    Step {
        label: "Assert tag 'colors' parent exists",
        run: |app| assert_tag_exists(app, "colors"),
    },
    Step {
        label: "Create event with tag",
        run: |app| {
            let tid = app.find_or_create_tag("colors::blue");
            let id = app.create_event("Tagged".into(), String::new(), None);
            app.update_event(id, |ev| {
                ev.info.tags.insert(tid);
            });
            Ok(())
        },
    },
    Step {
        label: "Assert event 'Tagged' has a tag",
        run: |app| {
            let e = app
                .events
                .iter()
                .find(|e| e.info.name == "Tagged")
                .ok_or("no Tagged event")?;
            if e.info.tags.is_empty() {
                Err("no tags on event".into())
            } else {
                Ok(())
            }
        },
    },
];

// ── Registry ──────────────────────────────────────────────────────────────────

pub const ALL: &[Scenario] = &[
    Scenario {
        name: "Create event",
        steps: CREATE_EVENT_STEPS,
    },
    Scenario {
        name: "Events + connection",
        steps: EVENTS_AND_CONNECTION_STEPS,
    },
    Scenario {
        name: "Tag creation",
        steps: TAG_CREATION_STEPS,
    },
];
