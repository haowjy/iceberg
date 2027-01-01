//! Everything wrong with a project, edit notes for changed paragraphs, and warnings an `@allow` can suppress.
use crate::error::{Error, Result};
use crate::project::{is_markdown, load_source_texts, parse_files, read_revision, Project};
use iceberg_core::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The commit to compare the records with.
#[derive(Default)]
pub enum Base<'a> {
    /// `HEAD`, if there is one.
    #[default]
    Default,
    Named(&'a str),
    None,
}

#[derive(Default)]
pub struct Options<'a> {
    pub pack: Option<Pack>,
    pub base: Base<'a>,
    /// Whether the edits since then are the author's, who alone may change what they stated or open a secret.
    pub author: bool,
}

pub struct Checked {
    pub pack: Pack,
    pub files: usize,
    pub records: usize,
    /// It holds the suppressed warnings too, which only some callers show.
    pub report: CheckReport,
}

fn row(project: &Project, d: &Diagnostic) -> CheckRow {
    let at = project.locations.get(&d.subject_id);
    CheckRow {
        file: at.map(|at| at.file.clone()),
        line: at.map(|at| at.line),
        severity: d.severity.clone(),
        rule_id: d.rule_id.clone(),
        code: d.code.clone(),
        subject_id: Some(d.subject_id.clone()),
        field: d.field.clone(),
        witness_ids: d.witness_ids.clone(),
        message: d.message.clone(),
        advice: d.advice.clone(),
    }
}

fn unread(e: &ParseDiagnostic) -> CheckRow {
    CheckRow {
        file: Some(e.file.clone()),
        line: Some(e.line),
        severity: "error".into(),
        rule_id: e.rule_id.clone(),
        code: e.code.clone(),
        subject_id: None,
        field: None,
        witness_ids: vec![],
        message: e.message.clone(),
        advice: Some(e.advice.clone()),
    }
}

fn same_record(before: &RawKbMaps, after: &RawKbMaps, id: &str) -> bool {
    let get = |maps: &RawKbMaps| -> Option<Value> {
        let json = maps.maps().iter().find_map(|(_, m)| m.get(id))?;
        let mut v: Value = serde_json::from_str(json).ok()?;
        v.sort_all_objects();
        Some(v)
    };
    matches!((get(before), get(after)), (Some(a), Some(b)) if a == b)
}

struct ResolvedPara {
    file: String,
    line: usize,
    hash: String,
    preview: String,
}

fn preview(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = flat.chars();
    let head: String = chars.by_ref().take(80).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn ensure_parsed<'a>(
    raw_by_doc: &BTreeMap<&str, &[u8]>,
    cache: &'a mut BTreeMap<String, ParsedMarkdown>,
    doc_id: &str,
) -> Option<&'a ParsedMarkdown> {
    if !cache.contains_key(doc_id) {
        let bytes = raw_by_doc.get(doc_id)?;
        let text = std::str::from_utf8(bytes).ok()?;
        cache.insert(doc_id.to_string(), parse_markdown(text));
    }
    cache.get(doc_id)
}

/// Resolve a record's attached paragraph (implicit `<!-- ikb` attachment or explicit span).
fn resolved_paragraph(
    rec: &schema::Record,
    passages: &BTreeMap<String, Passage>,
    raw_by_doc: &BTreeMap<&str, &[u8]>,
    cache: &mut BTreeMap<String, ParsedMarkdown>,
) -> Option<ResolvedPara> {
    if let Some(p) = passages.get(&rec.id) {
        return Some(ResolvedPara {
            file: p.file.clone(),
            line: p.line,
            hash: p.hash.clone(),
            preview: preview(&p.quote),
        });
    }
    let span = rec.spans.first()?;
    let doc = ensure_parsed(raw_by_doc, cache, &span.doc_id)?;
    let resolved = resolve_span_location(doc, span)?;
    if let Some(pi) = resolved.paragraph {
        let p = &doc.paragraphs[pi];
        Some(ResolvedPara {
            file: span.doc_id.clone(),
            line: p.line,
            hash: p.hash.clone(),
            preview: preview(&p.text),
        })
    } else {
        let text = &doc.visible[resolved.visible_range];
        Some(ResolvedPara {
            file: span.doc_id.clone(),
            line: resolved.line,
            hash: short_sha256(text),
            preview: preview(text),
        })
    }
}

/// Compare each unchanged record's attached paragraph (implicit or explicit span) before and after,
/// whatever the file is called. Same paragraph text in another file: no note. Gone: `removed: true`
/// with `line: None`. Build the dependency graph once and list every affected passage elsewhere.
fn edit_notes(
    project: &Project,
    before: &ParseResult,
    before_files: &[(String, Vec<u8>)],
) -> Vec<EditNote> {
    let before_md: BTreeMap<&str, &[u8]> = before_files
        .iter()
        .filter(|(doc, _)| is_markdown(doc))
        .map(|(doc, raw)| (doc.as_str(), raw.as_slice()))
        .collect();
    let after_md: BTreeMap<&str, &[u8]> = project
        .file_bytes
        .iter()
        .filter(|(doc, _)| is_markdown(doc))
        .map(|(doc, raw)| (doc.as_str(), raw.as_slice()))
        .collect();
    if before_md == after_md {
        return vec![];
    }

    let q = QueryContext {
        include_tentative: true,
        ..Default::default()
    };
    let (Ok(before_snap), Ok(after_snap)) =
        (snapshot(&before.maps, &q), snapshot(&project.maps, &q))
    else {
        return vec![];
    };

    let mut before_docs: BTreeMap<String, ParsedMarkdown> = BTreeMap::new();
    let mut after_docs: BTreeMap<String, ParsedMarkdown> = BTreeMap::new();

    type EditGroupKey = (String, Option<usize>, bool);
    type EditGroupVal = (Option<String>, BTreeSet<String>);
    let mut groups: BTreeMap<EditGroupKey, EditGroupVal> = BTreeMap::new();

    for (id, old_rec) in &before_snap.records {
        let Some(new_rec) = after_snap.get(id) else {
            continue;
        };
        if !same_record(&before.maps, &project.maps, id) {
            continue;
        }
        let Some(old_p) =
            resolved_paragraph(old_rec, &before.passages, &before_md, &mut before_docs)
        else {
            continue;
        };
        match resolved_paragraph(new_rec, &project.passages, &after_md, &mut after_docs) {
            // Same paragraph text (even moved or in a renamed file): no note.
            Some(new_p) if new_p.hash == old_p.hash => {}
            Some(new_p) => {
                let entry = groups
                    .entry((new_p.file, Some(new_p.line), false))
                    .or_insert_with(|| (Some(new_p.preview), BTreeSet::new()));
                entry.1.insert(id.clone());
            }
            None => {
                let entry = groups
                    .entry((old_p.file, None, true))
                    .or_insert_with(|| (None, BTreeSet::new()));
                entry.1.insert(id.clone());
            }
        }
    }

    if groups.is_empty() {
        return vec![];
    }

    // Build the unbounded forward dependency graph ONCE for the entire check.
    let deps = DependencyGraph::build(&after_snap);

    let mut notes = Vec::with_capacity(groups.len());
    for ((file, line, removed), (preview, record_set)) in groups {
        let records: Vec<String> = record_set.iter().cloned().collect();
        let mut affected: BTreeSet<(String, usize, String)> = BTreeSet::new();
        for id in &records {
            for dep in deps.all_dependents(id) {
                if record_set.contains(&dep.id) {
                    continue;
                }
                if let Some(span) = dep.spans.first() {
                    let _ = ensure_parsed(&after_md, &mut after_docs, &span.doc_id);
                }
                let (loc, has_passage) = passage_location_with_docs(
                    dep,
                    &project.locations,
                    &project.passages,
                    &after_docs,
                );
                if has_passage {
                    if let Some(loc) = loc {
                        if Some(loc.line) != line || loc.file != file {
                            affected.insert((loc.file, loc.line, dep.id.clone()));
                        }
                    }
                }
            }
        }
        notes.push(EditNote {
            file,
            line,
            removed,
            preview,
            records,
            rests_on_passages: affected
                .into_iter()
                .map(|(file, line, record_id)| AffectedPassage {
                    record_id,
                    file,
                    line,
                })
                .collect(),
        });
    }
    notes
}

/// Check the records, and compare them with git. What it finds is no error.
pub fn check(project: &Project, options: &Options) -> Result<Checked> {
    let pack = options.pack.unwrap_or(project.config.pack);
    let mut report = CheckReport::default();
    let revision = match options.base {
        Base::Default => read_revision(project, None)?,
        Base::Named(reference) => read_revision(project, Some(reference))?,
        Base::None => None,
    };
    let source_texts = load_source_texts(project, false);
    let found = match revision {
        None => validate_raw_maps(&project.maps, pack, Some(&source_texts), None, None).diagnostics,
        Some(revision) => {
            let (before, unread) = parse_files(&revision.files);
            report.base = Some(CheckBase {
                reference: revision.reference,
                commit: revision.commit,
                unread_lines: before.errors.len() + unread.len(),
            });
            report.edit_notes = edit_notes(project, &before, &revision.files);
            let context = CommitContext {
                max_provenance: if options.author {
                    Provenance::AuthorStated
                } else {
                    Provenance::ModelInferred
                },
                allow_trust_override: options.author,
                allow_anachrony_exemption: options.author,
            };
            validate_transaction(
                &before.maps,
                &project.maps,
                &context,
                pack,
                Some(&source_texts),
                None,
                None,
            )
            .all_diagnostics
        }
    };
    let allowed = apply_allows(found, &project.maps, &project.allows);
    let refused = |d: &&Diagnostic| allowed.refused.iter().any(|r| r.diagnostic == **d);
    let mut rows = allowed
        .active
        .iter()
        .filter(|d| !refused(d))
        .map(|d| row(project, d))
        .collect::<Vec<_>>();
    rows.extend(allowed.refused.iter().map(|r| CheckRow {
        file: Some(r.allow.file.clone()),
        line: Some(r.allow.line),
        ..row(project, &r.diagnostic)
    }));
    report.suppressed = allowed.suppressed;
    rows.sort_by(|a, b| {
        let key = |r: &CheckRow| (r.severity != "error", r.file.is_none());
        (key(a), &a.file, a.line).cmp(&(key(b), &b.file, b.line))
    });
    report.diagnostics = project.errors.iter().map(unread).chain(rows).collect();
    Ok(Checked {
        pack,
        files: project.files.len(),
        records: project
            .maps
            .maps()
            .iter()
            .map(|(_, entries)| entries.len())
            .sum(),
        report,
    })
}

impl Checked {
    pub fn errors(&self) -> usize {
        self.report
            .diagnostics
            .iter()
            .filter(|r| r.severity == "error")
            .count()
    }

    fn suppressed(&self, project: &Project) -> Value {
        let rows = self.report.suppressed.iter();
        rows.map(|s| json!({"allow": s.allow, "diagnostic": row(project, &s.diagnostic)}))
            .collect()
    }

    pub fn json(&self, project: &Project, include_suppressed: bool) -> Value {
        let report = &self.report;
        let errors = self.errors();
        let mut out = json!({
            "ok": errors == 0,
            "pack": self.pack,
            "root": project.root.to_string_lossy(),
            "files": self.files,
            "records": self.records,
            "error_count": errors,
            "warning_count": report.diagnostics.len() - errors,
            "diagnostics": report.diagnostics,
            "edit_notes": report.edit_notes,
            "base": report.base,
            "suppressed_count": report.suppressed.len(),
        });
        if errors > 0 {
            out["advice"] = json!(report.diagnostics[0].advice);
        }
        if include_suppressed {
            out["suppressed"] = self.suppressed(project);
        }
        out
    }

    pub fn text(&self, include_suppressed: bool) -> String {
        let report = &self.report;
        let mut lines: Vec<_> = report.diagnostics.iter().map(CheckRow::to_string).collect();
        if include_suppressed {
            lines.extend(report.suppressed.iter().map(AllowedDiagnostic::line));
        }
        for note in &report.edit_notes {
            lines.extend(note.lines());
        }
        lines.push(report.base_line());
        let errors = self.errors();
        if errors > 0 {
            lines.push("Each code and how to repair it: ikb skill show errors".into());
        }
        lines.push(format!(
            "{}: {} record(s) in {} file(s), {errors} error(s), {} warning(s), {} suppressed",
            if errors == 0 { "OK" } else { "FAILED" },
            self.records,
            self.files,
            report.diagnostics.len() - errors,
            report.suppressed.len(),
        ));
        lines.join("\n")
    }
}

/// The warnings in force, each with the `@allow` that would suppress it, or those already suppressed.
pub fn warnings(project: &Project, options: &Options, suppressed: bool) -> Result<(Value, String)> {
    if !project.errors.is_empty() {
        return Err(Error::unread(&project.errors));
    }
    let checked = check(project, options)?;
    let report = &checked.report;
    let mut lines = Vec::new();
    let mut out = json!({"ok": true, "base": report.base});
    if suppressed {
        out["suppressed"] = checked.suppressed(project);
        for s in &report.suppressed {
            lines.push(s.line());
            lines.push(format!("  {}", row(project, &s.diagnostic)));
        }
    } else {
        let by = if options.author { "author" } else { "agent" };
        let mut rows = Vec::new();
        for r in report
            .diagnostics
            .iter()
            .filter(|r| r.severity == "warning")
        {
            lines.push(r.to_string());
            let mut shown = json!(r);
            let target = r.subject_id.as_deref().unwrap_or_default();
            let named = |w: &&String| *w != target && project.locations.contains_key(*w);
            let refs: Vec<_> = r.witness_ids.iter().filter(named).cloned().collect();
            let hash =
                allow_hash(&project.maps, target, &refs).filter(|_| r.code != "suppression-stale");
            if let Some(hash) = hash {
                let refs = match refs.is_empty() {
                    true => String::new(),
                    false => format!(", refs=[{}]", refs.join(", ")),
                };
                let allow = format!(
                    "@allow({}, target={target}{refs}, hash={hash}, by={by}, reason=\"…\")",
                    r.code
                );
                lines.push(format!("  to suppress it: {allow}"));
                shown["allow"] = allow.into();
            }
            rows.push(shown);
        }
        out["warnings"] = rows.into();
        out["suppressed_count"] = report.suppressed.len().into();
    }
    lines.push(report.base_line());
    Ok((out, lines.join("\n")))
}
