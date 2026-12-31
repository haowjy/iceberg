//! Everything wrong with a project or a store, and the warnings that an `@allow` can suppress.
use crate::drift::{chapter_state, find_chapter, freshness};
use crate::error::{Error, Result};
use crate::project::{parse_files, read_revision, Kb, Project};
use crate::spans::{verify, ProseSource};
use iceberg_core::*;
use serde_json::{json, Value};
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

fn row(kb: &Kb, d: &Diagnostic) -> CheckRow {
    let at = kb
        .project
        .as_ref()
        .and_then(|p| p.locations.get(&d.subject_id));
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

fn chapter(kb: &Kb, project: &Project, prose: &ProseSource, doc: &str) -> Result<ChapterCheck> {
    let state = chapter_state(project, prose, doc);
    let quotes = verify(kb, prose, Some(&[doc.into()]), false)?.findings;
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

/// Check the records, and for a text project compare them with git and with its chapters. What it finds is no error.
pub fn check(kb: &Kb, options: &Options) -> Result<Checked> {
    let pack = options.pack.unwrap_or(kb.pack);
    let validate = || validate_raw_maps(&kb.maps, pack, None, None, None).diagnostics;
    let mut report = CheckReport::default();
    let mut rows;
    if let Some(project) = &kb.project {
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
            None => validate(),
            Some(revision) => {
                let (before, unread) = parse_files(&revision.files);
                report.base = Some(CheckBase {
                    reference: revision.reference,
                    commit: revision.commit,
                    unread_lines: before.errors.len() + unread.len(),
                });
                let context = CommitContext {
                    max_provenance: if options.author {
                        Provenance::AuthorStated
                    } else {
                        Provenance::ModelInferred
                    },
                    allow_trust_override: options.author,
                    allow_anachrony_exemption: options.author,
                    ..Default::default()
                };
                validate_transaction(&before.maps, &kb.maps, &context, pack, None, None, None)
                    .all_diagnostics
            }
        };
        let allowed = apply_allows(found, &kb.maps, &project.allows);
        // An @allow that does not hold is a fault of its own line, not of the record it names.
        let refused = |d: &&Diagnostic| allowed.refused.iter().any(|r| r.diagnostic == **d);
        rows = allowed
            .active
            .iter()
            .filter(|d| !refused(d))
            .map(|d| row(kb, d))
            .collect::<Vec<_>>();
        rows.extend(allowed.refused.iter().map(|r| CheckRow {
            file: Some(r.allow.file.clone()),
            line: Some(r.allow.line),
            ..row(kb, &r.diagnostic)
        }));
        report.suppressed = allowed.suppressed;
        let prose = ProseSource::folder(&project.root)?;
        report.stamps = freshness(project, &prose)?;
        report.chapter = doc
            .map(|doc| chapter(kb, project, &prose, &doc))
            .transpose()?;
    } else {
        rows = validate().iter().map(|d| row(kb, d)).collect();
    }
    rows.sort_by(|a, b| {
        let key = |r: &CheckRow| (r.severity != "error", r.file.is_none());
        (key(a), &a.file, a.line).cmp(&(key(b), &b.file, b.line))
    });
    report.diagnostics = kb.unread().iter().map(unread).chain(rows).collect();
    Ok(Checked {
        pack,
        files: kb.project.as_ref().map_or(0, |p| p.files.len()),
        records: kb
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

    fn suppressed(&self, kb: &Kb) -> Value {
        let rows = self.report.suppressed.iter();
        rows.map(|s| json!({"allow": s.allow, "diagnostic": row(kb, &s.diagnostic)}))
            .collect()
    }

    pub fn json(&self, kb: &Kb, include_suppressed: bool) -> Value {
        let report = &self.report;
        let errors = self.errors();
        let mut out = json!({
            "ok": errors == 0, "pack": self.pack, "records": self.records, "error_count": errors,
            "warning_count": report.diagnostics.len() - errors, "diagnostics": report.diagnostics,
        });
        if errors > 0 {
            out["advice"] = json!(report.diagnostics[0].advice);
        }
        let Some(project) = &kb.project else {
            out["branch_id"] = json!(kb.branch);
            out["frontier"] = json!(kb.frontier);
            return out;
        };
        out["root"] = json!(project.root.to_string_lossy());
        out["files"] = json!(self.files);
        out["base"] = json!(report.base);
        out["stamps"] = json!(report.stamps);
        out["suppressed_count"] = report.suppressed.len().into();
        if include_suppressed {
            out["suppressed"] = self.suppressed(kb);
        }
        if let Some(chapter) = &report.chapter {
            out["chapter"] = json!(chapter);
        }
        out
    }

    pub fn text(&self, kb: &Kb, include_suppressed: bool) -> String {
        let report = &self.report;
        let mut lines: Vec<_> = report.diagnostics.iter().map(CheckRow::to_string).collect();
        if include_suppressed {
            lines.extend(report.suppressed.iter().map(AllowedDiagnostic::line));
        }
        if let Some(c) = &report.chapter {
            lines.push(format!(
                "{}: {}, {} paragraph(s)",
                c.doc_id, c.status, c.paragraphs
            ));
            lines.extend(c.lines());
        }
        let from = match &kb.project {
            Some(_) => {
                lines.push(report.base_line());
                format!("in {} file(s)", self.files)
            }
            None => format!("on branch {}", kb.branch),
        };
        if let Some(stamps) = &report.stamps {
            lines.push(stamps.line());
            let misplaced = stamps.misplaced.iter();
            lines.extend(misplaced.map(|at| {
                format!("{at}: this stamp counts for nothing; only one in CHAPTER.md.ikb does")
            }));
        }
        let errors = self.errors();
        if errors > 0 {
            lines.push("Each code and how to repair it: ikb skill show errors".into());
        }
        lines.push(format!(
            "{}: {} record(s) {from}, {errors} error(s), {} warning(s), {} suppressed",
            if errors == 0 { "OK" } else { "FAILED" },
            self.records,
            report.diagnostics.len() - errors,
            report.suppressed.len(),
        ));
        lines.join("\n")
    }
}

/// The warnings in force, each with the `@allow` that would suppress it, or those already suppressed.
pub fn warnings(kb: &Kb, options: &Options, suppressed: bool) -> Result<(Value, String)> {
    let project = kb.text()?;
    if !project.errors.is_empty() {
        return Err(Error::unread(&project.errors));
    }
    let checked = check(kb, options)?;
    let report = &checked.report;
    let mut lines = Vec::new();
    let mut out = json!({"ok": true, "base": report.base});
    if suppressed {
        out["suppressed"] = checked.suppressed(kb);
        for s in &report.suppressed {
            lines.push(s.line());
            lines.push(format!("  {}", row(kb, &s.diagnostic)));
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
                allow_hash(&kb.maps, target, &refs).filter(|_| r.code != "suppression-stale");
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
