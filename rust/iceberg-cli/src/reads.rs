//! The reads that the command line and the MCP server share. Each answers with the JSON both print.
use crate::drift::find_chapter;
use crate::error::{Error, Result};
use crate::project::Project;
use crate::spans::{is_markdown, locate, locate_clean, ProseSource};
use iceberg_core::schema::{Body, Record, Rel, SourceSpan, Status};
use iceberg_core::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

/// Add what the answer costs to read.
fn with_budget(mut payload: Value, returned: usize, truncated: bool) -> Value {
    let text = payload.to_string();
    payload["budget"] = json!({
        "chars": text.chars().count(),
        "utf8_bytes": text.len(),
        "est_tokens": text.len().div_ceil(4),
        "returned_records": returned,
        "truncated": truncated,
    });
    payload
}

/// The people and place around a character.
#[derive(Default)]
pub struct Scene<'a> {
    pub place: Option<&'a str>,
    pub chars: &'a [String],
    /// Refuse a scene the character does not know, for a caller who is not trusted to choose it.
    pub known_only: bool,
    pub limit: usize,
}

/// What the character of `key` may see: everything, or with a scene the records nearest to it.
pub fn pov(
    project: &Project,
    key: &ProjectionKey,
    scene: Scene,
    detail: Detail,
    markdown: bool,
) -> Result<Value> {
    let names = detail == Detail::NamesOnly;
    if scene.place.is_none() && scene.chars.is_empty() {
        let snap = project_snapshot(&project.maps, key)?;
        let records = snap.records.values();
        let mut payload = json!({"mode": "snapshot", "rendered": match markdown {
            true => render_pov_markdown(key, records, &[], names),
            false => render_dsl(records, detail, true),
        }});
        if detail == Detail::Full {
            payload["snapshot"] = json!(snap);
        }
        return Ok(with_budget(payload, snap.records.len(), false));
    }
    let place = match scene.place {
        Some(place) => place.to_string(),
        None => {
            let who = nfc(key.pov_char_id.as_deref().unwrap_or_default());
            // Their own view: a place it leaves out must be neither used nor hinted at.
            let snap = project_snapshot(&project.maps, key)?;
            let mut at = snap
                .edges()
                .filter(|(_, e)| e.rel == Rel::LocatedAt && e.src == who);
            at.next().map(|(_, e)| e.dst.clone()).ok_or_else(|| {
                Error::new(
                    format!("The scene needs a place: {who} is nowhere in this view"),
                    format!("Name the place, or add a located_at edge for {who}, dated if the view has a cutoff"),
                )
            })?
        }
    };
    let packet = build_world_packet(
        &project.maps,
        key,
        &place,
        scene.chars,
        scene.known_only,
        scene.limit,
    )?;
    let mut payload = json!({"mode": "world_packet", "rendered": match markdown {
        true => render_pov_markdown(key, packet.items.iter().map(|i| &i.record), &packet.traces, names),
        false => packet.render(detail),
    }});
    if detail == Detail::Full {
        payload["packet"] = json!(packet);
    }
    Ok(with_budget(payload, packet.items.len(), packet.truncated))
}

pub fn find(
    project: &Project,
    key: &ProjectionKey,
    query: &str,
    kinds: Option<&[String]>,
    limit: usize,
    offset: usize,
) -> Result<Value> {
    Ok(json!(find_records(
        &project.maps,
        key,
        query,
        kinds,
        limit,
        offset
    )?))
}

pub fn slice(
    project: &Project,
    slice: Slice,
    target: Option<&str>,
    options: &SliceOptions,
) -> Result<Value> {
    let report = run_slice(&project.maps, slice, target, options)?;
    Ok(with_budget(
        json!(report),
        report.counts.values().sum(),
        report.truncated,
    ))
}

pub fn mermaid(
    project: &Project,
    key: &ProjectionKey,
    mut options: MermaidOptions,
) -> Result<Value> {
    options.pack = project.config.pack;
    Ok(json!({"ok": true, "mermaid": to_mermaid(&project.maps, key, &options)?}))
}

/// What sets a record up: a Thread's setup, and whatever foreshadows it or its payoff.
fn plants<'a>(snap: &'a Snapshot, rec: &Record) -> Vec<(&'a Record, Vec<&'a str>)> {
    const SETUP: &str = "setup_event_id";
    let mut via: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut ends = vec![rec.id.as_str()];
    if let Some(Body::Thread(t)) = snap.get(&rec.id).map(|r| &r.body) {
        if let Some(setup) = &t.setup_event_id {
            via.entry(setup).or_default().push(SETUP);
        }
        ends.extend(t.payoff_event_id.as_deref());
    }
    for (r, e) in snap.edges() {
        if e.rel == Rel::Foreshadows && ends.contains(&e.dst.as_str()) {
            via.entry(&e.src).or_default().push(&r.id);
        }
    }
    let committed = snap
        .records
        .values()
        .filter(|r| r.canon_status == Status::Committed);
    let replaced: HashSet<_> = committed.filter_map(|r| r.supersedes.as_deref()).collect();
    // An idea that was set aside was often set aside with its plants.
    let current = |id: &str| {
        let found = snap.get(id).filter(|_| !replaced.contains(id))?;
        (found.canon_status.retired().is_none() || rec.canon_status.retired().is_some())
            .then_some(found)
    };
    let mut plants: Vec<_> = via
        .into_iter()
        .filter_map(|(id, mut links)| {
            links.retain(|link| *link == SETUP || current(link).is_some());
            current(id)
                .filter(|_| !links.is_empty())
                .map(|plant| (plant, links))
        })
        .collect();
    plants.sort_by_key(|(r, _)| (page(r).is_none(), page(r), &r.id));
    plants
}

fn page(r: &Record) -> Option<i64> {
    match &r.body {
        Body::Event(e) => e.t_page,
        Body::Signal(s) => s.t_page,
        _ => None,
    }
}

/// One record with its source quotes, and the quotes that planted it. `prose` also looks each quote up as it is now.
///
/// The author's view finds records of every status, the cutting-room floor included.
pub fn recall(
    project: &Project,
    key: &ProjectionKey,
    id: &str,
    prose: Option<&ProseSource>,
    detail: Detail,
) -> Result<Value> {
    key.check()?;
    let author = key.mode == ProjectionMode::Author;
    let snap = if author {
        let every = QueryContext {
            as_of_page: key.as_of_page,
            as_of_story: key.as_of_story,
            include_undated_reveals: key.include_undated_reveals,
            max_content_rating: key.max_content_rating,
            include_tentative: true,
            include_hypothetical: true,
            include_superseded: true,
            include_shelved: true,
            include_rejected: true,
        };
        snapshot(&project.maps, &every)?
    } else {
        project_snapshot(&project.maps, key)?
    };
    let rec = snap
        .get(&nfc(id))
        .ok_or(ProjectionError::NotFoundOrHidden)?;
    let label = |r: &Record| match r.label() {
        Some(label) => label.to_string(),
        None => render_record(r, Detail::NamesOnly, !author),
    };
    let quotes = |r: &Record| -> Vec<Value> {
        let reader_quotes = key.mode == ProjectionMode::Reader && key.include_quotes;
        let implicit = if r.spans.is_empty() {
            project.passages.get(&r.id).filter(|_| {
                author
                    || (reader_quotes
                        && key
                            .as_of_page
                            .is_some_and(|page| is_quotable_for_reader(r, page)))
            })
        } else {
            None
        };
        if let Some(p) = implicit {
            let span = SourceSpan {
                doc_id: p.file.clone(),
                block_id: None,
                start: None,
                end: None,
                cursor_start: None,
                cursor_end: None,
                quote: Some(p.quote.clone()),
                sha256: None,
                uri: None,
            };
            let mut out = json!(span);
            if author {
                out["line"] = json!(p.line);
                out["end_line"] = json!(p.end_line);
            }
            if let Some(prose) = prose {
                out["live"] = if author {
                    locate(prose, &span)
                } else {
                    locate_clean(prose, &span)
                };
            }
            return vec![out];
        }
        let shown = r.spans.iter().map(|span| {
            let mut out = json!(span);
            if let Some(prose) = prose {
                out["live"] = if author {
                    locate(prose, span)
                } else {
                    locate_clean(prose, span)
                };
            }
            out
        });
        shown.collect()
    };
    let plants = plants(&snap, rec).into_iter().map(|(plant, via)| {
        let mut spans = quotes(plant);
        spans.extend(via.iter().filter_map(|link| snap.get(link)).flat_map(quotes));
        json!({
            "id": plant.id, "kind": plant.kind(), "label": label(plant), "canon_status": plant.canon_status,
            "page": page(plant), "via": via, "spans": spans,
        })
    });
    Ok(json!({
        "id": rec.id, "kind": rec.kind(), "label": label(rec), "canon_status": rec.canon_status,
        "rendered": render_record(rec, detail, !author), "spans": quotes(rec),
        "plants": plants.collect::<Vec<_>>(),
    }))
}

fn parse_passage_target(target: &str) -> Result<(&str, Option<usize>)> {
    if let Some((file, suffix)) = target.rsplit_once(':') {
        if !file.is_empty() && !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            let line: usize = suffix.parse().map_err(|_| {
                Error::new(
                    format!("Invalid line number in {target:?}"),
                    "Pass FILE.md or FILE.md:LINE (counted from 1)",
                )
            })?;
            if line == 0 {
                return Err(Error::new(
                    format!("Line numbers start at 1, not 0 ({target})"),
                    "Pass FILE.md or FILE.md:LINE (counted from 1)",
                ));
            }
            return Ok((file, Some(line)));
        }
    }
    Ok((target, None))
}

/// Author-only query: the records on `FILE.md` or `FILE.md:LINE`, and the records one step away.
pub fn passage(project: &Project, target: &str, detail: Detail, limit: usize) -> Result<Value> {
    let (file, line) = parse_passage_target(target)?;
    let doc = find_chapter(project, Path::new(file))?;
    let source_texts: Strings = project
        .file_bytes
        .iter()
        .filter(|(k, _)| is_markdown(k))
        .filter_map(|(k, raw)| Some((k.clone(), std::str::from_utf8(raw).ok()?.to_string())))
        .collect();
    let report = query_passage(
        &project.maps,
        &project.locations,
        &project.passages,
        &source_texts,
        &doc,
        line,
        detail,
        limit,
    )?;
    let returned = report.records.len() + report.connected.len();
    Ok(with_budget(json!(report), returned, report.truncated))
}
