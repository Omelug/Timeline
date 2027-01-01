# Real-Time Collaborative Editing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Multiple users can edit the same GitHub-backed timeline simultaneously; changes propagate in real-time, merges are per-record (not per-file), and everything is testable without multiple GitHub accounts or a WebSocket server.

**Architecture:** A `SyncTransport` trait abstracts the real-time channel; `NoopTransport` preserves existing single-user behavior; `LocalChannelTransport` (in-memory mpsc) enables tests. `App` broadcasts a `CollabOp` on every mutation and drains incoming ops each frame. Git/GitHub stays as the persistent storage layer (unchanged). Per-record `updated_at` timestamps replace the current file-level LWW merge.

**Tech Stack:** Rust std `mpsc`, `chrono::DateTime<Utc>` (already in Cargo.toml), existing `Store` trait, existing `ProjectSnapshot::merge`.

## Global Constraints

- No new dependencies.
- `NoopTransport` must be zero-cost — no allocations, no branches hit in the hot frame path.
- `#[serde(default)]` on every new model field for backward-compat NDJSON parsing.
- `cargo test` must stay green throughout; do not break existing 140 passing tests.
- All new code in English; no comments except `ponytail:` markers where shortcuts are taken.
- File sizes stay under 1 000 lines (CODE_CULTURE.md rule); split if a file would exceed.

---

## File Map

| Action | Path | Responsibility |
|--------|------|---------------|
| Create | `src/collab.rs` | `CollabOp` enum, `SyncTransport` trait, `NoopTransport`, `LocalChannelTransport` |
| Modify | `src/model.rs` | Add `updated_at: Option<DateTime<Utc>>` to `EventDoc`, `ConnectionDoc` |
| Modify | `src/snapshot.rs` | `merge_vec` compares per-record `updated_at` instead of file timestamp |
| Modify | `src/app/mod.rs` | `transport` field, `broadcast_op()`, `apply_incoming_ops()` in frame loop |
| Modify | `src/lib.rs` or `src/main.rs` | `pub use collab::*` or module declaration |

---

## Task 1: `CollabOp` + `SyncTransport` trait + `NoopTransport`

**Files:**
- Create: `src/collab.rs`
- Modify: `src/lib.rs` (add `pub mod collab;`)

**Interfaces:**
- Produces: `CollabOp`, `SyncTransport`, `NoopTransport` — used by Tasks 2, 4, 5

- [ ] **Step 1: Declare module in `src/lib.rs`**

Open `src/lib.rs` (or `src/main.rs` — wherever other `mod` declarations live). Add:

```rust
pub mod collab;
```

- [ ] **Step 2: Run `cargo check` to verify module is wired in**

```bash
cargo check 2>&1 | head -20
```
Expected: error about missing file `src/collab.rs` — that's fine, just confirms the mod is seen.

- [ ] **Step 3: Write `src/collab.rs` with op enum and trait**

```rust
use uuid::Uuid;

use crate::model::{
    ConnectionDoc, ConnectionTypeDoc, EventDoc, SavedViewDoc, SourceDoc, TagDoc,
};

#[derive(Debug, Clone)]
pub enum CollabOp {
    UpsertEvent(EventDoc),
    DeleteEvent(Uuid),
    UpsertConnection(ConnectionDoc),
    DeleteConnection(Uuid),
    UpsertTag(TagDoc),
    DeleteTag(Uuid),
    UpsertSource(SourceDoc),
    DeleteSource(Uuid),
    UpsertConnType(ConnectionTypeDoc),
    DeleteConnType(Uuid),
    UpsertView(SavedViewDoc),
    DeleteView(Uuid),
    // ponytail: presence op included for future cursor arrows; App ignores it until rendered
    Presence { user_id: String, cursor_event_id: Option<Uuid> },
}

pub trait SyncTransport: Send {
    fn broadcast(&self, op: CollabOp);
    fn recv_pending(&self) -> Vec<CollabOp>;
}

pub struct NoopTransport;

impl SyncTransport for NoopTransport {
    fn broadcast(&self, _op: CollabOp) {}
    fn recv_pending(&self) -> Vec<CollabOp> { vec![] }
}
```

- [ ] **Step 4: Write a unit test for `NoopTransport`**

Append to `src/collab.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn noop_transport_is_silent() {
        let t = NoopTransport;
        let ev = EventDoc::new("test", Uuid::new_v4());
        t.broadcast(CollabOp::UpsertEvent(ev));
        assert!(t.recv_pending().is_empty());
    }
}
```

- [ ] **Step 5: Run the test**

```bash
cargo test collab::tests::noop_transport_is_silent -- --nocapture
```
Expected: `test collab::tests::noop_transport_is_silent ... ok`

- [ ] **Step 6: Commit**

```bash
git add src/collab.rs src/lib.rs
git commit -m "feat: SyncTransport trait + NoopTransport + CollabOp enum"
```

---

## Task 2: `LocalChannelTransport`

**Files:**
- Modify: `src/collab.rs`

**Interfaces:**
- Consumes: `CollabOp`, `SyncTransport` from Task 1
- Produces: `LocalChannelTransport`, `linked_transports()` — used by Task 5 integration test

- [ ] **Step 1: Add `LocalChannelTransport` to `src/collab.rs`**

After the `NoopTransport` impl, add:

```rust
use std::sync::{Arc, Mutex};

pub struct LocalChannelTransport {
    tx: std::sync::mpsc::Sender<CollabOp>,
    rx: Arc<Mutex<std::sync::mpsc::Receiver<CollabOp>>>,
}

/// Returns two transports wired together: ops sent on A arrive at B and vice versa.
pub fn linked_transports() -> (LocalChannelTransport, LocalChannelTransport) {
    let (a_tx, a_rx) = std::sync::mpsc::channel();
    let (b_tx, b_rx) = std::sync::mpsc::channel();
    (
        LocalChannelTransport { tx: b_tx, rx: Arc::new(Mutex::new(a_rx)) },
        LocalChannelTransport { tx: a_tx, rx: Arc::new(Mutex::new(b_rx)) },
    )
}

impl SyncTransport for LocalChannelTransport {
    fn broadcast(&self, op: CollabOp) {
        self.tx.send(op).ok();
    }

    fn recv_pending(&self) -> Vec<CollabOp> {
        let rx = self.rx.lock().unwrap();
        let mut ops = Vec::new();
        while let Ok(op) = rx.try_recv() {
            ops.push(op);
        }
        ops
    }
}
```

- [ ] **Step 2: Write a test for two linked transports**

Add to `collab::tests`:

```rust
#[test]
fn linked_transports_exchange_ops() {
    let (a, b) = linked_transports();
    let ev = EventDoc::new("hello", Uuid::new_v4());
    let id = ev.info.id;

    a.broadcast(CollabOp::UpsertEvent(ev));

    let ops = b.recv_pending();
    assert_eq!(ops.len(), 1);
    if let CollabOp::UpsertEvent(received) = &ops[0] {
        assert_eq!(received.info.id, id);
    } else {
        panic!("wrong op type");
    }
    // A's receive end is empty
    assert!(a.recv_pending().is_empty());
}
```

- [ ] **Step 3: Run the test**

```bash
cargo test collab::tests::linked_transports_exchange_ops -- --nocapture
```
Expected: `ok`

- [ ] **Step 4: Commit**

```bash
git add src/collab.rs
git commit -m "feat: LocalChannelTransport + linked_transports() for in-process collab tests"
```

---

## Task 3: Per-record `updated_at` + improved merge

**Files:**
- Modify: `src/model.rs` — add `updated_at` to `EventDoc`, `ConnectionDoc`
- Modify: `src/snapshot.rs` — `merge_vec` uses per-record `updated_at`

**Interfaces:**
- Produces: `EventDoc::updated_at`, `ConnectionDoc::updated_at` — stamped in Task 5

The current `ProjectSnapshot::merge` picks a winner at the **file** level (one timestamp for all records). This task moves conflict resolution to the **record** level so concurrent edits to different events don't clobber each other.

- [ ] **Step 1: Add `updated_at` to `EventDoc` in `src/model.rs`**

Find:
```rust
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
```

Replace with:
```rust
pub struct EventDoc {
    pub info: InfoPart,
    #[serde(default)]
    pub time: Option<DateTime<Utc>>,
    pub before: HashSet<Uuid>,
    pub after: HashSet<Uuid>,
    #[serde(default)]
    pub sources: HashSet<Uuid>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    /// BonsaiDB primary key — set after loading, never persisted to DB.
    #[serde(skip)]
    pub bonsai_key: u64,
}
```

Also update `EventDoc::new`:
```rust
pub fn new(name: impl Into<String>, source_id: Uuid) -> Self {
    Self {
        info: InfoPart::new(name),
        time: None,
        before: HashSet::new(),
        after: HashSet::new(),
        sources: HashSet::from([source_id]),
        updated_at: Some(Utc::now()),
        bonsai_key: 0,
    }
}
```

- [ ] **Step 2: Add `updated_at` to `ConnectionDoc` in `src/model.rs`**

Find:
```rust
pub struct ConnectionDoc {
    pub info: InfoPart,
    pub events: HashSet<Uuid>,
    pub connection_type: Uuid,
}
```

Replace with:
```rust
pub struct ConnectionDoc {
    pub info: InfoPart,
    pub events: HashSet<Uuid>,
    pub connection_type: Uuid,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
}
```

Also update `ConnectionDoc::new`:
```rust
pub fn new(name: impl Into<String>, connection_type: Uuid) -> Self {
    Self {
        info: InfoPart::new(name),
        events: HashSet::new(),
        connection_type,
        updated_at: Some(Utc::now()),
    }
}
```

- [ ] **Step 3: Run `cargo test` to check compile + existing tests pass**

```bash
cargo test 2>&1 | tail -20
```
Expected: all existing tests pass (any `PartialEq` comparison on these structs still works since `updated_at` defaults to `None` for old records).

- [ ] **Step 4: Update `merge_vec` in `src/snapshot.rs` to use per-record `updated_at`**

The current `merge_vec` signature uses a `prefer_base: bool` flag from a file-level timestamp. Replace the entire `merge` function:

```rust
pub fn merge(mut local: Self, remote: Self) -> Self {
    fn merge_vec<T: Clone>(
        base: &mut Vec<T>,
        other: Vec<T>,
        id_of: impl Fn(&T) -> Uuid,
        updated_at_of: impl Fn(&T) -> Option<DateTime<Utc>>,
    ) {
        use std::collections::HashMap;
        let mut map: HashMap<Uuid, usize> = base
            .iter()
            .enumerate()
            .map(|(i, x)| (id_of(x), i))
            .collect();
        for item in other {
            let id = id_of(&item);
            match map.get(&id) {
                None => {
                    map.insert(id, base.len());
                    base.push(item);
                }
                Some(&pos) => {
                    let base_ts = updated_at_of(&base[pos]).unwrap_or_default();
                    let item_ts = updated_at_of(&item).unwrap_or_default();
                    if item_ts > base_ts {
                        base[pos] = item;
                    }
                }
            }
        }
    }

    merge_vec(&mut local.events,      remote.events,      |e| e.info.id, |e| e.updated_at);
    merge_vec(&mut local.connections, remote.connections,  |c| c.info.id, |c| c.updated_at);
    // Tags, sources, conn_types, views have no updated_at — fall back to "remote adds new, local keeps existing"
    merge_vec(&mut local.tags,        remote.tags,         |t| t.id,      |_| None);
    merge_vec(&mut local.sources,     remote.sources,      |s| s.id,      |_| None);
    merge_vec(&mut local.conn_types,  remote.conn_types,   |c| c.id,      |_| None);
    merge_vec(&mut local.saved_views, remote.saved_views,  |v| v.id,      |_| None);

    local.exported_at = Some(Utc::now());
    local
}
```

- [ ] **Step 5: Write a merge test with per-record timestamps**

Add to `snapshot.rs` tests:

```rust
#[test]
fn merge_uses_per_record_updated_at() {
    use chrono::Duration;
    let older = Utc::now() - Duration::seconds(60);
    let newer = Utc::now();

    let mut ev_local = EventDoc::new("original", Uuid::new_v4());
    ev_local.updated_at = Some(older);
    let local = ProjectSnapshot { events: vec![ev_local.clone()], ..Default::default() };

    let mut ev_remote = ev_local.clone();
    ev_remote.info.name = "updated remotely".into();
    ev_remote.updated_at = Some(newer);
    let remote = ProjectSnapshot { events: vec![ev_remote], ..Default::default() };

    let merged = ProjectSnapshot::merge(local, remote);
    assert_eq!(merged.events[0].info.name, "updated remotely");
}

#[test]
fn merge_keeps_local_when_newer() {
    use chrono::Duration;
    let older = Utc::now() - Duration::seconds(60);
    let newer = Utc::now();

    let mut ev_local = EventDoc::new("local edit", Uuid::new_v4());
    ev_local.updated_at = Some(newer);
    let local = ProjectSnapshot { events: vec![ev_local.clone()], ..Default::default() };

    let mut ev_remote = ev_local.clone();
    ev_remote.info.name = "stale remote".into();
    ev_remote.updated_at = Some(older);
    let remote = ProjectSnapshot { events: vec![ev_remote], ..Default::default() };

    let merged = ProjectSnapshot::merge(local, remote);
    assert_eq!(merged.events[0].info.name, "local edit");
}
```

- [ ] **Step 6: Run all snapshot tests**

```bash
cargo test snapshot:: -- --nocapture
```
Expected: all pass, including existing roundtrip tests.

- [ ] **Step 7: Commit**

```bash
git add src/model.rs src/snapshot.rs
git commit -m "feat: per-record updated_at on EventDoc/ConnectionDoc, merge uses record-level LWW"
```

---

## Task 4: Wire `SyncTransport` into `App`

**Files:**
- Modify: `src/app/mod.rs`

**Interfaces:**
- Consumes: `SyncTransport`, `NoopTransport`, `CollabOp` from Tasks 1–2
- Produces: `App::set_transport()`, `App::broadcast_op()`, `App::apply_incoming_ops()` — used by Task 5

- [ ] **Step 1: Add `transport` field to `App` struct in `src/app/mod.rs`**

Find the `App` struct definition. Add one field:

```rust
pub(crate) transport: Box<dyn crate::collab::SyncTransport>,
```

(Place it near the end of the struct, before or after `data_version`.)

- [ ] **Step 2: Initialize `transport` in `App::new()`**

In `App::new()`, where all fields are initialized, add:

```rust
transport: Box::new(crate::collab::NoopTransport),
```

- [ ] **Step 3: Add helper methods to `App`**

Find a good location in `src/app/mod.rs` (near the existing `on_data_mutated` area). Add:

```rust
pub fn set_transport(&mut self, t: Box<dyn crate::collab::SyncTransport>) {
    self.transport = t;
}

pub(super) fn broadcast_op(&self, op: crate::collab::CollabOp) {
    self.transport.broadcast(op);
}

pub(super) fn apply_incoming_ops(&mut self) {
    let ops = self.transport.recv_pending();
    if ops.is_empty() { return; }
    for op in ops {
        use crate::collab::CollabOp::*;
        match op {
            UpsertEvent(doc)      => { self.store.save_event(&doc); }
            DeleteEvent(id)       => { self.store.delete_event(id); }
            UpsertConnection(doc) => { self.store.save_connection(&doc); }
            DeleteConnection(id)  => { self.store.delete_connection(id); }
            UpsertTag(doc)        => { self.store.save_tag(&doc); }
            DeleteTag(id)         => { self.store.delete_tag(id); }
            UpsertSource(doc)     => { self.store.save_source(&doc); }
            DeleteSource(id)      => { self.store.delete_source(id); }
            UpsertConnType(doc)   => { self.store.save_conn_type(&doc); }
            DeleteConnType(id)    => { self.store.delete_conn_type(id); }
            UpsertView(doc)       => { self.store.save_saved_view(&doc); }
            DeleteView(id)        => { self.store.delete_saved_view(id); }
            Presence { .. }       => {} // ponytail: ignored until cursor rendering exists
        }
        self.data_version = self.data_version.wrapping_add(1);
    }
    self.reload_from_store();
}
```

- [ ] **Step 4: Find `reload_from_store` or equivalent**

Run:
```bash
grep -n "reload_from_store\|load_events\|self\.events =" src/app/mod.rs | head -20
```

If `reload_from_store` doesn't exist, find the block that does `self.events = self.store.load_events();` and extract it into a method, or call the existing re-load block inline in `apply_incoming_ops`.

The existing code at startup loads all collections from the store. Do the same in `apply_incoming_ops` after processing all ops:

```rust
self.events      = self.store.load_events();
self.connections = self.store.load_connections();
self.tags        = self.store.load_tags();
self.sources     = self.store.load_sources();
self.conn_types  = self.store.load_conn_types();
self.saved_views = self.store.load_saved_views();
```

- [ ] **Step 5: Call `apply_incoming_ops()` in the frame update loop**

In `App::update()` (the egui `eframe::App::update` impl), find the line that calls `self.poll_github(ctx)`. Add after it:

```rust
self.apply_incoming_ops();
```

- [ ] **Step 6: `cargo check`**

```bash
cargo check 2>&1 | head -30
```
Expected: no errors.

- [ ] **Step 7: `cargo test` — full suite**

```bash
cargo test 2>&1 | tail -20
```
Expected: all existing tests pass.

- [ ] **Step 8: Commit**

```bash
git add src/app/mod.rs
git commit -m "feat: wire SyncTransport into App — broadcast_op, apply_incoming_ops, set_transport"
```

---

## Task 5: Hook mutations + integration test

**Files:**
- Modify: `src/app/mod.rs` — add `broadcast_op` calls at mutation sites
- Modify: `src/app/mod.rs` — stamp `updated_at` on save

**Interfaces:**
- Consumes: all of Tasks 1–4

The key mutation sites in `App` are the places that call `self.store.save_event`, `self.store.save_connection`, etc. Each of those needs:
1. Set `doc.updated_at = Some(Utc::now())` before saving
2. Call `self.broadcast_op(CollabOp::UpsertEvent(doc.clone()))` after saving

- [ ] **Step 1: Find all event mutation sites**

```bash
grep -n "store\.save_event\|store\.delete_event\|store\.save_connection\|store\.delete_connection" src/app/mod.rs
```

Note every line number. There will be ~10–15 sites.

- [ ] **Step 2: Update each `save_event` call to stamp `updated_at` and broadcast**

For every `self.store.save_event(&ev)` pattern, change to:

```rust
ev.updated_at = Some(chrono::Utc::now());
self.store.save_event(&ev);
self.broadcast_op(crate::collab::CollabOp::UpsertEvent(ev.clone()));
```

(Some sites use `&doc` or `&self.events[idx]` — adapt accordingly. For `self.events[idx]`, do:
```rust
self.events[idx].updated_at = Some(chrono::Utc::now());
self.store.save_event(&self.events[idx]);
self.broadcast_op(crate::collab::CollabOp::UpsertEvent(self.events[idx].clone()));
```
)

- [ ] **Step 3: Update each `delete_event` call to broadcast**

For every `self.store.delete_event(id)`:

```rust
self.store.delete_event(id);
self.broadcast_op(crate::collab::CollabOp::DeleteEvent(id));
```

- [ ] **Step 4: Repeat for connection mutations**

Same pattern for `save_connection` / `delete_connection`.

- [ ] **Step 5: `cargo test` — full suite**

```bash
cargo test 2>&1 | tail -20
```
Expected: all pass.

- [ ] **Step 6: Write integration test — two clients converge**

Find the existing integration test file (likely `src/app/tests/scenarios.rs` or `src/app/tests/mod.rs`). Add a new test file `src/app/tests/collab.rs` (or add to existing):

```rust
#[cfg(test)]
mod collab_tests {
    use crate::collab::linked_transports;
    use crate::snapshot::ProjectSnapshot;
    use crate::store::MemoryStore;

    fn make_app(snap: ProjectSnapshot) -> crate::app::App {
        crate::app::App::from_snapshot(snap)
    }

    #[test]
    fn edit_on_client_a_appears_on_client_b() {
        let snap = ProjectSnapshot::default();
        let mut a = make_app(snap.clone());
        let mut b = make_app(snap);

        let (ta, tb) = linked_transports();
        a.set_transport(Box::new(ta));
        b.set_transport(Box::new(tb));

        // Client A adds an event
        let source_id = a.sources[0].id;
        a.add_event_named("Shared event", source_id);

        // Client B drains incoming ops
        b.apply_incoming_ops();

        let b_events = b.store.load_events();
        assert!(b_events.iter().any(|e| e.info.name == "Shared event"),
            "event added on A must appear on B after apply_incoming_ops");
    }

    #[test]
    fn concurrent_edits_converge_to_newer_version() {
        use chrono::Duration;

        let snap = ProjectSnapshot::default();
        let mut a = make_app(snap.clone());
        let mut b = make_app(snap);

        let (ta, tb) = linked_transports();
        a.set_transport(Box::new(ta));
        b.set_transport(Box::new(tb));

        // Both start with the same event
        let source_id = a.sources[0].id;
        a.add_event_named("original", source_id);
        b.apply_incoming_ops();

        let ev_id = a.events[0].info.id;

        // A renames it first (older)
        a.rename_event(ev_id, "A's name");

        // B renames it later (newer) — simulate by not draining A's op yet
        // then B edits and both drain
        b.rename_event(ev_id, "B's name");

        // Now both drain
        a.apply_incoming_ops(); // A gets B's rename
        b.apply_incoming_ops(); // B gets A's rename (but B's is newer)

        // B's name wins because it has a later updated_at
        assert_eq!(a.events.iter().find(|e| e.info.id == ev_id).unwrap().info.name, "B's name");
        assert_eq!(b.events.iter().find(|e| e.info.id == ev_id).unwrap().info.name, "B's name");
    }
}
```

`App::from_snapshot(ProjectSnapshot)` exists at `src/app/mod.rs:826` — use it directly.

Add helper methods:
```rust
// src/app/mod.rs
pub fn add_event_named(&mut self, name: &str, source_id: uuid::Uuid) {
    let mut ev = crate::model::EventDoc::new(name, source_id);
    ev.updated_at = Some(chrono::Utc::now());
    self.events.push(ev.clone());
    self.store.save_event(&ev);
    self.broadcast_op(crate::collab::CollabOp::UpsertEvent(ev));
    self.data_version = self.data_version.wrapping_add(1);
    self.on_data_mutated();
}

pub fn rename_event(&mut self, id: uuid::Uuid, new_name: &str) {
    if let Some(ev) = self.events.iter_mut().find(|e| e.info.id == id) {
        ev.info.name = new_name.into();
        ev.updated_at = Some(chrono::Utc::now());
        self.store.save_event(ev);
        self.broadcast_op(crate::collab::CollabOp::UpsertEvent(ev.clone()));
    }
    self.data_version = self.data_version.wrapping_add(1);
    self.on_data_mutated();
}
```

- [ ] **Step 7: Run integration tests**

```bash
cargo test collab_tests -- --nocapture
```
Expected: both tests pass.

- [ ] **Step 8: Run full suite**

```bash
cargo test 2>&1 | tail -20
```
Expected: all pass.

- [ ] **Step 9: Commit**

```bash
git add src/app/mod.rs src/app/tests/collab.rs
git commit -m "feat: broadcast CollabOps on mutations, integration tests for two-client convergence"
```

---

## Verification

End-to-end smoke test (no GitHub account needed):

```bash
cargo test collab -- --nocapture    # collab unit + integration tests
cargo test snapshot -- --nocapture  # merge LWW tests
cargo test                          # full suite, must stay green
```

Manual test with `LocalChannelTransport`:
- In a future CLI test harness or `main.rs` dev mode, create two App instances with `linked_transports()`, add events to one, call `apply_incoming_ops()` on the other, print both event lists.

---

## Out of Scope (add when ready)

| Feature | Where to start |
|---------|---------------|
| WebSocket transport | `src/collab.rs`: add `WsTransport` implementing `SyncTransport`; needs a JS bridge for WASM (`web_sys::WebSocket`) |
| Cursor/presence arrows on canvas | `src/app/canvas.rs`: render `Presence` ops stored in `App::peer_cursors: HashMap<String, Option<Uuid>>` |
| Tag/Source/ConnType LWW | Add `updated_at` to `TagDoc`, `SourceDoc`, `ConnectionTypeDoc` — same pattern as Task 3 |
