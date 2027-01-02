//! Everything wrong with a project, edit notes for changed paragraphs, and warnings an `@allow` can suppress.
use crate::error::{Error, Result};
use crate::project::{read_revision, Project};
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
    let at = project.parsed.locations.get(&d.subject_id);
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

/// Compare each unchanged record's attachments in span order. A move with
/// identical paragraph text is harmless. Ambiguity has its own diagnostic.
fn edit_notes(after: &ParseResult, before: &ParseResult) -> Result<Vec<EditNote>> {
    if before.documents == after.documents
        && before.passages == after.passages
        && before.maps == after.maps
    {
        return Ok(vec![]);
    }
    let old_snap = passage_snapshot(&before.maps, false)?;
    let snap = passage_snapshot(&after.maps, false)?;
    // Edited, removed or superseded.
    let changed: BTreeSet<&str> = old_snap
        .records
        .iter()
        .filter(|(id, old)| snap.records.get(*id) != Some(old))
        .map(|(id, _)| id.as_str())
        .collect();
    let old = before.attachments(&old_snap);
    let current = after.attachments(&snap);
    type Group = (Option<String>, BTreeSet<String>);
    let mut groups: BTreeMap<(&str, Option<usize>, bool), Group> = BTreeMap::new();
    let mut touched = changed.clone();
    for (id, entries) in old {
        let Some(new) = current.get(id) else {
            continue;
        };
        if entries.is_empty() || changed.contains(id) {
            continue;
        }
        for (i, entry) in entries.iter().enumerate() {
            let Some(first) = entry.sites.first() else {
                continue;
            };
            let next = new.get(i);
            if next.is_some_and(|a| a.ambiguous) {
                continue;
            }
            let sites = next.map_or(&[][..], |a| a.sites.as_slice());
            if sites.is_empty() {
                touched.insert(id);
                groups
                    .entry((first.file, None, false))
                    .or_default()
                    .1
                    .insert(id.into());
            }
            for (j, site) in sites.iter().enumerate() {
                if entry.sites.get(j).is_none_or(|p| p.text != site.text) {
                    touched.insert(id);
                    groups
                        .entry((site.file, Some(site.line), false))
                        .or_insert_with(|| (Some(preview(site.text)), BTreeSet::new()))
                        .1
                        .insert(id.into());
                }
            }
        }
    }
    let counterparts = old_snap.counterparts(&touched, &snap);
    for &id in &changed {
        let here = after.locations.get(id).filter(|_| snap.get(id).is_some());
        if let (true, Some(at)) = (
            counterparts.contains_key(id),
            here.or_else(|| before.locations.get(id)),
        ) {
            groups
                .entry((&at.file, here.map(|p| p.line), true))
                .or_default()
                .1
                .insert(id.into());
        }
    }
    if groups.is_empty() {
        return Ok(vec![]);
    }
    let deps = DependencyGraph::build(&snap);
    let mut notes = Vec::new();
    for ((file, line, record_change), (preview, records)) in groups {
        let mut by_passage: BTreeMap<(&str, usize), BTreeMap<String, usize>> = BTreeMap::new();
        for id in records.iter().filter(|_| !record_change) {
            for (dep, depth) in deps.all_dependents(id) {
                for site in current[dep.id.as_str()].iter().flat_map(|a| &a.sites) {
                    if site.file != file || Some(site.line) != line {
                        by_passage
                            .entry((site.file, site.line))
                            .or_default()
                            .entry(dep.id.clone())
                            .and_modify(|d| *d = (*d).min(depth))
                            .or_insert(depth);
                    }
                }
            }
        }
        let mut rests_on_passages: Vec<AffectedPassage> = by_passage
            .into_iter()
            .map(|((file, line), recs)| {
                let direct = recs.values().any(|&d| d == 1);
                let mut ordered: Vec<_> = recs.into_iter().collect();
                ordered.sort_by(|(a, da), (b, db)| {
                    (*da > 1, a.starts_with('^'), a).cmp(&(*db > 1, b.starts_with('^'), b))
                });
                AffectedPassage {
                    file: file.into(),
                    line,
                    direct,
                    records: ordered.into_iter().map(|(id, _)| id).collect(),
                }
            })
            .collect();
        rests_on_passages
            .sort_by(|a, b| (!a.direct, &a.file, a.line).cmp(&(!b.direct, &b.file, b.line)));
        let counterparts: BTreeSet<_> = records
            .iter()
            .filter_map(|id| counterparts.get(id.as_str()))
            .flatten()
            .map(|id| id.to_string())
            .collect();
        notes.push(EditNote {
            file: file.into(),
            line,
            removed: line.is_none(),
            record_change,
            counterparts: counterparts.into_iter().collect(),
            preview,
            records: records.into_iter().collect(),
            rests_on_passages,
        });
    }
    Ok(notes)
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
    let source_texts = &project.parsed.documents;
    let found = match revision {
        None => {
            validate_raw_maps(&project.parsed.maps, pack, Some(source_texts), None, None)
                .diagnostics
        }
        Some(revision) => {
            let before = revision.parsed;
            report.base = Some(CheckBase {
                reference: revision.reference,
                commit: revision.commit,
                unread_lines: before.errors.len(),
            });
            report.edit_notes = edit_notes(&project.parsed, &before)?;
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
                &project.parsed.maps,
                &context,
                pack,
                Some(source_texts),
                None,
                None,
            )
            .all_diagnostics
        }
    };
    let allowed = apply_allows(found, &project.parsed.maps, &project.parsed.allows);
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
    report.diagnostics = project
        .parsed
        .errors
        .iter()
        .map(unread)
        .chain(rows)
        .collect();
    Ok(Checked {
        pack,
        files: project.files.len(),
        records: project
            .parsed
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
    if !project.parsed.errors.is_empty() {
        return Err(Error::unread(&project.parsed.errors));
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
            let named = |w: &&String| *w != target && project.parsed.locations.contains_key(*w);
            let refs: Vec<_> = r.witness_ids.iter().filter(named).cloned().collect();
            let hash = allow_hash(&project.parsed.maps, target, &refs)
                .filter(|_| r.code != "suppression-stale");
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
