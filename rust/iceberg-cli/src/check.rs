//! Everything wrong with a project, and the warnings that an `@allow` can suppress.
use crate::drift::{chapter_state, find_chapter, freshness};
use crate::error::{Error, Result};
use crate::project::{parse_files, read_revision, Project};
use crate::spans::{is_markdown, preview, verify, ProseSource};
use iceberg_core::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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
    pub chapter: Option<&'a Path>,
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

fn chapter(project: &Project, prose: &ProseSource, doc: &str) -> Result<ChapterCheck> {
    let state = chapter_state(project, prose, doc);
    let quotes = verify(project, prose, Some(&[doc.into()]), false)?.findings;
    let unanchored = quotes.into_iter().map(|f| {
        let at = &project.locations[&f.record_id];
        UnanchoredQuote {
            file: Some(at.file.clone()),
            line: Some(at.line),
            record_id: f.record_id,
            quote: f.quote,
            status: f.status.into(),
            reason: f.reason.into(),
        }
    });
    Ok(ChapterCheck {
        doc_id: doc.into(),
        status: state.status.into(),
        paragraphs: state.live.len(),
        changes: state.changes,
        unanchored: unanchored.collect(),
    })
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

/// Paragraphs that changed since `base` while records attached to them did not, and the passages elsewhere resting on them.
fn edit_notes(
    project: &Project,
    before: &ParseResult,
    before_files: &[(String, Vec<u8>)],
) -> Vec<EditNote> {
    let mut changed_docs: BTreeMap<&str, (&[u8], &[u8])> = BTreeMap::new();
    for (doc, old_bytes) in before_files {
        if !is_markdown(doc) {
            continue;
        }
        if let Some(new_bytes) = project.file_bytes.get(doc) {
            if old_bytes.as_slice() != new_bytes.as_slice() {
                changed_docs.insert(doc.as_str(), (old_bytes.as_slice(), new_bytes.as_slice()));
            }
        }
    }
    if changed_docs.is_empty() {
        return vec![];
    }

    // Group unchanged records by `(file, line, removed)` so multiple records on one edited paragraph share one note.
    type EditGroupKey = (String, usize, bool);
    type EditGroupVal = (Option<String>, BTreeSet<String>);
    let mut groups: BTreeMap<EditGroupKey, EditGroupVal> = BTreeMap::new();

    for (id, old_p) in &before.passages {
        if !changed_docs.contains_key(old_p.file.as_str()) {
            continue;
        }
        if !same_record(&before.maps, &project.maps, id) {
            continue;
        }
        match project.passages.get(id) {
            Some(new_p) if new_p.file == old_p.file && new_p.hash == old_p.hash => {}
            Some(new_p) => {
                let entry = groups
                    .entry((new_p.file.clone(), new_p.line, false))
                    .or_insert_with(|| (Some(preview(&new_p.quote)), BTreeSet::new()));
                entry.1.insert(id.clone());
            }
            None => {
                let line = project
                    .locations
                    .get(id)
                    .map(|l| l.line)
                    .unwrap_or(old_p.line);
                let entry = groups
                    .entry((old_p.file.clone(), line, true))
                    .or_insert_with(|| (None, BTreeSet::new()));
                entry.1.insert(id.clone());
            }
        }
    }

    // Also check explicit spans pointing into a changed `.md` file when the record itself did not change.
    let mut stripped_cache: BTreeMap<&str, (String, String)> = BTreeMap::new();
    let q = QueryContext {
        include_tentative: true,
        ..Default::default()
    };
    let snap = snapshot(&project.maps, &q).ok();
    if let Some(snap) = &snap {
        for r in snap.records.values() {
            if before.passages.contains_key(&r.id) || r.spans.is_empty() {
                continue;
            }
            if !same_record(&before.maps, &project.maps, &r.id) {
                continue;
            }
            for span in &r.spans {
                let Some(&(old_b, new_b)) = changed_docs.get(span.doc_id.as_str()) else {
                    continue;
                };
                let Some(quote) = span.quote.as_deref().filter(|q| !q.is_empty()) else {
                    continue;
                };
                let (old_s, new_s) =
                    stripped_cache
                        .entry(span.doc_id.as_str())
                        .or_insert_with(|| {
                            let o = std::str::from_utf8(old_b)
                                .map(strip_comments)
                                .unwrap_or_default();
                            let n = std::str::from_utf8(new_b)
                                .map(strip_comments)
                                .unwrap_or_default();
                            (o, n)
                        });
                let clean_q = strip_comments(quote);
                let clean_q = clean_q.trim_end_matches('\n');
                if old_s.contains(clean_q) && !new_s.contains(clean_q) {
                    let line = project.locations.get(&r.id).map(|l| l.line).unwrap_or(1);
                    let entry = groups
                        .entry((span.doc_id.clone(), line, false))
                        .or_insert_with(|| (None, BTreeSet::new()));
                    entry.1.insert(r.id.clone());
                }
            }
        }
    }

    if groups.is_empty() {
        return vec![];
    }

    let source_texts: Strings = project
        .file_bytes
        .iter()
        .filter(|(doc, _)| is_markdown(doc))
        .filter_map(|(doc, raw)| Some((doc.clone(), std::str::from_utf8(raw).ok()?.to_string())))
        .collect();

    let mut notes = Vec::with_capacity(groups.len());
    for ((file, line, removed), (preview, record_set)) in groups {
        let records: Vec<String> = record_set.iter().cloned().collect();
        let mut affected: BTreeSet<(String, usize, String)> = BTreeSet::new();
        if let Some(snap) = &snap {
            for id in &records {
                let rests = dependents(snap, id);
                for dep in rests.snapshot.records.values() {
                    if dep.id == *id || record_set.contains(&dep.id) {
                        continue;
                    }
                    let (loc, has_passage) = passage_location_of(
                        dep,
                        &project.locations,
                        &project.passages,
                        &source_texts,
                    );
                    if has_passage {
                        if let Some(loc) = loc {
                            if loc.file != file || loc.line != line {
                                affected.insert((loc.file, loc.line, dep.id.clone()));
                            }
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

/// Check the records, and compare them with git and with the project's chapters. What it finds is no error.
pub fn check(project: &Project, options: &Options) -> Result<Checked> {
    let pack = options.pack.unwrap_or(project.config.pack);
    let mut report = CheckReport::default();
    let doc = options
        .chapter
        .map(|c| find_chapter(project, c))
        .transpose()?;
    let revision = match options.base {
        Base::Default => read_revision(project, None)?,
        Base::Named(reference) => read_revision(project, Some(reference))?,
        Base::None => None,
    };
    let found = match revision {
        None => validate_raw_maps(&project.maps, pack, None, None, None).diagnostics,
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
                None,
                None,
                None,
            )
            .all_diagnostics
        }
    };
    let allowed = apply_allows(found, &project.maps, &project.allows);
    // An @allow that does not hold is a fault of its own line, not of the record it names.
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
    let prose = ProseSource::folder_with_cache(&project.root, &project.file_bytes)?;
    report.stamps = freshness(project, &prose)?;
    report.chapter = doc.map(|doc| chapter(project, &prose, &doc)).transpose()?;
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
            "stamps": report.stamps,
            "suppressed_count": report.suppressed.len(),
        });
        if errors > 0 {
            out["advice"] = json!(report.diagnostics[0].advice);
        }
        if include_suppressed {
            out["suppressed"] = self.suppressed(project);
        }
        if let Some(chapter) = &report.chapter {
            out["chapter"] = json!(chapter);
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
        if let Some(c) = &report.chapter {
            lines.push(format!(
                "{}: {}, {} paragraph(s)",
                c.doc_id, c.status, c.paragraphs
            ));
            lines.extend(c.lines());
        }
        lines.push(report.base_line());
        if let Some(stamps) = &report.stamps {
            lines.push(stamps.line());
            let misplaced = stamps.misplaced.iter();
            lines.extend(misplaced.map(|at| {
                format!("{at}: this stamp counts for nothing; only one in a chapter .md file does")
            }));
        }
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
