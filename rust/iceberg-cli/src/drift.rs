//! Whether a chapter's notes were last reviewed against the prose as it stands.
//!
//! Each chapter's `@reviewed-at` stamp lives in a hidden `<!-- ikb` block at the end of that `.md` file.
//! It says that someone looked at those paragraphs, never that every fact in them was recorded:
//! word no output as if it did.
use crate::error::{Error, Result};
use crate::files::{lock, write_all, Edit};
use crate::project::{canonical, doc_id, in_folder, is_symlink, Project};
use crate::spans::{is_markdown, preview, ProseSource};
use iceberg_core::{
    allow_hash, normalize_paragraph_hash, paragraphs, scan_markdown, Paragraph, ParagraphChange,
    ReviewedAtDirective, StampCounts,
};
use serde_json::{json, Value};
use similar::{capture_diff_slices, Algorithm};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;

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

fn stamp_of<'a>(project: &'a Project, chapter: &str) -> Option<&'a ReviewedAtDirective> {
    project.stamps.iter().rev().find(|s| s.file == chapter)
}

/// A hash of what the chapter's records say, whatever their order or spacing.
fn records_digest(project: &Project, chapter: &str) -> String {
    let here = project
        .locations
        .iter()
        .filter(|(_, at)| at.file == chapter);
    let ids: Vec<_> = here.map(|(id, _)| id.clone()).collect();
    ids.split_first()
        .and_then(|(first, rest)| allow_hash(&project.maps, first, rest))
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

/// The status of every chapter that has hidden `<!-- ikb` blocks, a `@reviewed-at` stamp, or is in `story_dirs`,
/// or `None` if there is none.
pub fn freshness(project: &Project, prose: &ProseSource) -> Result<Option<StampCounts>> {
    let mut chapters: BTreeSet<String> = project.hidden_files.iter().cloned().collect();
    for stamp in &project.stamps {
        if is_markdown(&stamp.file) {
            chapters.insert(stamp.file.clone());
        }
    }
    let folders = &project.config.story_dirs;
    if !folders.is_empty() {
        let documents = prose.documents(&[])?;
        chapters.extend(documents.into_iter().filter(|d| in_folder(d, folders)));
    }
    chapters.retain(|doc| project.owns(doc));
    let misplaced = project.stamps.iter().filter(|s| !is_markdown(&s.file));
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
    if is_symlink(target) || is_symlink(&root.join(target)) {
        return Err(Error::new(
            format!("{} is a link", target.display()),
            "Name the file it leads to",
        ));
    }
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
            "Name a Markdown file",
        ));
    }
    Ok(doc)
}

fn is_stamp_line(line: &str) -> bool {
    let rest = line.trim_start().strip_prefix("@reviewed-at");
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

fn line_byte_range(text: &str, line_num: usize) -> Range<usize> {
    let mut start = 0usize;
    for (idx, chunk) in text.split_inclusive('\n').enumerate() {
        let end = start + chunk.len();
        if idx + 1 == line_num {
            return start..end;
        }
        start = end;
    }
    text.len()..text.len()
}

/// Update or append `@reviewed-at` inside a hidden `<!-- ikb` block at the end of a Markdown chapter,
/// leaving every other byte untouched.
pub(crate) fn with_stamp_in_md(doc: &str, text: &str, stamp: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let scan = scan_markdown(doc, text);
    let mut stamp_positions: Vec<(usize, usize)> = Vec::new();
    for (bi, block) in scan.hidden_blocks.iter().enumerate() {
        for (li, line) in block.lines.iter().enumerate() {
            if is_stamp_line(&text[line.range.clone()]) {
                stamp_positions.push((bi, li));
            }
        }
    }

    // Fast path: already a dedicated stamp-only hidden block at the end of the file -> replace only that line in place.
    if let [(bi, 0)] = stamp_positions.as_slice() {
        let block = &scan.hidden_blocks[*bi];
        if *bi + 1 == scan.hidden_blocks.len()
            && block.lines.len() == 1
            && text[block.byte_range.end..].trim().is_empty()
        {
            let range = &block.lines[0].range;
            return format!("{}{stamp}{}", &text[..range.start], &text[range.end..]);
        }
    }

    // Remove any existing @reviewed-at lines (and stamp-only blocks that held nothing else), preserving all other bytes.
    let mut removals: Vec<Range<usize>> = Vec::new();
    if !stamp_positions.is_empty() {
        for (bi, block) in scan.hidden_blocks.iter().enumerate() {
            let block_stamps: Vec<_> = stamp_positions
                .iter()
                .filter(|(b, _)| *b == bi)
                .map(|(_, l)| *l)
                .collect();
            if block_stamps.is_empty() {
                continue;
            }
            let only_stamps = block_stamps.len() == block.lines.len();
            if only_stamps {
                let first_line = line_byte_range(text, block.open_line);
                let last_line = line_byte_range(text, block.close_line);
                let whole_line_block = text[first_line.start..block.byte_range.start]
                    .trim()
                    .is_empty()
                    && text[block.byte_range.end..last_line.end].trim().is_empty();
                if whole_line_block {
                    let mut start = first_line.start;
                    let end = last_line.end;
                    // Drop a single blank separator line right before the removed block only if doing so won't merge paragraphs.
                    if block.open_line > 1 {
                        let prev = line_byte_range(text, block.open_line - 1);
                        let next_blank_or_eof = text[end..].trim().is_empty()
                            || text[end..]
                                .split_inclusive('\n')
                                .next()
                                .is_some_and(|l| l.trim().is_empty());
                        if text[prev.clone()].trim().is_empty() && next_blank_or_eof {
                            start = prev.start;
                        }
                    }
                    removals.push(start..end);
                } else {
                    removals.push(block.byte_range.clone());
                }
            } else {
                for li in block_stamps {
                    let line = &block.lines[li];
                    removals.push(line_byte_range(text, line.line));
                }
            }
        }
    }

    let cleaned = if removals.is_empty() {
        text.to_string()
    } else {
        removals.sort_by_key(|r| (r.start, r.end));
        let mut out = String::with_capacity(text.len());
        let mut cursor = 0usize;
        for r in removals {
            if r.start >= cursor {
                out.push_str(&text[cursor..r.start]);
                cursor = r.end;
            }
        }
        out.push_str(&text[cursor..]);
        out
    };

    let block = format!("<!-- ikb{newline}{stamp}{newline}-->{newline}");
    let double = format!("{newline}{newline}");
    if cleaned.is_empty() {
        block
    } else if cleaned.ends_with(&double) {
        format!("{cleaned}{block}")
    } else if cleaned.ends_with('\n') {
        format!("{cleaned}{newline}{block}")
    } else {
        format!("{cleaned}{newline}{newline}{block}")
    }
}

/// Record in a hidden `<!-- ikb` block at the end of the chapter that its notes were reviewed against the prose as it is now.
///
/// Prose that changed while the chapter's records did not is refused unless the caller says, with `unchanged`,
/// that they read it and nothing needs recording: otherwise a stamp could be renewed without anyone looking.
pub fn stamp(root: &Path, chapter: &Path, page: Option<i64>, unchanged: bool) -> Result<Value> {
    let _lock = lock(root)?;
    let project = Project::open(root)?.readable()?;
    let doc = find_chapter(&project, chapter)?;
    let path = root.join(&doc);
    if is_symlink(&path) || !project.config.is_kb_file(&doc) {
        return Err(Error::new(
            format!("{doc} would not be read as part of the project"),
            "Use a regular file outside hidden folders and exclude in iceberg.toml",
        ));
    }
    let old = project.file_bytes.get(&doc).cloned().ok_or_else(|| {
        Error::new(
            format!("Cannot read {doc}"),
            "Check the path and permissions",
        )
    })?;
    let text = std::str::from_utf8(&old).map_err(|_| {
        Error::new(
            format!("{doc} is not UTF-8 text"),
            format!("Save {doc} as UTF-8"),
        )
    })?;
    let live = paragraphs(text);
    let last = stamp_of(&project, &doc);
    let diff = match last {
        Some(prev) => changes(&prev.paragraphs, &live),
        None => vec![],
    };
    let records = records_digest(&project, &doc);
    let reviewed = last.is_some_and(|l| l.records.as_ref().is_some_and(|r| *r != records));
    if last.is_some() && !diff.is_empty() && !reviewed && !unchanged {
        return Err(Error::failed(
            format!("{doc} changed since its last stamp, and no record in {doc} did"),
            format!(
                "Read the changed paragraphs and record what they change in {doc}, then stamp again; if they change \
                 nothing, pass --unchanged"
            ),
            json!({"doc_id": doc, "changes": diff}),
        ));
    }
    let page = page.or(last.and_then(|l| l.page));
    let labels: Vec<_> = live
        .iter()
        .map(|p| format!("{}:{}", p.label, p.hash))
        .collect();
    let mut stamp = "@reviewed-at".to_string();
    if let Some(page) = page {
        stamp += &format!(" page={page}");
    }
    stamp += &format!(" records={records} paragraphs=[{}]", labels.join(", "));
    let new = with_stamp_in_md(&doc, text, &stamp).into_bytes();
    if old != new {
        write_all(&[Edit {
            path,
            old: Some(old),
            new,
        }])?;
    }
    Ok(json!({
        "ok": true, "doc_id": doc, "first": last.is_none(), "page": page, "records": records,
        "paragraphs": live.len(), "changes": diff,
    }))
}
