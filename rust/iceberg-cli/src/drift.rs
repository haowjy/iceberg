//! Whether a chapter's notes were last reviewed against the prose as it stands.
//!
//! The notes of `story/ch03.md` are in `story/ch03.md.ikb`, and so is their `@reviewed-at` stamp. It says that someone
//! looked at those paragraphs, never that every fact in them was recorded: word no output as if it did.
use crate::error::{at, Error, Result};
use crate::files::{lock, write_all, Edit};
use crate::project::{canonical, doc_id, in_folder, is_symlink, Kb, Project, Source};
use crate::spans::{is_markdown, preview, ProseSource};
use iceberg_core::{
    allow_hash, normalize_paragraph_hash, ParagraphChange, ReviewedAtDirective, StampCounts,
};
use serde_json::{json, Value};
use similar::{capture_diff_slices, Algorithm};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, PartialEq)]
pub struct Paragraph {
    pub label: String,
    pub line: usize,
    pub hash: String,
    pub text: String,
}

/// The paragraphs a reader sees. A comment changes nothing, wherever it is put.
pub fn paragraphs(text: &str) -> Vec<Paragraph> {
    // A removed comment leaves \0, so a line that held nothing else is dropped and does not split its paragraph, and
    // \x01 for each of its line breaks, which keeps the line numbers right.
    let text = text.replace("\r\n", "\n");
    let mut shown = String::new();
    let mut rest = text.as_str();
    while let Some((before, comment)) = rest.split_once("<!--") {
        let Some((comment, after)) = comment.split_once("-->") else {
            break;
        };
        shown += before;
        shown += "\0";
        shown += &"\x01".repeat(comment.matches('\n').count());
        rest = after;
    }
    shown += rest;

    let mut found = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let (mut start, mut number) = (0, 1);
    for raw in shown.split('\n').chain([""]) {
        let line = raw.replace(['\0', '\x01'], "");
        if !line.trim().is_empty() {
            if lines.is_empty() {
                start = number;
            }
            lines.push(line);
        } else if !raw.contains('\0') && !lines.is_empty() {
            let body = std::mem::take(&mut lines).join("\n");
            found.push(Paragraph {
                label: format!("p{}", found.len() + 1),
                line: start,
                hash: normalize_paragraph_hash(&body),
                text: body.split_whitespace().collect::<Vec<_>>().join(" "),
            });
        }
        number += 1 + raw.matches('\x01').count();
    }
    found
}

/// What was edited, added and removed since a stamp, which holds labels and hashes but no text.
fn changes(old: &[(String, String)], new: &[Paragraph]) -> Vec<ParagraphChange> {
    let row =
        |change: &str, was: Option<&(String, String)>, now: Option<&Paragraph>| ParagraphChange {
            change: change.into(),
            was: was.map(|(label, _)| label.clone()),
            now: now.map(|p| p.label.clone()),
            line: now.map(|p| p.line),
            preview: now.map(|p| preview(&p.text)),
        };
    let was: Vec<_> = old.iter().map(|(_, hash)| hash.as_str()).collect();
    let now: Vec<_> = new.iter().map(|p| p.hash.as_str()).collect();
    let mut changes = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, &was, &now) {
        let (tag, a, b) = op.as_tag_tuple();
        if tag == similar::DiffTag::Equal {
            continue;
        }
        let (old, new) = (&old[a], &new[b]);
        let both = old.len().min(new.len());
        changes.extend(
            old.iter()
                .zip(new)
                .map(|(a, b)| row("edited", Some(a), Some(b))),
        );
        changes.extend(old[both..].iter().map(|a| row("removed", Some(a), None)));
        changes.extend(new[both..].iter().map(|b| row("added", None, Some(b))));
    }
    changes
}

fn sidecar_of(chapter: &str) -> String {
    format!("{chapter}.ikb")
}

/// The chapter a file holds the notes of, if it is named as one that does.
fn chapter_of(sidecar: &str) -> Option<&str> {
    sidecar.strip_suffix(".ikb").filter(|c| is_markdown(c))
}

fn stamp_of<'a>(project: &'a Project, chapter: &str) -> Option<&'a ReviewedAtDirective> {
    let sidecar = sidecar_of(chapter);
    project.stamps.iter().rev().find(|s| s.file == sidecar)
}

/// A hash of what the chapter's notes say, whatever their order or spacing.
fn records_digest(kb: &Kb, project: &Project, chapter: &str) -> String {
    let sidecar = sidecar_of(chapter);
    let here = project
        .locations
        .iter()
        .filter(|(_, at)| at.file == sidecar);
    let ids: Vec<_> = here.map(|(id, _)| id.clone()).collect();
    ids.split_first()
        .and_then(|(first, rest)| allow_hash(&kb.maps, first, rest))
        .unwrap_or_else(|| normalize_paragraph_hash(""))
}

pub struct ChapterState {
    /// `current`, `stale`, `unstamped` or `missing`.
    pub status: &'static str,
    pub live: Vec<Paragraph>,
    pub changes: Vec<ParagraphChange>,
}

pub fn chapter_state(project: &Project, prose: &ProseSource, chapter: &str) -> ChapterState {
    let live = prose.load(chapter).map(|text| paragraphs(&text));
    let (status, live, changes) = match (live, stamp_of(project, chapter)) {
        (Err(_), _) => ("missing", vec![], vec![]),
        (Ok(live), None) => ("unstamped", live, vec![]),
        (Ok(live), Some(stamp)) => {
            let changes = changes(&stamp.paragraphs, &live);
            let status = if changes.is_empty() {
                "current"
            } else {
                "stale"
            };
            (status, live, changes)
        }
    };
    ChapterState {
        status,
        live,
        changes,
    }
}

/// The status of every chapter that has notes of its own or is in `story_dirs`, or `None` if there is none.
pub fn freshness(project: &Project, prose: &ProseSource) -> Result<Option<StampCounts>> {
    let sidecars = project.files.iter().filter_map(|doc| chapter_of(doc));
    let mut chapters: BTreeSet<String> = sidecars.map(str::to_string).collect();
    let folders = &project.config.story_dirs;
    if !folders.is_empty() {
        let documents = prose.documents(&[])?;
        chapters.extend(documents.into_iter().filter(|d| in_folder(d, folders)));
    }
    chapters.retain(|doc| project.owns(doc));
    let misplaced = project
        .stamps
        .iter()
        .filter(|s| chapter_of(&s.file).is_none());
    let mut counts = StampCounts {
        total: chapters.len(),
        current: vec![],
        stale: vec![],
        unstamped: vec![],
        missing: vec![],
        misplaced: misplaced
            .map(|s| format!("{}:{}", s.file, s.line))
            .collect(),
    };
    if chapters.is_empty() && counts.misplaced.is_empty() {
        return Ok(None);
    }
    for chapter in chapters {
        let group = match chapter_state(project, prose, &chapter).status {
            "current" => &mut counts.current,
            "stale" => &mut counts.stale,
            "unstamped" => &mut counts.unstamped,
            _ => &mut counts.missing,
        };
        group.push(chapter);
    }
    Ok(Some(counts))
}

/// The root-relative name of a chapter given by a path from here or from the project folder.
pub fn find_chapter(project: &Project, target: &Path) -> Result<String> {
    let root = &project.root;
    let file = |path: &Path| canonical(path).ok().filter(|p| p.is_file());
    let path = file(target).or_else(|| file(&root.join(target)));
    let doc = path
        .as_deref()
        .and_then(|p| p.strip_prefix(root).ok())
        .map(doc_id);
    let doc = doc.ok_or_else(|| {
        Error::new(
            format!(
                "No file {:?} in {}",
                target.display().to_string(),
                root.display()
            ),
            "Name a Markdown chapter inside the project folder",
        )
    })?;
    if !project.owns(&doc) {
        return Err(Error::new(
            format!("{doc} is outside this project"),
            "Check the project root and exclude list",
        ));
    }
    if !is_markdown(&doc) {
        return Err(Error::new(
            format!("{doc} is not a chapter"),
            "Name the Markdown file, not its .ikb file",
        ));
    }
    Ok(doc)
}

/// The sidecar with `stamp` as its first line and no other.
fn with_stamp(text: &str, stamp: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let is_stamp = |line: &str| {
        let rest = line.trim_start().strip_prefix("@reviewed-at");
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
    };
    // Like the DSL parser, split only at LF: U+2028 can be part of a JSON string.
    let kept: Vec<_> = text.split('\n').filter(|line| !is_stamp(line)).collect();
    format!("{stamp}{newline}{}", kept.join("\n"))
}

/// Record in the chapter's `.ikb` file that its notes were reviewed against the prose as it is now.
///
/// Prose that changed while the notes did not is refused unless the caller says, with `unchanged`, that they read it
/// and nothing needs recording: otherwise a stamp could be renewed without anyone looking.
pub fn stamp(source: &Source, chapter: &Path, page: Option<i64>, unchanged: bool) -> Result<Value> {
    let root = source.open("main")?.text()?.root.clone();
    let _lock = lock(&root)?;
    // Read again, now that no other stamp can come between.
    let kb = source.open("main")?.readable()?;
    let project = kb.text()?;
    let doc = find_chapter(project, chapter)?;
    let name = sidecar_of(&doc);
    let path = root.join(&name);
    if is_symlink(&path) || !project.config.is_kb_file(&name) {
        return Err(Error::new(
            format!("{name} would not be read as part of the project"),
            "Use a regular file outside hidden folders and exclude in iceberg.toml",
        ));
    }
    let state = chapter_state(project, &ProseSource::folder(&root)?, &doc);
    if state.status == "missing" {
        return Err(Error::new(
            format!("{doc} is not UTF-8 text"),
            format!("Save {doc} as UTF-8"),
        ));
    }
    let last = stamp_of(project, &doc);
    let records = records_digest(&kb, project, &doc);
    let reviewed = last.is_some_and(|l| l.records.as_ref().is_some_and(|r| *r != records));
    if last.is_some() && !state.changes.is_empty() && !reviewed && !unchanged {
        return Err(Error::failed(
            format!("{doc} changed since its last stamp, and no record in {name} did"),
            format!(
                "Read the changed paragraphs and record what they change in {name}, then stamp again; if they change \
                 nothing, pass --unchanged"
            ),
            json!({"doc_id": doc, "changes": state.changes}),
        ));
    }
    let page = page.or(last.and_then(|l| l.page));
    let labels: Vec<_> = state
        .live
        .iter()
        .map(|p| format!("{}:{}", p.label, p.hash))
        .collect();
    let mut stamp = "@reviewed-at".to_string();
    if let Some(page) = page {
        stamp += &format!(" page={page}");
    }
    stamp += &format!(" records={records} paragraphs=[{}]", labels.join(", "));
    let old = path
        .exists()
        .then(|| at(&path, std::fs::read(&path)))
        .transpose()?;
    let text = String::from_utf8_lossy(old.as_deref().unwrap_or_default());
    let new = with_stamp(&text, &stamp).into_bytes();
    if old.as_ref() != Some(&new) {
        write_all(&[Edit { path, old, new }])?;
    }
    Ok(json!({
        "ok": true, "doc_id": doc, "sidecar": name, "first": last.is_none(), "page": page, "records": records,
        "paragraphs": state.live.len(), "changes": state.changes,
    }))
}
