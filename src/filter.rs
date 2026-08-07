use regex::RegexBuilder;

use crate::model::{ConnectionDoc, EventDoc, FilterState, TagDoc};

/// Match text against a query that may be a POSIX/Perl-style regex.
/// Falls back to case-insensitive substring if the regex is invalid.
fn text_matches(text: &str, query: &str) -> bool {
    if query.is_empty() { return true; }
    RegexBuilder::new(query)
        .case_insensitive(true)
        .build()
        .map(|re| re.is_match(text))
        .unwrap_or_else(|_| text.to_lowercase().contains(&query.to_lowercase()))
}

/// Matches a tag's full path (e.g. "colors::red") against a query string.
///
/// Supported syntax:
///   "red"              — any tag whose last segment is "red"
///   "colors::red"      — exact full path
///   "colors::"         — any tag prefixed with "colors::"
///   "colors::(red|blue)" — colors::red or colors::blue
///   "red|blue"         — any tag whose last segment is red or blue
pub fn tag_matches(full_name: &str, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }

    if let Some((prefix, rest)) = query.split_once("::") {
        let expected = format!("{prefix}::");
        if !full_name.starts_with(&expected) {
            return false;
        }
        if rest.is_empty() {
            return true; // prefix-only match
        }
        let suffix = &full_name[expected.len()..];
        let inner =
            rest.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(rest);
        return inner.split('|').any(|alt| suffix == alt);
    }

    // No prefix: match last segment or full name against alternatives.
    let inner = query.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(query);
    let last_seg = full_name.rsplit("::").next().unwrap_or(full_name);
    inner.split('|').any(|alt| full_name == alt || last_seg == alt)
}

fn has_tag(mut tag_ids: impl Iterator<Item = uuid::Uuid>, all_tags: &[TagDoc], query: &str) -> bool {
    tag_ids.any(|tid| {
        all_tags
            .iter()
            .find(|t| t.id == tid)
            .map(|t| tag_matches(&t.full_name(all_tags), query))
            .unwrap_or(false)
    })
}

pub fn event_visible(e: &EventDoc, all_tags: &[TagDoc], f: &FilterState) -> bool {
    if !f.show_events {
        return false;
    }
    if !f.source_ids.is_empty() && e.sources.is_disjoint(&f.source_ids) {
        return false;
    }
    if !text_matches(&e.info.name, &f.name_query) { return false; }
    if !text_matches(&e.info.description, &f.desc_query) { return false; }
    if !f.tag_query.is_empty() && !has_tag(e.info.tags.iter().copied(), all_tags, &f.tag_query)
    {
        return false;
    }
    true
}

pub fn connection_visible(c: &ConnectionDoc, all_tags: &[TagDoc], f: &FilterState) -> bool {
    if !f.show_connections {
        return false;
    }
    if !text_matches(&c.info.name, &f.name_query) { return false; }
    if !text_matches(&c.info.description, &f.desc_query) { return false; }
    if !f.tag_query.is_empty() && !has_tag(c.info.tags.iter().copied(), all_tags, &f.tag_query)
    {
        return false;
    }
    true
}
