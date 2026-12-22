use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use uuid::Uuid;

use crate::model::EventDoc;

/// Kahn's topological sort over the before/after DAG, breaking ties by event time
/// (earliest first; no-time events after all timed ones, ordered by UUID for determinism).
/// Returns (ordered_ids, conflict_ids).
/// conflict_ids are events in cycles — cannot be placed on the timeline.
pub fn sort_events(events: &[EventDoc]) -> (Vec<Uuid>, HashSet<Uuid>) {
    let all_ids: HashSet<Uuid> = events.iter().map(|e| e.info.id).collect();
    // Pre-build time map to avoid O(n) scan per edge relaxation
    let time_map: HashMap<Uuid, Option<i64>> = events
        .iter()
        .map(|e| (e.info.id, e.time.map(|t| t.timestamp_millis())))
        .collect();

    // Sort key: (0, millis, uuid) for timed; (1, 0, uuid) for untimed → min-heap
    let key = |id: Uuid| -> (u8, i64, Uuid) {
        match time_map.get(&id).copied().flatten() {
            Some(ms) => (0, ms, id),
            None => (1, 0, id),
        }
    };

    let mut edges: HashSet<(Uuid, Uuid)> = HashSet::new();
    for e in events {
        for &bid in &e.before {
            if all_ids.contains(&bid) {
                edges.insert((e.info.id, bid));
            }
        }
        for &aid in &e.after {
            if all_ids.contains(&aid) {
                edges.insert((aid, e.info.id));
            }
        }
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

    let mut queue: BinaryHeap<Reverse<(u8, i64, Uuid)>> = in_deg
        .iter()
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

    let ordered_set: HashSet<Uuid> = ordered.iter().copied().collect();
    let conflicts: HashSet<Uuid> = all_ids.difference(&ordered_set).copied().collect();

    (ordered, conflicts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EventDoc, InfoPart};
    use chrono::DateTime;
    use std::collections::HashSet;

    fn ev(id: Uuid, before: &[Uuid], after: &[Uuid]) -> EventDoc {
        EventDoc {
            bonsai_key: 0,
            info: InfoPart {
                id,
                name: id.to_string(),
                tags: HashSet::new(),
                description: String::new(),
            },
            time: None,
            before: before.iter().copied().collect(),
            after: after.iter().copied().collect(),
            sources: HashSet::new(),
        }
    }

    #[test]
    fn linear_chain_ordered_correctly() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let c = Uuid::new_v4();
        let events = vec![ev(a, &[b], &[]), ev(b, &[c], &[a]), ev(c, &[], &[b])];
        let (order, conflicts) = sort_events(&events);
        assert!(conflicts.is_empty());
        let pa = order.iter().position(|&id| id == a).unwrap();
        let pb = order.iter().position(|&id| id == b).unwrap();
        let pc = order.iter().position(|&id| id == c).unwrap();
        assert!(pa < pb && pb < pc);
    }

    #[test]
    fn cycle_produces_conflict_ids() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let events = vec![ev(a, &[b], &[]), ev(b, &[a], &[])];
        let (order, conflicts) = sort_events(&events);
        assert!(order.is_empty());
        assert!(conflicts.contains(&a) && conflicts.contains(&b));
    }

    #[test]
    fn no_edges_no_conflicts() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let (order, conflicts) = sort_events(&[ev(a, &[], &[]), ev(b, &[], &[])]);
        assert_eq!(order.len(), 2);
        assert!(conflicts.is_empty());
    }

    #[test]
    fn timed_events_ordered_by_timestamp() {
        let early = Uuid::new_v4();
        let late = Uuid::new_v4();
        let mut e_early = ev(early, &[], &[]);
        let mut e_late = ev(late, &[], &[]);
        e_early.time = DateTime::from_timestamp(1000, 0);
        e_late.time = DateTime::from_timestamp(2000, 0);
        let (order, _) = sort_events(&[e_early, e_late]);
        assert_eq!(order[0], early);
        assert_eq!(order[1], late);
    }

    #[test]
    fn dangling_references_are_ignored() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let missing_before = Uuid::new_v4();
        let missing_after = Uuid::new_v4();
        let events = vec![
            ev(a, &[missing_before, b], &[missing_after]),
            ev(b, &[], &[]),
        ];
        let (order, conflicts) = sort_events(&events);
        assert!(conflicts.is_empty());
        assert_eq!(order.len(), 2);
        assert!(order.contains(&a) && order.contains(&b));
        assert!(!order.contains(&missing_before) && !order.contains(&missing_after));
        let pa = order.iter().position(|&id| id == a).unwrap();
        let pb = order.iter().position(|&id| id == b).unwrap();
        assert!(pa < pb);
    }

    #[test]
    fn diamond_dag_has_no_conflicts() {
        // a → b, a → c, b → d, c → d
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let c = Uuid::new_v4();
        let d = Uuid::new_v4();
        let events = vec![
            ev(a, &[b, c], &[]),
            ev(b, &[d], &[a]),
            ev(c, &[d], &[a]),
            ev(d, &[], &[b, c]),
        ];
        let (order, conflicts) = sort_events(&events);
        assert!(conflicts.is_empty());
        assert_eq!(order.len(), 4);
        let pa = order.iter().position(|&id| id == a).unwrap();
        let pd = order.iter().position(|&id| id == d).unwrap();
        assert!(pa < pd);
    }
}
