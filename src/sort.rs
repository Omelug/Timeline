use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use uuid::Uuid;

use crate::model::EventDoc;

/// Kahn's topological sort over the before/after DAG, breaking ties by event time
/// (earliest first; no-time events after all timed ones, ordered by UUID for determinism).
/// Returns (ordered_ids, conflict_ids).
/// conflict_ids are events in cycles — cannot be placed on the timeline.
pub fn sort_events(events: &[EventDoc]) -> (Vec<Uuid>, HashSet<Uuid>) {
    // Pre-build time map to avoid O(n) scan per edge relaxation
    let time_map: HashMap<Uuid, Option<i64>> = events.iter()
        .map(|e| (e.info.id, e.time.map(|t| t.timestamp_millis())))
        .collect();

    // Sort key: (0, millis, uuid) for timed; (1, 0, uuid) for untimed → min-heap
    let key = |id: Uuid| -> (u8, i64, Uuid) {
        match time_map.get(&id).copied().flatten() {
            Some(ms) => (0, ms, id),
            None     => (1,  0, id),
        }
    };

    let mut edges: HashSet<(Uuid, Uuid)> = HashSet::new();
    for e in events {
        for &bid in &e.before { edges.insert((e.info.id, bid)); }
        for &aid in &e.after  { edges.insert((aid, e.info.id)); }
    }

    let mut adj: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    let mut in_deg: HashMap<Uuid, usize> = HashMap::new();
    for e in events {
        adj.entry(e.info.id).or_default();
        in_deg.entry(e.info.id).or_insert(0);
    }
    for (from, to) in &edges {
        adj.entry(*from).or_default().push(*to);
        *in_deg.entry(*to).or_insert(0) += 1;
    }

    let mut queue: BinaryHeap<Reverse<(u8, i64, Uuid)>> = in_deg.iter()
        .filter(|(_, d)| **d == 0)
        .map(|(id, _)| Reverse(key(*id)))
        .collect();

    let mut ordered = Vec::new();
    while let Some(Reverse(k)) = queue.pop() {
        let id = k.2;
        ordered.push(id);
        for next in adj.remove(&id).unwrap_or_default() {
            let d = in_deg.get_mut(&next).unwrap();
            *d -= 1;
            if *d == 0 {
                queue.push(Reverse(key(next)));
            }
        }
    }

    let all_ids: HashSet<Uuid> = events.iter().map(|e| e.info.id).collect();
    let ordered_set: HashSet<Uuid> = ordered.iter().copied().collect();
    let conflicts: HashSet<Uuid> = all_ids.difference(&ordered_set).copied().collect();

    (ordered, conflicts)
}
