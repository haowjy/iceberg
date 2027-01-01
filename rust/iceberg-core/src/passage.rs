//! Author-side passage lookup: the records on a passage (`FILE.md` or `FILE.md:LINE`), and those one step away.
use super::*;
use crate::dsl::{is_id_field, Passage, SourceLocation};
use crate::prose::{parse_markdown, resolve_span_location, ParsedMarkdown};
use crate::schema::*;
use serde_json::Value;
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

/// Lazily parse and cache Markdown files from `source_texts` so each file is parsed at most once.
fn parse_docs<'a>(
    source_texts: &'a Strings,
    cache: &mut BTreeMap<String, ParsedMarkdown>,
    doc_id: &str,
) -> Option<&'a str> {
    let text = source_texts.get(doc_id)?.as_str();
    if !cache.contains_key(doc_id) {
        cache.insert(doc_id.to_string(), parse_markdown(text));
    }
    Some(text)
}

/// Resolve a record's passage location (`file:line`) using the single `ParsedMarkdown` + `resolve_span` rule,
/// falling back to its declaration location when it is not attached to a Markdown passage.
/// The boolean is true when the location is a live Markdown passage rather than a `.ikb` declaration.
pub fn passage_location_with_docs(
    rec: &Record,
    locations: &BTreeMap<String, SourceLocation>,
    passages: &BTreeMap<String, Passage>,
    docs: &BTreeMap<String, ParsedMarkdown>,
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
        if let Some(doc) = docs.get(&span.doc_id) {
            if let Some(resolved) = resolve_span_location(doc, span) {
                return (
                    Some(SourceLocation {
                        file: span.doc_id.clone(),
                        line: resolved.line,
                    }),
                    true,
                );
            }
        }
    }
    (locations.get(&rec.id).cloned(), false)
}

/// Walk a record's JSON with the single `ID_FIELDS` list to extract every `(field_path, target_id)` link.
fn collect_json_refs(
    value: &Value,
    prefix: &str,
    skip_edge_ends: bool,
    out: &mut Vec<(String, String)>,
) {
    let Some(obj) = value.as_object() else { return };
    for (k, v) in obj {
        if k == "id" || (skip_edge_ends && matches!(k.as_str(), "src" | "dst")) {
            continue;
        }
        let path = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        if is_id_field(k) {
            match v {
                Value::String(s) if !s.is_empty() => out.push((path, s.clone())),
                Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str().filter(|s| !s.is_empty()) {
                            out.push((path.clone(), s.to_string()));
                        }
                    }
                }
                _ => {}
            }
        } else if v.is_object() {
            collect_json_refs(v, &path, false, out);
        }
    }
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

    let mut docs: BTreeMap<String, ParsedMarkdown> = BTreeMap::new();
    let mut paragraph_label = None;
    let mut paragraph_preview = None;
    let mut effective_line = line;
    let mut on_passage_ids: BTreeSet<String> = BTreeSet::new();

    if let Some(target_line) = line {
        if parse_docs(source_texts, &mut docs, file).is_none() {
            return Err(ProjectionError::Invalid(format!(
                "No text available for {file}"
            )));
        }
        let doc = &docs[file];
        let total_lines = doc.line_starts.len();
        if target_line == 0 || target_line > total_lines {
            return Err(ProjectionError::Invalid(format!(
                "{file} has {total_lines} line(s); line {target_line} is out of range"
            )));
        }
        let direct = doc
            .paragraphs
            .iter()
            .enumerate()
            .find(|(_, p)| p.line <= target_line && target_line <= p.end_line);
        let target_para = if let Some(found) = direct {
            Some(found)
        } else if let Some(comment) = doc
            .comments
            .iter()
            .find(|c| c.open_line <= target_line && target_line <= c.close_line)
        {
            if let Some(p) = doc.next_paragraph_after(comment.range.end) {
                doc.paragraphs
                    .iter()
                    .enumerate()
                    .find(|(_, cand)| cand.line == p.line)
            } else {
                if comment.is_ikb {
                    for r in snap.records.values() {
                        if let Some(loc) = locations.get(&r.id) {
                            if loc.file == file
                                && loc.line >= comment.open_line
                                && loc.line <= comment.close_line
                            {
                                on_passage_ids.insert(r.id.clone());
                            }
                        }
                    }
                }
                None
            }
        } else {
            None
        };

        if let Some((para_idx, para)) = target_para {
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
                        && resolve_span_location(doc, s)
                            .is_some_and(|resolved| resolved.paragraph == Some(para_idx))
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

    // Parse any additional Markdown files referenced by explicit spans of records we will report.
    let ensure_doc = |rec: &Record, docs: &mut BTreeMap<String, ParsedMarkdown>| {
        if let Some(span) = rec.spans.first() {
            let _ = parse_docs(source_texts, docs, &span.doc_id);
        }
    };

    let mut on_passage: Vec<PassageRecord> = on_passage_ids
        .iter()
        .filter_map(|id| snap.get(id))
        .map(|r| {
            ensure_doc(r, &mut docs);
            let (at, _) = passage_location_with_docs(r, locations, passages, &docs);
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

    // Collect every record one step away from `on_passage_ids` using `ID_FIELDS` over record JSON.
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
        } else {
            if on_passage_ids.contains(&e.src) {
                link(&e.dst, edge_label.clone());
            }
            if on_passage_ids.contains(&e.dst) {
                link(&e.src, edge_label.clone());
            }
        }
    }

    for (map_name, map) in maps.maps() {
        let is_edges = map_name == "edges";
        for (id, raw_json) in map {
            if snap.get(id).is_none() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(raw_json) else {
                continue;
            };
            let mut refs = Vec::new();
            collect_json_refs(&val, "", is_edges, &mut refs);
            for (field, target) in refs {
                let via = format!("{id}.{field} -> {target}");
                if on_passage_ids.contains(id) {
                    link(&target, via.clone());
                }
                if on_passage_ids.contains(&target) {
                    link(id, via);
                }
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
            ensure_doc(r, &mut docs);
            let (at, has_passage) = passage_location_with_docs(r, locations, passages, &docs);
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
