//! Author-side passage lookup: the records on a passage (`FILE.md` or `FILE.md:LINE`), and those one step away.
use super::*;
use crate::dsl::is_id_field;
use crate::schema::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassageRecord {
    pub id: String,
    pub kind: String,
    pub rendered: String,
    pub canon_status: Status,
    pub at: SourceLocation,
    pub also_at: Vec<SourceLocation>,
    pub defined_at: SourceLocation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedRecord {
    pub id: String,
    pub kind: String,
    pub rendered: String,
    pub via: Vec<String>,
    pub canon_status: Status,
    pub at: SourceLocation,
    pub also_at: Vec<SourceLocation>,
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

pub fn preview(text: &str) -> String {
    match text.char_indices().nth(80) {
        Some(_) => text.chars().take(79).chain(['…']).collect(),
        None => text.into(),
    }
}

/// One live location of an attachment. A quote may touch several paragraphs,
/// or just a heading or code line with no surrounding paragraph.
#[derive(Debug, Clone, Copy)]
pub struct Site<'a> {
    pub file: &'a str,
    pub line: usize,
    pub end_line: usize,
    pub text: &'a str,
}

impl Site<'_> {
    fn location(self) -> SourceLocation {
        SourceLocation {
            file: self.file.into(),
            line: self.line,
        }
    }
}

/// One entry per explicit span, in order, or one for the implicit attachment.
/// Keep unresolved entries so a lost match cannot shift later comparisons.
#[derive(Debug, Default)]
pub struct Attachment<'a> {
    pub sites: Vec<Site<'a>>,
    pub ambiguous: bool,
}

pub type Attachments<'a> = BTreeMap<&'a str, Vec<Attachment<'a>>>;

impl<'a> Attachment<'a> {
    fn explicit(documents: &'a Documents, span: &'a SourceSpan) -> Self {
        let file = span.doc_id.as_str();
        let Some(doc) = documents.get(file) else {
            return Self::default();
        };
        let outcome = resolve_span(doc, span);
        let SpanResolution::Unique(hit) = outcome else {
            return Self {
                ambiguous: matches!(outcome, SpanResolution::Ambiguous { .. }),
                ..Default::default()
            };
        };
        let paragraphs = &doc.paragraphs[hit.paragraphs];
        let mut sites: Vec<_> = paragraphs
            .iter()
            .map(|p| Site {
                file,
                line: p.line,
                end_line: p.end_line,
                text: &p.text,
            })
            .collect();
        // A match may also include a heading or literal code. Keep those
        // lines whole, skipping blanks and record fences.
        let Range { start, end } = hit.visible_range;
        let mut cursor = doc.visible[..start].rfind('\n').map_or(0, |i| i + 1);
        let end = doc.visible[end..]
            .find('\n')
            .map_or(doc.visible.len(), |i| end + i);
        for part in doc.visible[cursor..end].split_inclusive('\n') {
            let pos = cursor;
            cursor += part.len();
            if part.trim().is_empty() {
                continue;
            }
            let line = doc.visible_line(pos);
            let covered = paragraphs
                .get(paragraphs.partition_point(|p| p.end_line < line))
                .is_some_and(|p| p.line <= line);
            if !covered
                && !doc
                    .record_regions
                    .iter()
                    .any(|r| !r.hidden && (r.open_line..=r.close_line).contains(&line))
            {
                sites.push(Site {
                    file,
                    line,
                    end_line: line,
                    text: part.trim(),
                });
            }
        }
        sites.sort_by_key(|s| s.line);
        Self {
            sites,
            ambiguous: false,
        }
    }
}

impl ParseResult {
    pub fn attachments<'a>(&'a self, snap: &'a Snapshot) -> Attachments<'a> {
        snap.records
            .values()
            .map(|r| {
                let entries = if let Some(p) = self.passages.get(&r.id) {
                    let site = Site {
                        file: &p.file,
                        line: p.line,
                        end_line: p.end_line,
                        text: &p.quote,
                    };
                    vec![Attachment {
                        sites: vec![site],
                        ambiguous: false,
                    }]
                } else {
                    r.spans
                        .iter()
                        .map(|s| Attachment::explicit(&self.documents, s))
                        .collect()
                };
                (r.id.as_str(), entries)
            })
            .collect()
    }
}

pub fn passage_snapshot(maps: &RawKbMaps) -> Result<Snapshot, ProjectionError> {
    snapshot(
        maps,
        &QueryContext {
            include_tentative: true,
            include_hypothetical: true,
            ..Default::default()
        },
    )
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
                Value::Object(map) => {
                    for (mk, mv) in map {
                        if !mk.is_empty() {
                            out.push((path.clone(), mk.clone()));
                        }
                        if let Some(s) = mv.as_str().filter(|s| !s.is_empty()) {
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
pub fn query_passage(
    parsed: &ParseResult,
    file: &str,
    line: Option<usize>,
    detail: Detail,
    limit: usize,
) -> Result<PassageReport, ProjectionError> {
    check_limit(limit)?;
    let maps = &parsed.maps;
    let snap = passage_snapshot(maps)?;
    let doc = parsed
        .documents
        .get(file)
        .ok_or_else(|| ProjectionError::Invalid(format!("No text available for {file}")))?;
    let paragraph = if let Some(n) = line {
        let total = doc.line_starts.len();
        if n == 0 || n > total {
            return Err(ProjectionError::Invalid(format!(
                "{file} has {total} line(s); line {n} is out of range"
            )));
        }
        doc.paragraphs
            .iter()
            .find(|p| (p.line..=p.end_line).contains(&n))
            .or_else(|| {
                let region = doc
                    .record_regions
                    .iter()
                    .find(|r| r.hidden && (r.open_line..=r.close_line).contains(&n))?;
                doc.next_paragraph_after(region.range.end)
            })
    } else {
        None
    };
    let effective_line = paragraph.map(|p| p.line).or(line);
    let attached = parsed.attachments(&snap);
    let sites = |id: &str| attached[id].iter().flat_map(|a| a.sites.iter().copied());
    let also_at = |id: &str, primary: (&str, usize), in_file: Option<&str>| {
        sites(id)
            .filter(|s| in_file.is_none_or(|f| s.file == f))
            .map(|s| (s.file, s.line))
            .filter(|loc| *loc != primary)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|(file, line)| SourceLocation {
                file: file.into(),
                line,
            })
            .collect()
    };
    let mut on_passage = Vec::new();
    let mut on_passage_ids = BTreeSet::new();
    for id in snap.records.keys() {
        if let Some(site) = sites(id)
            .filter(|s| {
                s.file == file && effective_line.is_none_or(|n| (s.line..=s.end_line).contains(&n))
            })
            .min_by_key(|s| s.line)
        {
            on_passage_ids.insert(id.clone());
            on_passage.push((site.line, parsed.locations[id].line, id));
        }
    }
    on_passage.sort_unstable();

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
        let edge_label = format!("{} -{}-> {}", e.src, word(&e.rel), e.dst.join(" + "));
        if on_passage_ids.contains(&r.id) || e.dst.iter().any(|d| on_passage_ids.contains(d)) {
            link(&e.src, edge_label.clone());
        }
        if on_passage_ids.contains(&r.id) || on_passage_ids.contains(&e.src) {
            for dst in e.dst.iter() {
                link(dst, edge_label.clone());
            }
        }
    }
    for (r, p) in snap.parallels() {
        let pieces = p.sides.distinct_pieces();
        if on_passage_ids.contains(&r.id) || pieces.iter().any(|id| on_passage_ids.contains(*id)) {
            let label = format!("{} (parallel)", r.id);
            for piece in pieces {
                link(piece, label.clone());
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
    let mut connected = Vec::new();
    for (id, via) in &neighbor_via {
        let r = &snap.records[id];
        let at = sites(id).min_by_key(|s| (s.file, s.line));
        let loc = at
            .map(Site::location)
            .unwrap_or_else(|| parsed.locations[id].clone());
        connected.push((
            at.is_none(),
            at.is_none() && is_static_entity(r),
            loc.file,
            loc.line,
            id,
            via,
        ));
    }
    connected.sort_unstable();
    let total_records = on_passage.len();
    let total_connected = connected.len();
    let records: Vec<_> = on_passage
        .into_iter()
        .take(limit)
        .map(|(line, _, id)| {
            let r = &snap.records[id];
            PassageRecord {
                id: id.clone(),
                kind: r.kind().into(),
                rendered: render_record(r, detail),
                canon_status: r.canon_status,
                at: SourceLocation {
                    file: file.into(),
                    line,
                },
                also_at: if effective_line.is_some() {
                    vec![]
                } else {
                    also_at(id, (file, line), Some(file))
                },
                defined_at: parsed.locations[id].clone(),
            }
        })
        .collect();
    let connected: Vec<_> = connected
        .into_iter()
        .take(limit - records.len())
        .map(|(unattached, _, file, line, id, via)| {
            let r = &snap.records[id];
            ConnectedRecord {
                id: id.clone(),
                kind: r.kind().into(),
                rendered: render_record(r, detail),
                via: via.iter().cloned().collect(),
                canon_status: r.canon_status,
                also_at: also_at(id, (&file, line), None),
                at: SourceLocation { file, line },
                has_passage: !unattached,
            }
        })
        .collect();
    let omitted = total_records + total_connected - records.len() - connected.len();

    Ok(PassageReport {
        file: file.into(),
        line: effective_line,
        paragraph: paragraph.map(|p| p.label.clone()),
        preview: paragraph.map(|p| preview(&p.text)),
        records,
        connected,
        total_records,
        total_connected,
        truncated: omitted > 0,
        omitted,
    })
}
