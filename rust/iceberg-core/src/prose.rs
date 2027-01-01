//! Single CommonMark-backed reading of a Markdown file:
//! HTML comments, hidden `<!-- ikb` blocks, visible fenced `ikb` blocks,
//! reader-visible text with a byte/line map back to raw source, paragraphs,
//! and unified span resolution.
use crate::schema::SourceSpan;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ops::Range;

/// Maximum duplicate quote candidates returned for ambiguous spans.
pub const MAX_SPAN_CANDIDATES: usize = 5;

/// One reader-visible paragraph with its real 1-based line range in the source file and hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paragraph {
    pub label: String,
    pub line: usize,
    pub end_line: usize,
    pub text: String,
    pub hash: String,
    #[serde(skip)]
    pub visible_range: Range<usize>,
    #[serde(skip)]
    pub raw_range: Range<usize>,
}

/// One HTML comment in a Markdown file, outside literal code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentBlock {
    pub range: Range<usize>,
    pub closed: bool,
    pub is_ikb: bool,
    pub body_range: Range<usize>,
    pub open_line: usize,
    pub close_line: usize,
}

/// A region of a Markdown file that holds Iceberg Line-DSL record lines:
/// either a hidden `<!-- ikb ... -->` comment or a visible fenced `ikb` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordRegion {
    pub hidden: bool,
    pub closed: bool,
    pub open_line: usize,
    pub close_line: usize,
    /// Raw byte offset where this region starts (`<!--` or opening fence).
    pub start: usize,
    /// Raw byte ranges of record text slices (the comment body for hidden blocks,
    /// or the inner text chunks of a visible `ikb` fence).
    pub slices: Vec<Range<usize>>,
    /// For hidden blocks: the raw byte offset immediately after `-->` (or EOF).
    /// Used to attach records to the next paragraph below the comment.
    pub comment_end: usize,
}

/// A contiguous slice of `raw` copied verbatim into `visible` starting at `visible_start`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleSlice {
    pub visible_start: usize,
    pub raw: Range<usize>,
}

/// Complete single-pass reading of one Markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMarkdown {
    pub visible: String,
    pub segments: Vec<VisibleSlice>,
    pub line_starts: Vec<usize>,
    pub comments: Vec<CommentBlock>,
    pub record_regions: Vec<RecordRegion>,
    pub paragraphs: Vec<Paragraph>,
}

/// A span resolved to a concrete location in reader-visible text and mapped back to raw bytes and lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSpan {
    pub visible_range: Range<usize>,
    pub raw_range: Range<usize>,
    pub line: usize,
    pub end_line: usize,
    pub paragraph: Option<usize>,
}

/// Outcome of resolving a `SourceSpan` against reader-visible text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanResolution {
    Resolved {
        resolved: ResolvedSpan,
        moved: bool,
    },
    Ambiguous(Vec<ResolvedSpan>),
    Unmatched {
        status: &'static str,
        reason: &'static str,
        at_offsets: Option<Range<usize>>,
        hits: Vec<Range<usize>>,
    },
}

/// First 8 hex chars of SHA-256 over UTF-8 text.
pub fn short_sha256(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(8);
    for b in &digest[..4] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Full 64-char hex SHA-256 over UTF-8 text (matches `SourceSpan.sha256`).
pub fn full_sha256(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Precompute byte offsets where each 1-based line begins (LF and CRLF safe).
pub fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' && i + 1 < text.len() {
            starts.push(i + 1);
        }
    }
    starts
}

/// 1-based line number of `byte` using precomputed `line_starts`.
pub fn line_at(line_starts: &[usize], byte: usize) -> usize {
    let idx = line_starts.partition_point(|&s| s <= byte);
    idx.max(1)
}

/// 1-based line number of `byte` in `text` (CRLF-safe).
pub fn line_at_byte(text: &str, byte: usize) -> usize {
    let at = byte.min(text.len());
    text.as_bytes()[..at]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

impl ParsedMarkdown {
    /// 1-based real line number of a raw byte offset.
    pub fn line_of_byte(&self, raw_byte: usize) -> usize {
        line_at(&self.line_starts, raw_byte)
    }

    /// Map a byte index in `self.visible` back to its exact byte index in the raw Markdown.
    pub fn visible_to_raw_byte(&self, v: usize) -> usize {
        if self.segments.is_empty() {
            return 0;
        }
        let idx = self
            .segments
            .partition_point(|s| s.visible_start <= v)
            .saturating_sub(1);
        let seg = &self.segments[idx];
        let offset = (v - seg.visible_start).min(seg.raw.len());
        seg.raw.start + offset
    }

    /// Map a byte range in `self.visible` back to its exact spanning byte range in raw Markdown.
    pub fn visible_to_raw_range(&self, r: Range<usize>) -> Range<usize> {
        if self.segments.is_empty() {
            return 0..0;
        }
        if r.is_empty() {
            let p = self.visible_to_raw_byte(r.start);
            return p..p;
        }
        let start = self.visible_to_raw_byte(r.start);
        let last = r.end - 1;
        let idx = self
            .segments
            .partition_point(|s| s.visible_start <= last)
            .saturating_sub(1);
        let seg = &self.segments[idx];
        let end = seg.raw.start + (r.end - seg.visible_start).min(seg.raw.len());
        start..end.max(start)
    }

    /// Paragraph index overlapping `visible_range`, if any.
    pub fn paragraph_for_visible(&self, visible_range: &Range<usize>) -> Option<usize> {
        self.paragraphs.iter().position(|p| {
            if visible_range.is_empty() {
                p.visible_range.start <= visible_range.start
                    && visible_range.start <= p.visible_range.end
            } else {
                p.visible_range.start < visible_range.end
                    && visible_range.start < p.visible_range.end
            }
        })
    }

    /// Next paragraph whose raw text ends after `comment_end` (blank lines or not).
    /// Returns `None` only when there is no paragraph after the comment.
    pub fn next_paragraph_after(&self, comment_end: usize) -> Option<&Paragraph> {
        self.paragraphs
            .iter()
            .find(|p| p.raw_range.end > comment_end)
    }
}

/// Check whether `comment_body` (the bytes after `<!--` and before `-->`/EOF) opens a hidden `ikb` block
/// in any letter case (`<!-- ikb`, `<!-- IKB`, `<!--Ikb`, etc.). Returns the start offset of the record
/// body relative to `comment_body`.
fn ikb_body_offset(comment_body: &str) -> Option<usize> {
    let trimmed_len = comment_body.len() - comment_body.trim_start_matches([' ', '\t']).len();
    let after = &comment_body[trimmed_len..];
    if after.len() < 3 || !after.as_bytes()[..3].eq_ignore_ascii_case(b"ikb") {
        return None;
    }
    let rest = &after[3..];
    if rest.is_empty() || rest.starts_with([' ', '\t', '\r', '\n']) {
        Some(trimmed_len + 3)
    } else {
        None
    }
}

/// True when `raw[pos]` is preceded by an odd number of ASCII backslashes.
fn is_escaped(raw: &str, pos: usize) -> bool {
    let bytes = raw.as_bytes();
    let mut count = 0usize;
    let mut i = pos;
    while i > 0 && bytes[i - 1] == b'\\' {
        count += 1;
        i -= 1;
    }
    count % 2 == 1
}

/// Extract literal code byte ranges and visible fenced `ikb` blocks via CommonMark (`pulldown-cmark`).
fn scan_code_and_fences(raw: &str) -> (Vec<Range<usize>>, Vec<RecordRegion>) {
    let line_starts = compute_line_starts(raw);
    let mut code_ranges: Vec<Range<usize>> = Vec::new();
    let mut fences: Vec<RecordRegion> = Vec::new();
    let mut active_ikb: Option<(usize, usize, Vec<Range<usize>>)> = None;

    for (event, range) in Parser::new_ext(raw, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                code_ranges.push(range.clone());
                if let CodeBlockKind::Fenced(info) = kind {
                    let lang = info.split_whitespace().next().unwrap_or("");
                    if lang.eq_ignore_ascii_case("ikb") {
                        active_ikb = Some((range.start, range.end, Vec::new()));
                    }
                }
            }
            Event::Text(_) if active_ikb.is_some() => {
                if let Some((_, _, slices)) = active_ikb.as_mut() {
                    slices.push(range);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((start, end, slices)) = active_ikb.take() {
                    fences.push(RecordRegion {
                        hidden: false,
                        closed: true,
                        open_line: line_at(&line_starts, start),
                        close_line: line_at(&line_starts, end.saturating_sub(1)),
                        start,
                        slices,
                        comment_end: end,
                    });
                }
            }
            Event::Code(_) => {
                code_ranges.push(range);
            }
            _ => {}
        }
    }

    code_ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(code_ranges.len());
    for r in code_ranges {
        if let Some(last) = merged.last_mut() {
            if r.start <= last.end {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        merged.push(r);
    }
    (merged, fences)
}

/// Scan all HTML comments outside literal code ranges. An unclosed `<!--` hides the rest of the file.
fn scan_comments(
    raw: &str,
    code_ranges: &[Range<usize>],
    line_starts: &[usize],
) -> Vec<CommentBlock> {
    let mut comments = Vec::new();
    let mut pos = 0usize;
    let mut ci = 0usize;

    while pos < raw.len() {
        while ci < code_ranges.len() && code_ranges[ci].end <= pos {
            ci += 1;
        }
        if ci < code_ranges.len() && pos >= code_ranges[ci].start {
            pos = code_ranges[ci].end;
            continue;
        }
        let limit = if ci < code_ranges.len() {
            code_ranges[ci].start
        } else {
            raw.len()
        };
        let Some(rel) = raw[pos..limit].find("<!--") else {
            pos = limit;
            continue;
        };
        let open = pos + rel;
        if is_escaped(raw, open) {
            pos = open + 4;
            continue;
        }
        let after_open = open + 4;
        // CommonMark §6.6 empty comments `<!-->` and `<!--->`, otherwise standard `<!-- ... -->`.
        let (end, closed, content_end) = if raw[open..].starts_with("<!-->") {
            (open + 5, true, after_open)
        } else if raw[open..].starts_with("<!--->") {
            (open + 6, true, after_open)
        } else if let Some(rel_close) = raw[after_open..].find("-->") {
            let close_start = after_open + rel_close;
            (close_start + 3, true, close_start)
        } else {
            (raw.len(), false, raw.len())
        };

        let comment_body = &raw[after_open..content_end];
        let (is_ikb, body_range) = match ikb_body_offset(comment_body) {
            Some(off) => (true, (after_open + off)..content_end),
            None => (false, after_open..content_end),
        };
        let open_line = line_at(line_starts, open);
        let close_line = line_at(line_starts, end.saturating_sub(1));
        comments.push(CommentBlock {
            range: open..end,
            closed,
            is_ikb,
            body_range,
            open_line,
            close_line,
        });
        pos = end;
        if !closed {
            break;
        }
    }
    comments
}

/// Start byte of the physical line containing `byte`.
fn line_start_of(raw: &str, byte: usize) -> usize {
    raw.as_bytes()[..byte.min(raw.len())]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1)
}

/// End byte (inclusive of trailing `\r\n` or `\n`, if any) of the physical line containing `byte`.
fn line_end_with_newline(raw: &str, byte: usize) -> usize {
    let at = byte.min(raw.len());
    raw.as_bytes()[at..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(raw.len(), |i| at + i + 1)
}

/// True if `slice` contains only horizontal spaces/tabs (and optional `\r`).
fn is_hspace(slice: &str) -> bool {
    slice.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

/// If `raw[pos..]` begins with a blank line (`[ \t]*\r?\n`), return the byte index right after that newline.
fn blank_line_after(raw: &str, pos: usize) -> Option<usize> {
    if pos >= raw.len() {
        return None;
    }
    let end = line_end_with_newline(raw, pos);
    let line = raw[pos..end].trim_end_matches('\n');
    (end > pos && raw.as_bytes()[end - 1] == b'\n' && is_hspace(line)).then_some(end)
}

/// If the line immediately before `pos` is a blank line, return its start byte index.
fn blank_line_before(raw: &str, pos: usize) -> Option<usize> {
    if pos == 0 || raw.as_bytes()[pos - 1] != b'\n' {
        return None;
    }
    let start = line_start_of(raw, pos - 1);
    let line = raw[start..pos].trim_end_matches('\n');
    is_hspace(line).then_some(start)
}

/// Build reader-visible Markdown and exact `VisibleSlice` mappings from `raw` and `comments`.
fn build_visible(raw: &str, comments: &[CommentBlock]) -> (String, Vec<VisibleSlice>) {
    if comments.is_empty() {
        if raw.is_empty() {
            return (String::new(), Vec::new());
        }
        return (
            raw.to_string(),
            vec![VisibleSlice {
                visible_start: 0,
                raw: 0..raw.len(),
            }],
        );
    }

    // Group consecutive comments that have only horizontal whitespace between them on the same line
    // (e.g. `<!-- a --><!-- b -->\n`) so whole-line comment detection treats them together.
    let mut groups: Vec<Range<usize>> = Vec::with_capacity(comments.len());
    for c in comments {
        if let Some(last) = groups.last_mut() {
            let between = &raw[last.end..c.range.start];
            if !between.contains('\n') && is_hspace(between) {
                last.end = c.range.end;
                continue;
            }
        }
        groups.push(c.range.clone());
    }

    // Expand each group into a drop range:
    // - Whole-line comment group: drop the entire physical line(s), plus clean up extra blank line if both sides are blank.
    // - Inline comment group: drop the comment and collapse a duplicate space (`a <!-- x --> b` -> `a b`).
    let mut drops: Vec<(Range<usize>, bool)> = Vec::with_capacity(groups.len());
    for g in groups {
        let open_line_start = line_start_of(raw, g.start);
        let close_line_end = line_end_with_newline(raw, g.end);
        let before = &raw[open_line_start..g.start];
        let after_raw = &raw[g.end..close_line_end];
        let after = after_raw.trim_end_matches('\n');
        let whole_line = is_hspace(before) && is_hspace(after);
        if whole_line {
            drops.push((open_line_start..close_line_end, true));
        } else {
            let mut end = g.end;
            let space_before = g.start > open_line_start && raw.as_bytes()[g.start - 1] == b' ';
            let space_after = end < raw.len() && raw.as_bytes()[end] == b' ';
            if space_before && space_after {
                end += 1;
            }
            drops.push((g.start..end, false));
        }
    }

    // Merge adjacent/overlapping drop ranges (e.g., stacked whole-line comments).
    let mut merged: Vec<(Range<usize>, bool)> = Vec::with_capacity(drops.len());
    for (r, whole) in drops {
        if let Some((last_r, last_whole)) = merged.last_mut() {
            if r.start <= last_r.end {
                last_r.end = last_r.end.max(r.end);
                *last_whole = *last_whole && whole;
                continue;
            }
        }
        merged.push((r, whole));
    }

    // Tidy blank lines around whole-line dropped blocks without ever merging paragraphs.
    for (r, whole) in &mut merged {
        if !*whole {
            continue;
        }
        if r.start == 0 {
            if let Some(after) = blank_line_after(raw, r.end) {
                r.end = after;
            }
        } else if r.end == raw.len() {
            if let Some(before) = blank_line_before(raw, r.start) {
                r.start = before;
            }
        } else if blank_line_before(raw, r.start).is_some() {
            if let Some(after) = blank_line_after(raw, r.end) {
                r.end = after;
            }
        }
    }

    // Re-merge in case blank-line tidying touched an adjacent drop.
    let mut final_drops: Vec<Range<usize>> = Vec::with_capacity(merged.len());
    for (r, _) in merged {
        if let Some(last) = final_drops.last_mut() {
            if r.start <= last.end {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        final_drops.push(r);
    }

    let mut visible = String::with_capacity(raw.len());
    let mut segments = Vec::with_capacity(final_drops.len() + 1);
    let mut cursor = 0usize;
    for d in final_drops {
        if d.start > cursor {
            let visible_start = visible.len();
            visible.push_str(&raw[cursor..d.start]);
            segments.push(VisibleSlice {
                visible_start,
                raw: cursor..d.start,
            });
        }
        cursor = d.end;
    }
    if cursor < raw.len() {
        let visible_start = visible.len();
        visible.push_str(&raw[cursor..]);
        segments.push(VisibleSlice {
            visible_start,
            raw: cursor..raw.len(),
        });
    }
    (visible, segments)
}

/// Extract paragraphs from reader-visible Markdown via CommonMark (`pulldown-cmark`).
/// Paragraphs are `Tag::Paragraph` blocks (including inside blockquotes and loose lists)
/// plus tight list items (`Tag::Item` with direct inline text). Headings and code blocks
/// are not prose paragraphs.
fn extract_paragraphs(doc: &ParsedMarkdown) -> Vec<Paragraph> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut in_paragraph = false;
    let mut in_non_para_block = 0usize;
    let mut item_stack: Vec<Option<Range<usize>>> = Vec::new();

    for (event, range) in Parser::new_ext(&doc.visible, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Paragraph) => {
                if let Some(Some(tight)) = item_stack.last_mut().map(|x| x.take()) {
                    ranges.push(tight);
                }
                in_paragraph = true;
                ranges.push(range);
            }
            Event::End(TagEnd::Paragraph) => {
                in_paragraph = false;
            }
            Event::Start(Tag::Heading { .. } | Tag::CodeBlock(_)) => {
                if let Some(Some(tight)) = item_stack.last_mut().map(|x| x.take()) {
                    ranges.push(tight);
                }
                in_non_para_block += 1;
            }
            Event::End(TagEnd::Heading(_) | TagEnd::CodeBlock) => {
                in_non_para_block = in_non_para_block.saturating_sub(1);
            }
            Event::Start(Tag::List(_) | Tag::BlockQuote(_)) => {
                if let Some(Some(tight)) = item_stack.last_mut().map(|x| x.take()) {
                    ranges.push(tight);
                }
            }
            Event::Start(Tag::Item) => {
                item_stack.push(None);
            }
            Event::End(TagEnd::Item) => {
                if let Some(Some(tight)) = item_stack.pop() {
                    ranges.push(tight);
                }
            }
            Event::Text(_)
            | Event::Code(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::InlineHtml(_)
            | Event::Html(_)
                if !in_paragraph && in_non_para_block == 0 =>
            {
                if let Some(slot) = item_stack.last_mut() {
                    match slot {
                        Some(r) => {
                            r.start = r.start.min(range.start);
                            r.end = r.end.max(range.end);
                        }
                        None => *slot = Some(range),
                    }
                }
            }
            _ => {}
        }
    }

    let mut out = Vec::with_capacity(ranges.len());
    for visible_range in ranges {
        let normalized = doc.visible[visible_range.clone()]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if normalized.is_empty() {
            continue;
        }
        let raw_range = doc.visible_to_raw_range(visible_range.clone());
        let line = doc.line_of_byte(raw_range.start);
        let end_line = doc.line_of_byte(raw_range.end.saturating_sub(1));
        let label = format!("p{}", out.len() + 1);
        let hash = short_sha256(&normalized);
        out.push(Paragraph {
            label,
            line,
            end_line,
            text: normalized,
            hash,
            visible_range,
            raw_range,
        });
    }
    out
}

/// Parse a Markdown document once into comments, record regions, reader-visible text, byte/line map, and paragraphs.
pub fn parse_markdown(raw: &str) -> ParsedMarkdown {
    let line_starts = compute_line_starts(raw);
    let (code_ranges, mut fences) = scan_code_and_fences(raw);
    let comments = scan_comments(raw, &code_ranges, &line_starts);

    // Any visible `ikb` fence that lies inside an HTML comment (closed or unclosed) is hidden by it.
    fences.retain(|f| {
        !comments
            .iter()
            .any(|c| f.start >= c.range.start && f.start < c.range.end)
    });

    let mut record_regions: Vec<RecordRegion> = fences;
    for c in &comments {
        if c.is_ikb {
            record_regions.push(RecordRegion {
                hidden: true,
                closed: c.closed,
                open_line: c.open_line,
                close_line: c.close_line,
                start: c.range.start,
                slices: vec![c.body_range.clone()],
                comment_end: c.range.end,
            });
        }
    }
    record_regions.sort_by_key(|r| (r.start, r.comment_end));

    let (visible, segments) = build_visible(raw, &comments);
    let mut doc = ParsedMarkdown {
        visible,
        segments,
        line_starts,
        comments,
        record_regions,
        paragraphs: Vec::new(),
    };
    doc.paragraphs = extract_paragraphs(&doc);
    doc
}

/// Return Markdown with all HTML comments removed (preserving literal code blocks and inline code spans).
pub fn strip_comments(raw: &str) -> String {
    parse_markdown(raw).visible
}

/// Reader-visible paragraphs with their real 1-based line numbers and hashes.
pub fn paragraphs(raw: &str) -> Vec<Paragraph> {
    parse_markdown(raw).paragraphs
}

/// Find the first `MAX_SPAN_CANDIDATES` exact occurrences of `quote` in `text`.
fn quote_copies(text: &str, quote: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0usize;
    while let Some(i) = text[from..]
        .find(quote)
        .filter(|_| found.len() < MAX_SPAN_CANDIDATES)
    {
        let start = from + i;
        found.push(start..start + quote.len());
        from = start + quote.chars().next().map_or(1, char::len_utf8);
    }
    found
}

/// Resolve a `SourceSpan` against a parsed Markdown document's reader-visible text,
/// mapping the matched visible range back to real raw bytes, real lines, and paragraph index.
pub fn resolve_span(doc: &ParsedMarkdown, span: &SourceSpan) -> SpanResolution {
    resolve_span_core(&doc.visible, span, |visible_range| {
        make_resolved(doc, visible_range)
    })
}

/// Resolved location of a span in `doc`, including valid offset-only spans (`no_quote_or_hash`).
pub fn resolve_span_location(doc: &ParsedMarkdown, span: &SourceSpan) -> Option<ResolvedSpan> {
    match resolve_span(doc, span) {
        SpanResolution::Resolved { resolved, .. } => Some(resolved),
        SpanResolution::Unmatched {
            reason: "no_quote_or_hash",
            at_offsets: Some(r),
            ..
        } => Some(make_resolved(doc, r)),
        _ => None,
    }
}

fn make_resolved(doc: &ParsedMarkdown, visible_range: Range<usize>) -> ResolvedSpan {
    let raw_range = doc.visible_to_raw_range(visible_range.clone());
    let line = doc.line_of_byte(raw_range.start);
    let end_line = doc.line_of_byte(raw_range.end.saturating_sub(1));
    let paragraph = doc.paragraph_for_visible(&visible_range);
    ResolvedSpan {
        visible_range,
        raw_range,
        line,
        end_line,
        paragraph,
    }
}

/// Resolve a `SourceSpan` against raw block text (used for Flow `block_id` spans).
pub fn resolve_span_in_block(text: &str, span: &SourceSpan) -> SpanResolution {
    let line_starts = compute_line_starts(text);
    resolve_span_core(text, span, |visible_range| {
        let line = line_at(&line_starts, visible_range.start);
        let end_line = line_at(&line_starts, visible_range.end.saturating_sub(1));
        ResolvedSpan {
            raw_range: visible_range.clone(),
            visible_range,
            line,
            end_line,
            paragraph: None,
        }
    })
}

fn resolve_span_core<F>(text: &str, span: &SourceSpan, make: F) -> SpanResolution
where
    F: Fn(Range<usize>) -> ResolvedSpan,
{
    let quote = span.quote.as_deref().filter(|q| !q.is_empty());
    let hits = quote.map(|q| quote_copies(text, q)).unwrap_or_default();
    let hashed = |t: &str| span.sha256.as_ref().is_none_or(|s| *s == full_sha256(t));

    if quote.is_some_and(|q| !hashed(q)) {
        return SpanResolution::Unmatched {
            status: "drifted",
            reason: "quote_hash_mismatch",
            at_offsets: None,
            hits,
        };
    }

    let utf16 = span.block_id.is_some();
    let unit_len = |s: &str| -> i64 {
        if utf16 {
            s.encode_utf16().count() as i64
        } else {
            s.chars().count() as i64
        }
    };
    let moved_from = |at: &Range<usize>| -> bool {
        let start = unit_len(&text[..at.start]);
        let end = start + unit_len(&text[at.clone()]);
        (span.start, span.end) != (Some(start), Some(end))
    };

    let mut reason = "text_changed";
    let mut at_offsets = None;
    if let (Some(start), Some(end)) = (span.start, span.end) {
        let first = span.byte_at(text, start);
        match (first, span.byte_at(text, end)) {
            (Ok(a), Ok(b)) if a <= b => {
                let exact = &text[a..b];
                if quote.is_none() && span.sha256.is_none() {
                    return SpanResolution::Unmatched {
                        status: "unverifiable",
                        reason: "no_quote_or_hash",
                        at_offsets: Some(a..b),
                        hits,
                    };
                }
                if quote.is_none_or(|q| q == exact) && hashed(exact) {
                    return SpanResolution::Resolved {
                        resolved: make(a..b),
                        moved: false,
                    };
                }
                at_offsets = Some(a..b);
            }
            (_, Err((_, why))) if why == "out_of_range" => reason = why,
            (Err((_, why)), _) | (_, Err((_, why))) => reason = why,
            _ => reason = "out_of_range",
        }
        if let Some(q) = quote.filter(|_| !hits.is_empty()) {
            let approx = first.unwrap_or_else(|(at, _)| at);
            let nearest = text
                .match_indices(q)
                .min_by_key(|&(at, _)| (at.abs_diff(approx), at))
                .unwrap()
                .0;
            let found = nearest..nearest + q.len();
            let moved = moved_from(&found);
            return SpanResolution::Resolved {
                resolved: make(found),
                moved,
            };
        }
    } else if quote.is_none() {
        return SpanResolution::Unmatched {
            status: "unverifiable",
            reason: "no_offsets_or_quote",
            at_offsets: None,
            hits,
        };
    } else if let [at] = hits.as_slice() {
        let moved = moved_from(at);
        return SpanResolution::Resolved {
            resolved: make(at.clone()),
            moved,
        };
    } else if !hits.is_empty() {
        return SpanResolution::Ambiguous(hits.into_iter().map(make).collect());
    }

    SpanResolution::Unmatched {
        status: if span.start.is_none() && span.sha256.is_none() && !utf16 {
            "orphaned"
        } else {
            "drifted"
        },
        reason: if span.start.is_none() && span.sha256.is_none() && !utf16 {
            "quote_missing"
        } else {
            reason
        },
        at_offsets,
        hits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_code_containers_are_never_stripped_or_treated_as_records() {
        let list_fence =
            "- ```md\n  <!-- ikb\n  :: c:a [Char committed] { \"name\" : \"Ann\" }\n  -->\n  ```\n";
        let doc = parse_markdown(list_fence);
        assert!(doc.comments.is_empty(), "{:?}", doc.comments);
        assert!(doc.record_regions.is_empty(), "{:?}", doc.record_regions);
        assert_eq!(doc.visible, list_fence);

        let indented = "    <!-- literal -->\n";
        let doc = parse_markdown(indented);
        assert!(doc.comments.is_empty());
        assert_eq!(doc.visible, indented);

        let multiline_span = "`<!--\nliteral\n-->`\n";
        let doc = parse_markdown(multiline_span);
        assert!(doc.comments.is_empty());
        assert_eq!(doc.visible, multiline_span);
    }

    #[test]
    fn unclosed_comment_hides_the_rest() {
        let md = "Visible.\n\n<!-- secret\nStill hidden.\n```ikb\n:: c:x [Char committed] {\"name\":\"X\"}\n```\n";
        let doc = parse_markdown(md);
        assert_eq!(doc.visible, "Visible.\n");
        assert!(doc.record_regions.is_empty());
        assert_eq!(doc.paragraphs.len(), 1);
        assert_eq!(doc.paragraphs[0].text, "Visible.");

        let inline_unclosed = "Before <!-- hidden\nMore hidden.\n";
        let doc = parse_markdown(inline_unclosed);
        assert!(!doc.visible.contains("hidden"));
        assert!(!doc.visible.contains("More"));
    }

    #[test]
    fn case_insensitive_ikb_and_blank_line_attachment() {
        let md = "# Title\r\n\r\n<!-- IKB\r\n:: c:a [Char committed] {\"name\":\"Ann\"}\r\n-->\r\n\r\nCup fell.\r\n\r\n<!-- Ikb\r\n:: c:b [Char committed] {\"name\":\"Bo\"}\r\n-->\r\n";
        let doc = parse_markdown(md);
        assert_eq!(doc.record_regions.len(), 2);
        assert_eq!(doc.paragraphs.len(), 1);
        assert_eq!(doc.paragraphs[0].line, 7);
        assert_eq!(doc.paragraphs[0].text, "Cup fell.");
        // First comment attaches to "Cup fell." even across a blank line.
        let attached = doc.next_paragraph_after(doc.record_regions[0].comment_end);
        assert_eq!(attached.map(|p| p.line), Some(7));
        // Second comment has no paragraph after it -> unattached.
        assert_eq!(
            doc.next_paragraph_after(doc.record_regions[1].comment_end),
            None
        );
    }

    #[test]
    fn resolve_span_uses_visible_text_and_maps_back_to_real_lines() {
        let md = "<!-- ikb\r\n:: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Cup fell.\"}]}\r\n-->\r\nCup <!--note--> fell.\r\n";
        let doc = parse_markdown(md);
        assert_eq!(doc.visible, "Cup fell.\r\n");
        let span = SourceSpan {
            doc_id: "a.md".into(),
            block_id: None,
            start: None,
            end: None,
            cursor_start: None,
            cursor_end: None,
            quote: Some("Cup fell.".into()),
            sha256: None,
            uri: None,
        };
        let SpanResolution::Resolved { resolved, .. } = resolve_span(&doc, &span) else {
            panic!("expected resolved");
        };
        assert_eq!(resolved.line, 4);
        assert_eq!(resolved.end_line, 4);
        assert_eq!(resolved.paragraph, Some(0));

        // Duplicate paragraphs with offsets resolve ONLY to the offset's line.
        let dup = "Cup fell.\n\nCup fell.\n";
        let doc = parse_markdown(dup);
        let span = SourceSpan {
            start: Some(0),
            end: Some(9),
            ..span
        };
        let SpanResolution::Resolved { resolved, moved } = resolve_span(&doc, &span) else {
            panic!("expected resolved");
        };
        assert!(!moved);
        assert_eq!(resolved.line, 1);
        assert_eq!(resolved.paragraph, Some(0));
    }

    #[test]
    fn dialogue_right_after_comment_stays_visible() {
        let md = "<!-- ikb :: c:a [Char committed] {\"name\":\"Ann\"} -->\"Hello\"\n";
        let doc = parse_markdown(md);
        assert_eq!(doc.record_regions.len(), 1);
        assert_eq!(doc.visible, "\"Hello\"\n");
        assert_eq!(doc.paragraphs.len(), 1);
        assert_eq!(doc.paragraphs[0].text, "\"Hello\"");
        assert_eq!(doc.paragraphs[0].line, 1);
    }
}
