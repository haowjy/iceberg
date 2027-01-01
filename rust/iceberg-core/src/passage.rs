//! Author-side passage lookup: the records on a passage (`FILE.md` or `FILE.md:LINE`), and those one step away.
use super::*;
use crate::dsl::{scan_markdown, Passage, SourceLocation};
use crate::prose::{line_at_byte, paragraphs_with_ranges, scan_reader_lines};
use crate::schema::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassageRecord {
    pub id: String,
    pub kind: String,
    pub rendered: String,
    pub at: Option<SourceLocation>,
    pub defined_at: Option<SourceLocation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedRecord {
    pub id: String,
    pub kind: String,
    pub rendered: String,
    pub via: Vec<String>,
    pub at: Option<SourceLocation>,
    pub has_passage: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassageReport {
    pub file: String,
    pub line: Option<usize>,
    pub paragraph: Option<String>,
    pub preview: Option<String>,
    pub records: Vec<PassageRecord>,
    pub connected: Vec<ConnectedRecord>,
    pub total_records: usize,
    pub total_connected: usize,
    pub truncated: bool,
    pub omitted: usize,
}

fn preview(text: &str) -> String {
    match text.char_indices().nth(80) {
        Some(_) => text.chars().take(79).chain(['…']).collect(),
        None => text.into(),
    }
}

/// Where a record's own passage sits (`file:line`), or else where the record was declared.
/// The boolean is true when the location is a Markdown passage rather than a `.ikb` declaration.
pub fn passage_location_of(
    rec: &Record,
    locations: &BTreeMap<String, SourceLocation>,
    passages: &BTreeMap<String, Passage>,
    source_texts: &Strings,
) -> (Option<SourceLocation>, bool) {
    if let Some(p) = passages.get(&rec.id) {
        return (
            Some(SourceLocation {
                file: p.file.clone(),
                line: p.line,
            }),
            true,
        );
    }
    if let Some(span) = rec.spans.first() {
        if let Some(text) = span.text(source_texts) {
            if let Some(range) = span.find_in(text) {
                return (
                    Some(SourceLocation {
                        file: span.doc_id.clone(),
                        line: line_at_byte(text, range.start),
                    }),
                    true,
                );
            }
        }
    }
    (locations.get(&rec.id).cloned(), false)
}

/// Every `(field, target_id)` reference carried directly on a record (excluding edge `src`/`dst`).
fn record_refs(r: &Record) -> Vec<(&'static str, &str)> {
    let mut refs = Vec::new();
    if let Some(id) = r.supersedes.as_deref() {
        refs.push(("supersedes", id));
    }
    if let Some(id) = r.frame_id.as_deref() {
        refs.push(("frame_id", id));
    }
    match &r.body {
        Body::Place(p) => {
            if let Some(id) = p.parent_place_id.as_deref() {
                refs.push(("parent_place_id", id));
            }
        }
        Body::Event(e) => {
            if let Some(id) = e.location_id.as_deref() {
                refs.push(("location_id", id));
            }
            for id in &e.actors {
                refs.push(("actors", id));
            }
            for id in &e.participants {
                refs.push(("participants", id));
            }
            for id in &e.observers {
                refs.push(("observers", id));
            }
            for id in &e.kills {
                refs.push(("kills", id));
            }
            for id in &e.posthumous_actors {
                refs.push(("posthumous_actors", id));
            }
            for id in &e.mentions {
                refs.push(("mentions", id));
            }
            if let Some(id) = e.referenced_event_id.as_deref() {
                refs.push(("referenced_event_id", id));
            }
        }
        Body::Thread(t) => {
            if let Some(id) = t.parent_id.as_deref() {
                refs.push(("parent_id", id));
            }
            if let Some(id) = t.setup_event_id.as_deref() {
                refs.push(("setup_event_id", id));
            }
            if let Some(id) = t.payoff_event_id.as_deref() {
                refs.push(("payoff_event_id", id));
            }
            for id in &t.closed_by {
                refs.push(("closed_by", id));
            }
            if let Some(stakes) = &t.stakes {
                for id in &stakes.at_risk {
                    refs.push(("stakes.at_risk", id));
                }
                for id in &stakes.for_char {
                    refs.push(("stakes.for_char", id));
                }
            }
        }
        Body::Group(g) => {
            if let Some(id) = g.leader_id.as_deref() {
                refs.push(("leader_id", id));
            }
            if let Some(id) = g.home_place_id.as_deref() {
                refs.push(("home_place_id", id));
            }
        }
        Body::Constraint(c) => {
            if let Some(id) = c.enforced_by.as_deref() {
                refs.push(("enforced_by", id));
            }
        }
        Body::Part(p) => {
            if let Some(id) = p.parent_id.as_deref() {
                refs.push(("parent_id", id));
            }
        }
        Body::Delivery(d) => {
            refs.push(("recipient_id", &d.recipient_id));
            if let Some(id) = d.event_id.as_deref() {
                refs.push(("event_id", id));
            }
            if let Some(id) = d.fact_id.as_deref() {
                refs.push(("fact_id", id));
            }
            for id in &d.addressed_to {
                refs.push(("addressed_to", id));
            }
        }
        Body::Belief(b) => {
            refs.push(("holder", &b.holder));
            refs.push(("target", &b.target));
            if let Some(id) = b.origin_event_id.as_deref() {
                refs.push(("origin_event_id", id));
            }
            if let Some(id) = b.source_event.as_deref() {
                refs.push(("source_event", id));
            }
            if let Some(id) = b.delivery_id.as_deref() {
                refs.push(("delivery_id", id));
            }
        }
        Body::Reader(x) => {
            refs.push(("target", &x.target));
            if let Some(id) = x.narrator_id.as_deref() {
                refs.push(("narrator_id", id));
            }
        }
        Body::Signal(s) => {
            if let Some(id) = s.target.as_deref() {
                refs.push(("target", id));
            }
        }
        Body::Char(_) | Body::Object(_) | Body::Fact(_) | Body::Edge(_) => {}
    }
    refs
}

/// Author-side query for the records on `file` (or `file:line`), and the records one step away.
#[allow(clippy::too_many_arguments)]
pub fn query_passage(
    maps: &RawKbMaps,
    locations: &BTreeMap<String, SourceLocation>,
    passages: &BTreeMap<String, Passage>,
    source_texts: &Strings,
    file: &str,
    line: Option<usize>,
    detail: Detail,
    limit: usize,
) -> Result<PassageReport, ProjectionError> {
    check_limit(limit)?;
    let q = QueryContext {
        include_tentative: true,
        ..Default::default()
    };
    let snap = snapshot(maps, &q)?;

    let mut paragraph_label = None;
    let mut paragraph_preview = None;
    let mut effective_line = line;
    let mut on_passage_ids: BTreeSet<String> = BTreeSet::new();

    if let Some(target_line) = line {
        let text = source_texts
            .get(file)
            .ok_or_else(|| ProjectionError::Invalid(format!("No text available for {file}")))?;
        let total_lines = text.split_inclusive('\n').count();
        if target_line == 0 || target_line > total_lines {
            return Err(ProjectionError::Invalid(format!(
                "{file} has {total_lines} line(s); line {target_line} is out of range"
            )));
        }
        let paras = paragraphs_with_ranges(text);
        let direct = paras
            .iter()
            .find(|(p, _)| p.line <= target_line && target_line <= p.end_line);
        let target_para = if let Some(found) = direct {
            Some(found)
        } else {
            let scan = scan_markdown(file, text);
            if let Some(block) = scan
                .hidden_blocks
                .iter()
                .find(|b| b.open_line <= target_line && target_line <= b.close_line)
            {
                if let Some(att) = &block.attached {
                    paras.iter().find(|(p, _)| p.line == att.line)
                } else {
                    // Unattached hidden block: return the records declared inside this block.
                    for r in snap.records.values() {
                        if let Some(loc) = locations.get(&r.id) {
                            if loc.file == file
                                && loc.line >= block.open_line
                                && loc.line <= block.close_line
                            {
                                on_passage_ids.insert(r.id.clone());
                            }
                        }
                    }
                    None
                }
            } else {
                // If target_line is a plain comment right above a paragraph, resolve to that paragraph.
                let scanned = scan_reader_lines(text);
                if scanned
                    .get(target_line - 1)
                    .is_some_and(|r| r.visible.trim().is_empty() && r.had_comment)
                {
                    let next_prose = scanned
                        .iter()
                        .skip(target_line)
                        .take_while(|r| !r.visible.trim().is_empty() || r.had_comment)
                        .find(|r| !r.visible.trim().is_empty())
                        .map(|r| r.line);
                    next_prose
                        .and_then(|l| paras.iter().find(|(p, _)| p.line <= l && l <= p.end_line))
                } else {
                    None
                }
            }
        };

        if let Some((para, range)) = target_para {
            effective_line = Some(para.line);
            paragraph_label = Some(para.label.clone());
            paragraph_preview = Some(preview(&para.text));
            for r in snap.records.values() {
                if passages
                    .get(&r.id)
                    .is_some_and(|p| p.file == file && p.line == para.line)
                {
                    on_passage_ids.insert(r.id.clone());
                    continue;
                }
                let span_hits = r.spans.iter().any(|s| {
                    s.doc_id == file
                        && (s
                            .find_in(text)
                            .is_some_and(|at| at.start < range.end && at.end > range.start)
                            || s.quote
                                .as_deref()
                                .filter(|q| !q.is_empty())
                                .is_some_and(|q| para.text.contains(q)))
                });
                if span_hits {
                    on_passage_ids.insert(r.id.clone());
                }
            }
        }
    } else {
        for r in snap.records.values() {
            let in_file = locations.get(&r.id).is_some_and(|l| l.file == file)
                || passages.get(&r.id).is_some_and(|p| p.file == file)
                || r.spans.iter().any(|s| s.doc_id == file);
            if in_file {
                on_passage_ids.insert(r.id.clone());
            }
        }
    }

    let mut on_passage: Vec<PassageRecord> = on_passage_ids
        .iter()
        .filter_map(|id| snap.get(id))
        .map(|r| {
            let (at, _) = passage_location_of(r, locations, passages, source_texts);
            PassageRecord {
                id: r.id.clone(),
                kind: r.kind().into(),
                rendered: render_record(r, detail, false),
                at,
                defined_at: locations.get(&r.id).cloned(),
            }
        })
        .collect();
    on_passage.sort_by(|a, b| {
        let a_key = (
            a.at.as_ref().map(|l| l.line).unwrap_or(usize::MAX),
            a.defined_at.as_ref().map(|l| l.line).unwrap_or(usize::MAX),
            a.id.as_str(),
        );
        let b_key = (
            b.at.as_ref().map(|l| l.line).unwrap_or(usize::MAX),
            b.defined_at.as_ref().map(|l| l.line).unwrap_or(usize::MAX),
            b.id.as_str(),
        );
        a_key.cmp(&b_key)
    });

    // Collect every record one step away from `on_passage_ids`.
    let mut neighbor_via: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut link = |neighbor: &str, via: String| {
        if !on_passage_ids.contains(neighbor) && snap.get(neighbor).is_some() {
            neighbor_via
                .entry(neighbor.to_string())
                .or_default()
                .insert(via);
        }
    };

    for (r, e) in snap.edges() {
        let edge_label = format!("{} -{}-> {}", e.src, word(&e.rel), e.dst);
        if on_passage_ids.contains(&r.id) {
            link(&e.src, edge_label.clone());
            link(&e.dst, edge_label.clone());
            if let Some(w) = e.waiver() {
                link(w, format!("{}.waiver_ref -> {w}", r.id));
            }
        } else {
            if on_passage_ids.contains(&e.src) {
                link(&e.dst, edge_label.clone());
            }
            if on_passage_ids.contains(&e.dst) {
                link(&e.src, edge_label.clone());
            }
            if let Some(w) = e.waiver() {
                if on_passage_ids.contains(w) {
                    link(&e.src, format!("{edge_label} (waiver_ref: {w})"));
                }
            }
        }
    }

    for r in snap.records.values() {
        for (field, target) in record_refs(r) {
            let via = format!("{}.{field} -> {target}", r.id);
            if on_passage_ids.contains(&r.id) {
                link(target, via.clone());
            }
            if on_passage_ids.contains(target) {
                link(&r.id, via);
            }
        }
    }

    let is_static_entity = |r: &Record| {
        matches!(
            r.body,
            Body::Char(_) | Body::Place(_) | Body::Object(_) | Body::Group(_)
        )
    };
    let mut connected: Vec<(bool, bool, ConnectedRecord)> = neighbor_via
        .into_iter()
        .filter_map(|(id, via)| {
            let r = snap.get(&id)?;
            let (at, has_passage) = passage_location_of(r, locations, passages, source_texts);
            Some((
                !has_passage,
                !has_passage && is_static_entity(r),
                ConnectedRecord {
                    id,
                    kind: r.kind().into(),
                    rendered: render_record(r, detail, false),
                    via: via.into_iter().collect(),
                    at,
                    has_passage,
                },
            ))
        })
        .collect();
    connected.sort_by(|a, b| {
        let a_loc = (
            a.0,
            a.1,
            a.2.at.as_ref().map(|l| l.file.as_str()).unwrap_or(""),
            a.2.at.as_ref().map(|l| l.line).unwrap_or(usize::MAX),
            a.2.id.as_str(),
        );
        let b_loc = (
            b.0,
            b.1,
            b.2.at.as_ref().map(|l| l.file.as_str()).unwrap_or(""),
            b.2.at.as_ref().map(|l| l.line).unwrap_or(usize::MAX),
            b.2.id.as_str(),
        );
        a_loc.cmp(&b_loc)
    });

    let total_records = on_passage.len();
    let total_connected = connected.len();
    let records: Vec<_> = on_passage.into_iter().take(limit).collect();
    let remaining = limit.saturating_sub(records.len());
    let connected: Vec<_> = connected
        .into_iter()
        .take(remaining)
        .map(|(_, _, c)| c)
        .collect();
    let omitted = (total_records + total_connected).saturating_sub(records.len() + connected.len());

    Ok(PassageReport {
        file: file.into(),
        line: effective_line,
        paragraph: paragraph_label,
        preview: paragraph_preview,
        records,
        connected,
        total_records,
        total_connected,
        truncated: omitted > 0,
        omitted,
    })
}
