//! Whether the quotes on records are still in the prose.
//!
//! Offsets count characters of the raw text, or UTF-16 units in a Flow block (`block_id` set), as in `iceberg_core`.
use crate::error::{Error, Result};
use crate::project::{canonical, doc_id, entries, extension, Project};
use iceberg_core::schema::{Record, SourceSpan, Status};
use iceberg_core::{
    dependents, paragraphs_with_ranges, snapshot, strip_comments, QueryContext, Snapshot, Strings,
};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use similar::{capture_diff_slices, Algorithm, DiffOp, TextDiff};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

/// How many copies of a quote to look for, and how many passages to compare it with.
const CANDIDATES: usize = 5;
const MAX_DIFF: usize = 2000;
/// Share of a quote's words a passage must keep, in order, to count as the edited version of it.
const SAME_PASSAGE: f64 = 0.6;

/// The live text, or the reason there is none.
type Prose = std::result::Result<Rc<str>, &'static str>;

/// Live prose: the files under a folder, or texts keyed `doc_id`, `doc_id:block_id` or `block_id`. Each is read at most
/// once, so make a new source for each request.
pub struct ProseSource {
    from: From,
    loaded: RefCell<HashMap<String, Prose>>,
}

enum From {
    Folder(PathBuf),
    Texts(Strings),
}

pub fn is_markdown(doc: &str) -> bool {
    matches!(extension(doc).as_str(), "md" | "markdown")
}

/// The file a document ID names, wherever its links lead, unless that is outside `root` or in a hidden folder.
fn resolve(root: &Path, doc: &str) -> Option<PathBuf> {
    let hidden = |path: &Path| path.iter().any(|p| p.to_string_lossy().starts_with('.'));
    let inside = Path::new(doc).components().all(|part| match part {
        Component::Normal(name) => !name.to_string_lossy().starts_with('.'),
        Component::CurDir => true,
        _ => false,
    });
    if !inside {
        return None;
    }
    let path = root.join(doc);
    match canonical(&path) {
        Ok(path) => path
            .strip_prefix(root)
            .is_ok_and(|p| !hidden(p))
            .then_some(path),
        // Nothing is there. Say so only if it would have been inside.
        Err(_) => {
            let parent = path.ancestors().skip(1).find_map(|p| canonical(p).ok())?;
            let inside = parent.strip_prefix(root).is_ok_and(|p| !hidden(p));
            (inside && !doc.contains('\0')).then(|| root.join(doc))
        }
    }
}

impl ProseSource {
    fn new(from: From) -> Self {
        let loaded = Default::default();
        Self { from, loaded }
    }
    pub fn folder(root: &Path) -> Result<Self> {
        Ok(Self::new(From::Folder(crate::error::at(
            root,
            canonical(root),
        )?)))
    }
    /// Folder source pre-populated with files already read by `Project::open`.
    pub fn folder_with_cache(root: &Path, cached: &BTreeMap<String, Vec<u8>>) -> Result<Self> {
        let source = Self::folder(root)?;
        let mut loaded = source.loaded.borrow_mut();
        for (doc, raw) in cached {
            if is_markdown(doc) {
                let entry: Prose = match std::str::from_utf8(raw) {
                    Ok(text) => Ok(text.into()),
                    Err(_) => Err("unreadable"),
                };
                loaded.insert(doc.clone(), entry);
            }
        }
        drop(loaded);
        Ok(source)
    }
    pub fn texts(texts: Strings) -> Self {
        Self::new(From::Texts(texts))
    }

    /// One spelling per file: `./a.md` and a link inside the folder to `a.md` are both `a.md`.
    fn key(&self, doc: &str) -> String {
        let From::Folder(root) = &self.from else {
            return doc.into();
        };
        let path = resolve(root, doc);
        let inside = path.as_deref().and_then(|p| p.strip_prefix(root).ok());
        inside.map_or_else(|| doc.into(), doc_id)
    }

    pub fn load(&self, doc: &str) -> Prose {
        let key = self.key(doc);
        let mut loaded = self.loaded.borrow_mut();
        let read = || match &self.from {
            From::Texts(texts) => texts
                .get(doc)
                .map(|t| t.as_str().into())
                .ok_or("doc_missing"),
            From::Folder(root) => {
                let path = resolve(root, doc).ok_or("outside_root")?;
                if !path.is_file() {
                    return Err("doc_missing");
                }
                let text = std::fs::read_to_string(path).map_err(|_| "unreadable")?;
                Ok(text.into())
            }
        };
        loaded.entry(key).or_insert_with(read).clone()
    }

    /// Reader-visible prose for a document (HTML comments stripped via `iceberg_core::strip_comments`).
    pub fn load_clean(&self, doc: &str) -> Prose {
        self.load(doc).map(|text| {
            if text.contains("<!--") {
                Rc::<str>::from(strip_comments(&text))
            } else {
                text
            }
        })
    }

    /// The document or Flow block a span points into. Whole-file Markdown spans are checked against
    /// reader-visible prose (HTML comments stripped) so a hidden `<!-- ikb` block never matches its own quote.
    fn load_span(&self, span: &SourceSpan) -> Prose {
        let Some(block) = &span.block_id else {
            return self.load_clean(&span.doc_id);
        };
        match &self.from {
            From::Folder(_) => self.load(&span.doc_id).and(Err("block_missing")),
            From::Texts(_) => {
                let key = self.block_key(span, block);
                self.load(&key).map_err(|_| "block_missing")
            }
        }
    }

    fn block_key(&self, span: &SourceSpan, block: &str) -> String {
        let whole = format!("{}:{block}", span.doc_id);
        match &self.from {
            From::Texts(texts) if !texts.contains_key(&whole) => block.into(),
            _ => whole,
        }
    }

    /// Every document: the visible Markdown files under the folder, or each text that is no block.
    pub fn documents(&self, spans: &[(&Record, usize, &SourceSpan)]) -> Result<BTreeSet<String>> {
        let From::Folder(root) = &self.from else {
            let From::Texts(texts) = &self.from else {
                unreachable!()
            };
            let blocks: HashSet<_> = spans
                .iter()
                .filter_map(|(.., s)| Some(self.block_key(s, s.block_id.as_ref()?)))
                .collect();
            return Ok(texts
                .keys()
                .filter(|k| !blocks.contains(*k))
                .cloned()
                .collect());
        };
        let mut found = BTreeSet::new();
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in entries(&folder)? {
                let path = entry.path();
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    folders.push(path);
                    continue;
                }
                let doc = doc_id(path.strip_prefix(root).unwrap());
                if is_markdown(&doc) && resolve(root, &doc).is_some_and(|p| p.is_file()) {
                    found.insert(self.key(&doc));
                }
            }
        }
        Ok(found)
    }
}

/// The paragraph byte ranges as a reader sees them (single owner in `iceberg_core`).
fn paragraph_ranges(text: &str) -> Vec<Range<usize>> {
    paragraphs_with_ranges(text)
        .into_iter()
        .map(|(_, range)| range)
        .collect()
}

/// Written without spaces between words, so each character counts as one.
fn unspaced(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{2E80}'..='\u{2FDF}'
        | '\u{3005}'..='\u{3007}' | '\u{3021}'..='\u{3029}' | '\u{3041}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}'
        | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{FF66}'..='\u{FF9D}'
        | '\u{20000}'..='\u{3FFFF}')
}

fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut open = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        let single = unspaced(c) && c.is_alphanumeric();
        if single || !(c.is_alphanumeric() || c == '_') {
            open = false;
        }
        if single {
            words.push(c.into());
        } else if c.is_alphanumeric() || c == '_' {
            if !open {
                words.push(String::new());
            }
            words.last_mut().unwrap().push(c);
            open = true;
        }
    }
    words
}

fn counted(words: &[String]) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in words {
        *counts.entry(word.as_str()).or_default() += 1;
    }
    counts
}

/// The passage that looks like an edited version of `quote`.
fn nearest(text: &str, quote: &str) -> Option<Range<usize>> {
    let want = words(quote);
    let width = paragraph_ranges(quote).len();
    if want.is_empty() || width == 0 {
        return None;
    }
    let counts = counted(&want);
    let need = SAME_PASSAGE * want.len() as f64;
    let mut likely: Vec<(usize, Range<usize>, Vec<String>)> = paragraph_ranges(text)
        .windows(width)
        .filter_map(|window| {
            let at = window[0].start..window[width - 1].end;
            let found = words(&text[at.clone()]);
            let live = counted(&found);
            let shared = counts
                .iter()
                .map(|(word, n)| *n.min(live.get(word).unwrap_or(&0)))
                .sum();
            (shared as f64 >= need).then_some((shared, at, found))
        })
        .collect();
    likely.sort_by_key(|(shared, at, _)| (std::cmp::Reverse(*shared), at.start));
    let mut best = (need, 0.0);
    let mut nearest = None;
    // Word order is the slow part to compare, so compare it for the likeliest passages only.
    for (_, at, found) in likely.into_iter().take(CANDIDATES) {
        let same: Vec<_> = capture_diff_slices(Algorithm::Myers, &want, &found)
            .into_iter()
            .filter_map(|op| match op {
                DiffOp::Equal { len, .. } => Some(len),
                _ => None,
            })
            .collect();
        // Lone common words line up in any long paragraph; runs of two do not.
        let runs: usize = same.iter().filter(|n| **n > 1).sum();
        let ratio = 2.0 * same.iter().sum::<usize>() as f64 / (want.len() + found.len()) as f64;
        if (runs as f64, ratio) > best {
            best = (runs as f64, ratio);
            nearest = Some(at);
        }
    }
    nearest
}

/// Where text breaks for a diff: after a sentence and its closing quotes, and at each line break.
fn sentences(text: &str) -> Vec<String> {
    let mut found = vec![String::new()];
    let mut chars = text.chars().peekable();
    // What ended a sentence that a space, or in Chinese and Japanese nothing, may still have to confirm.
    let mut ended: Option<char> = None;
    while let Some(c) = chars.next() {
        if c == '\n' {
            found.push(String::new());
            ended = None;
            continue;
        }
        let wide = |c: char| matches!(c, '。' | '！' | '？');
        let last = found.last_mut().unwrap();
        if ended.is_some() && c.is_whitespace() {
            found.push(String::new());
            ended = None;
            continue;
        }
        last.push(c);
        if wide(c) || matches!(c, '.' | '!' | '?' | '…') {
            ended = Some(c);
        } else if !matches!(c, '"' | '\'' | '”' | '’' | '»' | ')' | '」' | '』') {
            ended = None;
        }
        let closes = chars
            .peek()
            .is_some_and(|c| matches!(c, '」' | '』' | '”' | '’'));
        if ended.is_some_and(wide) && !closes {
            found.push(String::new());
            ended = None;
        }
    }
    found.retain(|s| !s.trim().is_empty());
    found
}

fn diff(old: &str, new: &str) -> String {
    let (old, new) = (sentences(old), sentences(new));
    let old: Vec<_> = old.iter().map(String::as_str).collect();
    let new: Vec<_> = new.iter().map(String::as_str).collect();
    let diff = TextDiff::from_slices(&old, &new);
    let mut unified = diff.unified_diff();
    let text = unified
        .context_radius(1)
        .missing_newline_hint(false)
        .header("recorded", "live")
        .to_string();
    match text.char_indices().nth(MAX_DIFF) {
        Some((cut, _)) => format!("{}\n…", &text[..cut]),
        None => text.trim_end().into(),
    }
}

fn sha(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// The size of a text in the units its spans count.
fn size(text: &str, utf16: bool) -> i64 {
    if utf16 {
        text.encode_utf16().count() as i64
    } else {
        text.chars().count() as i64
    }
}

/// The first few exact copies of a quote, overlapping ones included.
fn copies(text: &str, quote: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..]
        .find(quote)
        .filter(|_| found.len() < CANDIDATES)
    {
        let start = from + i;
        found.push(start..start + quote.len());
        from = start + quote.chars().next().map_or(1, char::len_utf8);
    }
    found
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Anchor {
    pub start: i64,
    pub end: i64,
    pub sha256: String,
}

fn anchor(text: &str, at: &Range<usize>, utf16: bool) -> Anchor {
    let start = size(&text[..at.start], utf16);
    let exact = &text[at.clone()];
    Anchor {
        start,
        end: start + size(exact, utf16),
        sha256: sha(exact),
    }
}

#[derive(Debug, Default, PartialEq)]
struct Check {
    /// `clean`, `drifted`, `orphaned` or `unverifiable`.
    status: &'static str,
    reason: &'static str,
    ranges: Vec<Range<usize>>,
    /// `suggested_anchor`, `candidates` or `diff`.
    detail: Map<String, Value>,
}

impl Check {
    fn new(
        status: &'static str,
        reason: &'static str,
        ranges: impl IntoIterator<Item = Range<usize>>,
    ) -> Self {
        let ranges = ranges.into_iter().collect();
        let detail = Map::new();
        Self {
            status,
            reason,
            ranges,
            detail,
        }
    }
    fn with(mut self, key: &str, value: impl Serialize) -> Self {
        self.detail.insert(key.into(), json!(value));
        self
    }
}

/// Find a span's text. A quote is enough: offsets only choose between copies of it.
fn check_span(prose: &Prose, span: &SourceSpan) -> Check {
    let text: &str = match prose {
        Ok(text) => text,
        Err("unreadable") => return Check::new("unverifiable", "unreadable", None),
        Err(reason) => return Check::new("orphaned", reason, None),
    };
    let utf16 = span.block_id.is_some();
    let quote = span.quote.as_deref().filter(|q| !q.is_empty());
    let hits = quote.map(|q| copies(text, q)).unwrap_or_default();
    let hashed = |t: &str| span.sha256.as_ref().is_none_or(|s| *s == sha(t));
    if quote.is_some_and(|q| !hashed(q)) {
        return Check::new("drifted", "quote_hash_mismatch", hits);
    }
    // The offsets it has now are suggested when the span lacks them.
    let clean = |at: Range<usize>| {
        let now = anchor(text, &at, utf16);
        let moved = (span.start, span.end) != (Some(now.start), Some(now.end));
        let check = Check::new("clean", "", Some(at));
        if moved {
            check.with("suggested_anchor", now)
        } else {
            check
        }
    };

    let mut reason = "text_changed";
    let mut live = None;
    if let (Some(start), Some(end)) = (span.start, span.end) {
        let first = span.byte_at(text, start);
        match (first, span.byte_at(text, end)) {
            (Ok(a), Ok(b)) if a <= b => {
                let exact = &text[a..b];
                if quote.is_none() && span.sha256.is_none() {
                    return Check::new("unverifiable", "no_quote_or_hash", Some(a..b))
                        .with("suggested_anchor", anchor(text, &(a..b), utf16));
                }
                if quote.is_none_or(|q| q == exact) && hashed(exact) {
                    return Check::new("clean", "", Some(a..b));
                }
                live = Some(a..b);
            }
            (_, Err((_, why))) if why == "out_of_range" => reason = why,
            (Err((_, why)), _) | (_, Err((_, why))) => reason = why,
            _ => reason = "out_of_range",
        }
        if let Some(quote) = quote.filter(|_| !hits.is_empty()) {
            let start = first.unwrap_or_else(|(at, _)| at);
            // The nearest copy may come after the few in `hits`.
            let nearest = text
                .match_indices(quote)
                .min_by_key(|&(at, _)| (at.abs_diff(start), at))
                .unwrap()
                .0;
            return clean(nearest..nearest + quote.len());
        }
    } else if quote.is_none() {
        return Check::new("unverifiable", "no_offsets_or_quote", None);
    } else if let [at] = &hits[..] {
        return clean(at.clone());
    } else if !hits.is_empty() {
        let candidates: Vec<_> = hits.iter().map(|at| anchor(text, at, utf16)).collect();
        return Check::new("unverifiable", "quote_not_unique", hits).with("candidates", candidates);
    }

    // The recorded text is gone. Show what replaced it when something recognisably did.
    let near = quote.and_then(|q| nearest(text, q));
    if near.is_none() && span.start.is_none() && span.sha256.is_none() && !utf16 {
        return Check::new("orphaned", "quote_missing", None);
    }
    let at = near.or(live);
    let now = match &at {
        Some(at) => Some(&text[at.clone()]),
        None => utf16.then_some(text),
    };
    let check = Check::new("drifted", reason, at);
    match (quote, now) {
        (Some(quote), Some(now)) => check.with("diff", diff(quote, now)),
        _ => check,
    }
}

/// Where a span's text is in the live prose, and whether it still reads as recorded.
pub fn locate(source: &ProseSource, span: &SourceSpan) -> Value {
    let prose = source.load_span(span);
    locate_in(&prose, span)
}

/// Like `locate`, over comment-stripped reader prose (so hidden comments never change offsets or status).
pub fn locate_clean(source: &ProseSource, span: &SourceSpan) -> Value {
    let prose = source
        .load_span(span)
        .map(|text| Rc::<str>::from(strip_comments(&text)));
    locate_in(&prose, span)
}

fn locate_in(prose: &Prose, span: &SourceSpan) -> Value {
    let check = check_span(prose, span);
    let found: Vec<_> = check
        .ranges
        .iter()
        .map(|at| {
            let at = anchor(prose.as_deref().unwrap(), at, span.block_id.is_some());
            json!({"start": at.start, "end": at.end})
        })
        .collect();
    json!({"status": check.status, "reason": check.reason, "found_at": found})
}

/// One span that is not clean, or a clean one whose offsets could be updated.
#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub record_id: String,
    pub span_index: usize,
    pub doc_id: String,
    pub block_id: Option<String>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub quote: Option<String>,
    pub status: &'static str,
    pub reason: &'static str,
    #[serde(flatten)]
    pub detail: Map<String, Value>,
}

#[derive(Debug, Serialize)]
pub struct Verified {
    pub ok: bool,
    pub counts: BTreeMap<&'static str, usize>,
    pub findings: Vec<Finding>,
    pub anchor_suggestions: Vec<Finding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub untracked: Option<Vec<Value>>,
}

/// Committed and tentative records. Only a committed record retires the one it supersedes, so a tentative replacement
/// cannot hide a committed record's spans from a check.
fn live_snapshot(project: &Project) -> Result<Snapshot> {
    let q = QueryContext {
        include_tentative: true,
        include_superseded: true,
        ..Default::default()
    };
    let mut snap = snapshot(&project.maps, &q)?;
    let committed = snap
        .records
        .values()
        .filter(|r| r.canon_status == Status::Committed);
    let retired: HashSet<_> = committed.filter_map(|r| r.supersedes.clone()).collect();
    snap.records.retain(|id, _| !retired.contains(id));
    Ok(snap)
}

/// Check every span of every live record, or those in `docs`. A quote may move freely.
pub fn verify(
    project: &Project,
    source: &ProseSource,
    docs: Option<&[String]>,
    report_untracked: bool,
) -> Result<Verified> {
    let snap = live_snapshot(project)?;
    let mut linked: Vec<_> = snap
        .records
        .values()
        .flat_map(|r| {
            r.spans
                .iter()
                .enumerate()
                .map(move |(i, span)| (r, i, span))
        })
        .collect();
    let mut documents = BTreeSet::new();
    if report_untracked {
        documents = source.documents(&linked)?;
    }
    if let Some(docs) = docs {
        let scope: BTreeSet<_> = docs.iter().map(|d| source.key(d)).collect();
        linked.retain(|(.., span)| scope.contains(&source.key(&span.doc_id)));
        let named: HashSet<_> = linked.iter().map(|(.., s)| source.key(&s.doc_id)).collect();
        let unknown = |d: &&String| !named.contains(*d) && source.load(d).is_err();
        let unknown: Vec<_> = scope.iter().filter(unknown).cloned().collect();
        if !unknown.is_empty() {
            return Err(Error::new(
                format!("No prose and no spans for: {}", unknown.join(", ")),
                "Name documents by their path from the manuscript folder",
            ));
        }
        documents = scope;
    }

    let mut result = Verified {
        ok: true,
        counts: ["clean", "drifted", "orphaned", "unverifiable"]
            .map(|s| (s, 0))
            .into(),
        findings: vec![],
        anchor_suggestions: vec![],
        untracked: None,
    };
    let mut ranges: HashMap<String, Vec<Range<usize>>> = HashMap::new();
    for (r, span_index, span) in linked {
        let check = check_span(&source.load_span(span), span);
        *result.counts.get_mut(check.status).unwrap() += 1;
        if span.block_id.is_none() {
            ranges
                .entry(source.key(&span.doc_id))
                .or_default()
                .extend(check.ranges);
        }
        let mut finding = Finding {
            record_id: r.id.clone(),
            span_index,
            doc_id: span.doc_id.clone(),
            block_id: span.block_id.clone(),
            start: span.start,
            end: span.end,
            quote: span.quote.clone(),
            status: check.status,
            reason: check.reason,
            detail: check.detail,
        };
        if check.status == "clean" {
            if !finding.detail.is_empty() {
                result.anchor_suggestions.push(finding);
            }
            continue;
        }
        if check.status != "unverifiable" {
            let rests = dependents(&snap, &r.id);
            let found = rests
                .snapshot
                .records
                .values()
                .filter(|x| x.is_node() || x.map() != "edges");
            let ids: Vec<_> = found.map(|x| &x.id).filter(|id| **id != r.id).collect();
            finding
                .detail
                .insert("affected_dependents".into(), json!(ids));
            finding
                .detail
                .insert("dependents_truncated".into(), rests.truncated.into());
        }
        result.findings.push(finding);
    }
    result.ok = result.findings.is_empty();
    if report_untracked {
        // Paragraphs attached via hidden `<!-- ikb` blocks count as tracked too.
        for (id, passage) in &project.passages {
            if snap.get(id).is_some() {
                let key = source.key(&passage.file);
                if let (Ok(raw), Ok(clean)) = (source.load(&key), source.load_clean(&key)) {
                    let raw_paras = paragraphs_with_ranges(&raw);
                    if let Some(idx) = raw_paras.iter().position(|(p, _)| p.line == passage.line) {
                        if let Some((_, at)) = paragraphs_with_ranges(&clean).into_iter().nth(idx) {
                            ranges.entry(key).or_default().push(at);
                        }
                    }
                }
            }
        }
        let rows = documents
            .iter()
            .flat_map(|doc| match source.load_clean(doc) {
                Ok(text) => untracked(doc, &text, ranges.get(doc).map_or(&[], Vec::as_slice)),
                Err(_) => vec![],
            });
        result.untracked = Some(rows.collect());
    }
    Ok(result)
}

/// The paragraphs that no span or attached hidden record touches.
fn untracked(doc: &str, text: &str, linked: &[Range<usize>]) -> Vec<Value> {
    paragraphs_with_ranges(text)
        .into_iter()
        .filter(|(p, at)| {
            let shown = &text[at.clone()];
            let headings = shown.split('\n').all(|line| line.trim_start().starts_with('#'));
            !headings
                && !words(&p.text).is_empty()
                && !linked.iter().any(|l| l.start < at.end && l.end > at.start)
        })
        .map(|(p, at)| {
            let place = anchor(text, &at, false);
            let preview = preview(&p.text);
            json!({"doc_id": doc, "status": "untracked", "start": place.start, "end": place.end, "preview": preview})
        })
        .collect()
}

/// The start of a passage, at most 80 characters.
pub fn preview(text: &str) -> String {
    match text.char_indices().nth(80) {
        Some(_) => text.chars().take(79).chain(['…']).collect(),
        None => text.into(),
    }
}
