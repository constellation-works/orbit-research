//! Listings of a corpus: bounded pages for programs and agents, whole ones for people.

use orbit_research_common::Record;
use serde_json::{Value, json};

use super::request::{List, WorkLinks};
use crate::{Application, Error, Result};

/// Entries on a page when the caller names no limit.
const DEFAULT_LIMIT: usize = 50;

/// A page ends before the entry that would take it past this many bytes of JSON.
/// Titles, tags and task scopes have no length limit, so the entry count alone
/// bounds nothing.
const PAGE_BYTES: usize = 64 * 1024;

/// How much of a listing one answer holds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Extent {
    /// Newest first, up to the limits; `next` leads to the rest.
    Page,
    /// Everything the filters select, in its stored order.
    Whole,
}

/// The records the filters select, each without its body.
pub(super) fn records(app: &Application, input: &List, extent: Extent) -> Result<Value> {
    let snapshot = app.corpus.snapshot()?;
    let mut records = snapshot.records;
    records.retain(|record| {
        let kind = input
            .kind
            .as_ref()
            .is_none_or(|kind| record.kind == kind.as_str());
        let status = input
            .status
            .as_ref()
            .is_none_or(|status| record.metadata["status"].as_str() == Some(status.as_str()));
        let tag = input.tag.as_ref().is_none_or(|tag| {
            let tags = record.metadata["tags"].as_array();
            tags.is_some_and(|tags| tags.iter().any(|own| own == tag.as_str()))
        });
        kind && status && tag
    });
    let total = records.len();
    if extent == Extent::Page {
        records.sort_by_cached_key(|record| std::cmp::Reverse(record_cursor(record)));
        if let Some(after) = &input.after {
            records.retain(|record| record_cursor(record) < *after);
        }
    }
    let entries = records
        .iter()
        .map(|record| (record_cursor(record), summary(record)));
    let (entries, next) = take(entries, extent, input.limit);
    Ok(json!({
        "revision": snapshot.revision,
        "total": total,
        "records": entries,
        "next": next,
    }))
}

/// The recorded links the filter selects.
pub(super) fn work_links(app: &Application, input: &WorkLinks, extent: Extent) -> Result<Value> {
    let mut links = app.corpus.work_links()?;
    if let Some(research_id) = &input.research_id {
        links.retain(|link| link.research_id == *research_id);
    }
    let total = links.len();
    if extent == Extent::Page {
        links.reverse();
        if let Some(after) = &input.after {
            let last = links
                .iter()
                .position(|link| link.request_key == *after)
                .ok_or_else(|| {
                    Error::InvalidInput(format!(
                        "No link in this listing has the request key {after:?}; start again without `after`"
                    ))
                })?;
            links.drain(..=last);
        }
    }
    let entries = links
        .iter()
        .map(|link| (link.request_key.clone(), json!(link)));
    let (entries, next) = take(entries, extent, input.limit);
    Ok(json!({"total": total, "links": entries, "next": next}))
}

/// Where a record stands in a newest-first listing: a page goes on below it even
/// when the record itself has changed or gone since.
fn record_cursor(record: &Record) -> String {
    let updated = record.metadata["updated"].as_str().unwrap_or_default();
    format!("{updated}:{}", record.id)
}

/// What a list says about a record; `show` has the rest. Assessments and lineage
/// stay out because they grow with the record's history.
fn summary(record: &Record) -> Value {
    let field = |name: &str| &record.metadata[name];
    json!({
        "id": record.id,
        "kind": record.kind,
        "path": record.path,
        "git_blob": record.git_blob,
        "metadata": {
            "title": field("title"),
            "status": field("status"),
            "tags": field("tags"),
            "created": field("created"),
            "updated": field("updated"),
        },
    })
}

/// The entries that fit `extent`, and the cursor of the last one when more follow.
/// A page holds at least one entry, so a reader always gets on.
fn take(
    entries: impl Iterator<Item = (String, Value)>,
    extent: Extent,
    limit: Option<usize>,
) -> (Vec<Value>, Option<String>) {
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    let mut taken = Vec::new();
    let mut last = None;
    let mut bytes = 0;
    for (cursor, entry) in entries {
        bytes += entry.to_string().len();
        let full = taken.len() >= limit || bytes > PAGE_BYTES;
        if extent == Extent::Page && full && !taken.is_empty() {
            return (taken, last);
        }
        taken.push(entry);
        last = Some(cursor);
    }
    (taken, None)
}
