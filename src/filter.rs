use regex::RegexBuilder;
use uuid::Uuid;

use crate::model::{ConnectionDoc, EventDoc, FilterState, InfoPart, TagDoc};

/// Regex match, case-insensitive. Caches compiled regexes to avoid recompiling per event.
/// Invalid regexes fall back to a literal (escaped) case-insensitive match.
fn text_matches(text: &str, query: &str) -> bool {
    use std::cell::RefCell;
    if query.is_empty() {
        return true;
    }
    thread_local! {
        static CACHE: RefCell<std::collections::HashMap<String, regex::Regex>> =
            RefCell::new(std::collections::HashMap::new());
    }
    CACHE.with(|c| {
        let mut map = c.borrow_mut();
        if map.len() > 32 {
            map.clear();
        }
        let re = map.entry(query.to_string()).or_insert_with(|| {
            RegexBuilder::new(query)
                .case_insensitive(true)
                .build()
                .unwrap_or_else(|_| {
                    RegexBuilder::new(&regex::escape(query))
                        .case_insensitive(true)
                        .build()
                        .expect("escaped literal is always a valid regex")
                })
        });
        re.is_match(text)
    })
}

/// Space-joined full names of all tags on an item, e.g. "A::B A::C".
fn build_tag_string(
    tag_ids: impl Iterator<Item = Uuid>,
    by_id: &std::collections::HashMap<Uuid, &TagDoc>,
) -> String {
    tag_ids
        .filter_map(|tid| by_id.get(&tid))
        .map(|t| t.full_name_with(by_id))
        .collect::<Vec<_>>()
        .join(" ")
}

fn info_visible(
    info: &InfoPart,
    by_id: &std::collections::HashMap<Uuid, &TagDoc>,
    f: &FilterState,
) -> bool {
    if !text_matches(&info.name, &f.name_query) {
        return false;
    }
    if !text_matches(&info.description, &f.desc_query) {
        return false;
    }
    if !f.tag_query.is_empty() {
        let s = build_tag_string(info.tags.iter().copied(), by_id);
        if !text_matches(&s, &f.tag_query) {
            return false;
        }
    }
    true
}

pub fn event_visible(
    e: &EventDoc,
    by_id: &std::collections::HashMap<Uuid, &TagDoc>,
    f: &FilterState,
) -> bool {
    if !f.show_events {
        return false;
    }
    if !f.source_ids.is_empty() && e.sources.is_disjoint(&f.source_ids) {
        return false;
    }
    info_visible(&e.info, by_id, f)
}

pub fn connection_visible(
    c: &ConnectionDoc,
    by_id: &std::collections::HashMap<Uuid, &TagDoc>,
    f: &FilterState,
) -> bool {
    if !f.show_connections {
        return false;
    }
    info_visible(&c.info, by_id, f)
}

/// Build a tag id→doc index from a slice — build once per cache rebuild, not per event.
pub fn tag_by_id(tags: &[TagDoc]) -> std::collections::HashMap<Uuid, &TagDoc> {
    tags.iter().map(|t| (t.id, t)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::InfoPart;
    use std::collections::HashSet;

    fn tag(id: Uuid, name: &str, prefix: Vec<Uuid>) -> TagDoc {
        TagDoc {
            id,
            name: name.to_string(),
            prefix,
            order: 0,
            bg_color: None,
            text_color: None,
        }
    }

    fn ev_with_tags(tags: HashSet<Uuid>) -> EventDoc {
        EventDoc {
            bonsai_key: 0,
            info: InfoPart {
                id: Uuid::new_v4(),
                name: String::new(),
                tags,
                description: String::new(),
            },
            time: None,
            before: HashSet::new(),
            after: HashSet::new(),
            sources: HashSet::new(),
        }
    }

    fn tf(tag_query: &str) -> FilterState {
        FilterState {
            tag_query: tag_query.to_string(),
            show_events: true,
            show_connections: true,
            ..Default::default()
        }
    }

    // Tag tree: A (root), A::B, A::C
    fn abc() -> (Uuid, Uuid, Uuid, Vec<TagDoc>) {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let c = Uuid::new_v4();
        (
            a,
            b,
            c,
            vec![
                tag(a, "A", vec![]),
                tag(b, "B", vec![a]),
                tag(c, "C", vec![a]),
            ],
        )
    }

    fn bmap(tags: &[TagDoc]) -> std::collections::HashMap<Uuid, &TagDoc> {
        tags.iter().map(|t| (t.id, t)).collect()
    }
    fn empty_map() -> std::collections::HashMap<Uuid, &'static TagDoc> {
        std::collections::HashMap::new()
    }

    #[test]
    fn event_with_ab_and_ac_matches_various_queries() {
        let (_, b, c, tags) = abc();
        let e = ev_with_tags(HashSet::from([b, c]));
        let m = bmap(&tags);

        let should_match = ["A", "A::", "A::B", "A::C", "A::[BC]", "A::(B|C)", "A::(.*)"];
        for q in &should_match {
            assert!(event_visible(&e, &m, &tf(q)), "expected match for {q:?}");
        }

        let should_miss = ["A::D", "^X$", "Z::B", "B::A"];
        for q in &should_miss {
            assert!(
                !event_visible(&e, &m, &tf(q)),
                "expected no match for {q:?}"
            );
        }
    }

    #[test]
    fn bare_parent_name_matches_child_tag() {
        let (_, b, _, tags) = abc();
        let m = bmap(&tags);
        let e = ev_with_tags(HashSet::from([b]));
        assert!(event_visible(&e, &m, &tf("A")));
        assert!(event_visible(&e, &m, &tf("A::")));
        assert!(!event_visible(&e, &m, &tf("A::C")));
    }

    #[test]
    fn empty_tag_query_matches_all() {
        let (_, b, _, tags) = abc();
        let e = ev_with_tags(HashSet::from([b]));
        assert!(event_visible(&e, &bmap(&tags), &tf("")));
    }

    #[test]
    fn no_tags_does_not_match_nonempty_query() {
        let e = ev_with_tags(HashSet::new());
        assert!(!event_visible(&e, &empty_map(), &tf("A")));
    }

    #[test]
    fn name_regex_case_insensitive() {
        let mut e = ev_with_tags(HashSet::new());
        e.info.name = "Battle of Hastings".to_string();
        let nf = |q: &str| FilterState {
            name_query: q.to_string(),
            show_events: true,
            show_connections: true,
            ..Default::default()
        };
        let m = empty_map();
        assert!(event_visible(&e, &m, &nf("hast")));
        assert!(event_visible(&e, &m, &nf("(Battle|War)")));
        assert!(event_visible(&e, &m, &nf("^Battle")));
        assert!(!event_visible(&e, &m, &nf("^War")));
    }

    #[test]
    fn invalid_regex_falls_back_to_literal_case_insensitive() {
        let mut e = ev_with_tags(HashSet::new());
        e.info.name = "a[b] battle".to_string();
        let nf = |q: &str| FilterState {
            name_query: q.to_string(),
            show_events: true,
            show_connections: true,
            ..Default::default()
        };
        let m = empty_map();
        assert!(event_visible(&e, &m, &nf("[")));
        assert!(event_visible(&e, &m, &nf("A[B")));
        assert!(!event_visible(&e, &m, &nf("[c")));
    }

    #[test]
    fn description_regex_case_insensitive() {
        let mut e = ev_with_tags(HashSet::new());
        e.info.description = "Samsung Galaxy S24\nBattery: 5000 mAh".to_string();
        let df = |q: &str| FilterState {
            desc_query: q.to_string(),
            show_events: true,
            show_connections: true,
            ..Default::default()
        };
        let m = empty_map();
        assert!(event_visible(&e, &m, &df("galaxy")));
        assert!(event_visible(&e, &m, &df(r"S\d{2}")));
        assert!(!event_visible(&e, &m, &df("Pixel")));
    }

    #[test]
    fn build_tag_string_joins_with_space() {
        let (_, b, c, tags) = abc();
        let m = bmap(&tags);
        let s = build_tag_string([b, c].into_iter(), &m);
        assert!(s.contains("A::B"));
        assert!(s.contains("A::C"));
        assert!(s.contains(' '));
    }

    #[test]
    fn build_tag_string_ignores_unknown_tag_ids() {
        let (_, b, _, tags) = abc();
        let m = bmap(&tags);
        let s = build_tag_string([b, Uuid::new_v4()].into_iter(), &m);
        assert_eq!(s, "A::B");
    }

    #[test]
    fn tag_full_name_resolves_nested_prefix() {
        let (_, b, c, tags) = abc();
        let root = tags.iter().find(|t| t.id == b).unwrap();
        assert_eq!(root.full_name(&tags), "A::B");
        let leaf = tags.iter().find(|t| t.id == c).unwrap();
        assert_eq!(leaf.full_name(&tags), "A::C");
        let by_id: std::collections::HashMap<Uuid, &TagDoc> =
            tags.iter().map(|t| (t.id, t)).collect();
        assert_eq!(leaf.full_name_with(&by_id), "A::C");
    }

    // ── connection_visible ────────────────────────────────────────────────────

    fn conn(name: &str, tags: HashSet<Uuid>) -> ConnectionDoc {
        ConnectionDoc {
            info: InfoPart {
                id: Uuid::new_v4(),
                name: name.to_string(),
                tags,
                description: String::new(),
            },
            connection_type: Uuid::new_v4(),
            events: HashSet::new(),
        }
    }

    fn cf(name_query: &str) -> FilterState {
        FilterState {
            name_query: name_query.to_string(),
            show_connections: true,
            show_events: true,
            ..Default::default()
        }
    }

    #[test]
    fn connection_hidden_when_show_connections_false() {
        let c = conn("link", HashSet::new());
        let f = FilterState {
            show_connections: false,
            show_events: true,
            ..Default::default()
        };
        assert!(!connection_visible(&c, &empty_map(), &f));
    }

    #[test]
    fn connection_name_filter_works() {
        let c = conn("Battle link", HashSet::new());
        let m = empty_map();
        assert!(connection_visible(&c, &m, &cf("Battle")));
        assert!(connection_visible(&c, &m, &cf("(?i)battle")));
        assert!(!connection_visible(&c, &m, &cf("Treaty")));
    }

    #[test]
    fn connection_tag_filter_matches() {
        let (_, b, _, tags) = abc();
        let m = bmap(&tags);
        let c = conn("x", HashSet::from([b]));
        assert!(connection_visible(
            &c,
            &m,
            &FilterState {
                tag_query: "A::B".to_string(),
                show_connections: true,
                show_events: true,
                ..Default::default()
            }
        ));
        assert!(!connection_visible(
            &c,
            &m,
            &FilterState {
                tag_query: "A::C".to_string(),
                show_connections: true,
                show_events: true,
                ..Default::default()
            }
        ));
    }

    #[test]
    fn connection_empty_query_always_visible() {
        let c = conn("anything", HashSet::new());
        assert!(connection_visible(
            &c,
            &empty_map(),
            &FilterState {
                show_connections: true,
                show_events: true,
                ..Default::default()
            }
        ));
    }
}
