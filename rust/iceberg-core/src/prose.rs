//! Single CommonMark-backed reading of a Markdown file:
//! HTML comments, hidden `<!-- ikb` blocks, visible fenced `ikb` blocks,
//! reader-visible text with a byte/line map back to raw source, paragraphs,
//! and whitespace-normalized quote resolution.
use crate::schema::SourceSpan;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ops::Range;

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
    pub start: usize,
    pub slices: Vec<Range<usize>>,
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

/// A quote resolved uniquely in reader-visible text and mapped back to raw bytes, lines, and paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSpan {
    pub visible_range: Range<usize>,
    pub raw_range: Range<usize>,
    pub line: usize,
    pub end_line: usize,
    pub paragraph: Option<usize>,
}

/// Outcome of resolving a `SourceSpan`'s quote against reader-visible text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanResolution {
    Unique(ResolvedSpan),
    Missing,
    Ambiguous { count: usize },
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

/// Collapse every run of whitespace in `text` to a single ASCII space and trim edges.
pub fn normalize_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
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
    line_starts.partition_point(|&s| s <= byte).max(1)
}

/// 1-based line number of `byte` in `text` (CRLF-safe).
pub fn line_at_byte(text: &str, byte: usize) -> usize {
    text.as_bytes()[..byte.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

impl ParsedMarkdown {
    pub fn line_of_byte(&self, raw_byte: usize) -> usize {
        line_at(&self.line_starts, raw_byte)
    }

    pub fn visible_to_raw_byte(&self, v: usize) -> usize {
        if self.segments.is_empty() {
            return 0;
        }
        let idx = self
            .segments
            .partition_point(|s| s.visible_start <= v)
            .saturating_sub(1);
        let seg = &self.segments[idx];
        seg.raw.start + (v - seg.visible_start).min(seg.raw.len())
    }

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
    pub fn next_paragraph_after(&self, comment_end: usize) -> Option<&Paragraph> {
        self.paragraphs
            .iter()
            .find(|p| p.raw_range.end > comment_end)
    }
}

fn ikb_body_offset(comment_body: &str) -> Option<usize> {
    let trimmed_len = comment_body.len() - comment_body.trim_start_matches([' ', '\t']).len();
    let after = &comment_body[trimmed_len..];
    if after.len() < 3 || !after.as_bytes()[..3].eq_ignore_ascii_case(b"ikb") {
        return None;
    }
    let rest = &after[3..];
    (rest.is_empty() || rest.starts_with([' ', '\t', '\r', '\n'])).then_some(trimmed_len + 3)
}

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

fn scan_code_and_fences(
    raw: &str,
    line_starts: &[usize],
) -> (Vec<Range<usize>>, Vec<RecordRegion>) {
    let mut code_ranges: Vec<Range<usize>> = Vec::new();
    let mut fences: Vec<RecordRegion> = Vec::new();
    let mut active_ikb: Option<(usize, usize, Vec<Range<usize>>)> = None;

    for (event, range) in Parser::new_ext(raw, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                code_ranges.push(range.clone());
                if let CodeBlockKind::Fenced(info) = kind {
                    if info
                        .split_whitespace()
                        .next()
                        .is_some_and(|l| l.eq_ignore_ascii_case("ikb"))
                    {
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
                        open_line: line_at(line_starts, start),
                        close_line: line_at(line_starts, end.saturating_sub(1)),
                        start,
                        slices,
                        comment_end: end,
                    });
                }
            }
            Event::Code(_) => code_ranges.push(range),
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

fn scan_comments(
    raw: &str,
    code_ranges: &[Range<usize>],
    line_starts: &[usize],
) -> Vec<CommentBlock> {
    let mut comments = Vec::new();
    let (mut pos, mut ci) = (0usize, 0usize);

    while pos < raw.len() {
        while ci < code_ranges.len() && code_ranges[ci].end <= pos {
            ci += 1;
        }
        if ci < code_ranges.len() && pos >= code_ranges[ci].start {
            pos = code_ranges[ci].end;
            continue;
        }
        let limit = code_ranges.get(ci).map_or(raw.len(), |r| r.start);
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
        comments.push(CommentBlock {
            range: open..end,
            closed,
            is_ikb,
            body_range,
            open_line: line_at(line_starts, open),
            close_line: line_at(line_starts, end.saturating_sub(1)),
        });
        pos = end;
        if !closed {
            break;
        }
    }
    comments
}

fn line_start_of(raw: &str, byte: usize) -> usize {
    raw.as_bytes()[..byte.min(raw.len())]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1)
}

fn line_end_with_newline(raw: &str, byte: usize) -> usize {
    let at = byte.min(raw.len());
    raw.as_bytes()[at..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(raw.len(), |i| at + i + 1)
}

fn is_hspace(slice: &str) -> bool {
    slice.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r'))
}

/// Build reader-visible Markdown and `VisibleSlice` byte mappings by dropping comments.
/// Whole-line comments drop their physical line(s); inline comments drop only their own bytes
/// (plus one duplicate space or leading line-start spaces after the comment).
fn build_visible(raw: &str, comments: &[CommentBlock]) -> (String, Vec<VisibleSlice>) {
    if comments.is_empty() {
        return if raw.is_empty() {
            (String::new(), Vec::new())
        } else {
            (
                raw.to_string(),
                vec![VisibleSlice {
                    visible_start: 0,
                    raw: 0..raw.len(),
                }],
            )
        };
    }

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

    let mut drops: Vec<Range<usize>> = Vec::with_capacity(groups.len());
    for g in groups {
        let open_line_start = line_start_of(raw, g.start);
        let close_line_end = line_end_with_newline(raw, g.end);
        let before = &raw[open_line_start..g.start];
        let after = raw[g.end..close_line_end].trim_end_matches('\n');
        let drop = if is_hspace(before) && is_hspace(after) {
            open_line_start..close_line_end
        } else {
            let mut end = g.end;
            if is_hspace(before) {
                while end < raw.len() && matches!(raw.as_bytes()[end], b' ' | b'\t') {
                    end += 1;
                }
            } else if g.start > open_line_start
                && raw.as_bytes()[g.start - 1] == b' '
                && end < raw.len()
                && raw.as_bytes()[end] == b' '
            {
                end += 1;
            }
            g.start..end
        };
        if let Some(last) = drops.last_mut() {
            if drop.start <= last.end {
                last.end = last.end.max(drop.end);
                continue;
            }
        }
        drops.push(drop);
    }

    let mut visible = String::with_capacity(raw.len());
    let mut segments = Vec::with_capacity(drops.len() + 1);
    let mut cursor = 0usize;
    for d in drops {
        if d.start > cursor {
            segments.push(VisibleSlice {
                visible_start: visible.len(),
                raw: cursor..d.start,
            });
            visible.push_str(&raw[cursor..d.start]);
        }
        cursor = d.end;
    }
    if cursor < raw.len() {
        segments.push(VisibleSlice {
            visible_start: visible.len(),
            raw: cursor..raw.len(),
        });
        visible.push_str(&raw[cursor..]);
    }
    (visible, segments)
}

fn extract_paragraphs(doc: &ParsedMarkdown) -> Vec<Paragraph> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut in_paragraph = false;
    let mut in_non_para = 0usize;
    let mut item_stack: Vec<Option<Range<usize>>> = Vec::new();

    for (event, range) in Parser::new_ext(&doc.visible, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Paragraph) => {
                if let Some(Some(tight)) = item_stack.last_mut().map(Option::take) {
                    ranges.push(tight);
                }
                in_paragraph = true;
                ranges.push(range);
            }
            Event::End(TagEnd::Paragraph) => in_paragraph = false,
            Event::Start(Tag::Heading { .. } | Tag::CodeBlock(_)) => {
                if let Some(Some(tight)) = item_stack.last_mut().map(Option::take) {
                    ranges.push(tight);
                }
                in_non_para += 1;
            }
            Event::End(TagEnd::Heading(_) | TagEnd::CodeBlock) => {
                in_non_para = in_non_para.saturating_sub(1);
            }
            Event::Start(Tag::List(_) | Tag::BlockQuote(_)) => {
                if let Some(Some(tight)) = item_stack.last_mut().map(Option::take) {
                    ranges.push(tight);
                }
            }
            Event::Start(Tag::Item) => item_stack.push(None),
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
                if !in_paragraph && in_non_para == 0 =>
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
        let normalized = normalize_whitespace(&doc.visible[visible_range.clone()]);
        if normalized.is_empty() {
            continue;
        }
        let raw_range = doc.visible_to_raw_range(visible_range.clone());
        out.push(Paragraph {
            label: format!("p{}", out.len() + 1),
            line: doc.line_of_byte(raw_range.start),
            end_line: doc.line_of_byte(raw_range.end.saturating_sub(1)),
            hash: short_sha256(&normalized),
            text: normalized,
            visible_range,
            raw_range,
        });
    }
    out
}

/// Parse a Markdown document once into comments, record regions, reader-visible text, byte/line map, and paragraphs.
pub fn parse_markdown(raw: &str) -> ParsedMarkdown {
    let line_starts = compute_line_starts(raw);
    let (code_ranges, mut fences) = scan_code_and_fences(raw, &line_starts);
    let comments = scan_comments(raw, &code_ranges, &line_starts);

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

/// Match `quote` against `visible`, treating any run of whitespace as equal to any other.
fn find_quote_matches(visible: &str, quote: &str) -> Vec<Range<usize>> {
    let needle = normalize_whitespace(quote);
    if needle.is_empty() {
        return Vec::new();
    }
    let mut hay = String::with_capacity(visible.len());
    let mut vis_start = Vec::with_capacity(visible.len());
    let mut vis_end = Vec::with_capacity(visible.len());
    let mut pending_ws: Option<(usize, usize)> = None;
    for (i, ch) in visible.char_indices() {
        let end = i + ch.len_utf8();
        if ch.is_whitespace() {
            if !hay.is_empty() {
                pending_ws = Some(match pending_ws {
                    Some((s, _)) => (s, end),
                    None => (i, end),
                });
            }
        } else {
            if let Some((s, e)) = pending_ws.take() {
                hay.push(' ');
                vis_start.push(s);
                vis_end.push(e);
            }
            hay.push(ch);
            for _ in 0..ch.len_utf8() {
                vis_start.push(i);
                vis_end.push(end);
            }
        }
    }
    let mut hits = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = hay[from..].find(&needle) {
        let start = from + rel;
        let end = start + needle.len();
        hits.push(vis_start[start]..vis_end[end - 1]);
        from = start + hay[start..].chars().next().map_or(1, char::len_utf8);
    }
    hits
}

/// Resolve a `SourceSpan`'s quote against a parsed Markdown document's reader-visible text,
/// mapping a unique match back to raw bytes, real lines, and paragraph index.
pub fn resolve_span(doc: &ParsedMarkdown, span: &SourceSpan) -> SpanResolution {
    let Some(quote) = span.quote.as_deref() else {
        return SpanResolution::Missing;
    };
    let hits = find_quote_matches(&doc.visible, quote);
    match hits.len() {
        0 => SpanResolution::Missing,
        1 => {
            let visible_range = hits.into_iter().next().unwrap();
            let raw_range = doc.visible_to_raw_range(visible_range.clone());
            SpanResolution::Unique(ResolvedSpan {
                line: doc.line_of_byte(raw_range.start),
                end_line: doc.line_of_byte(raw_range.end.saturating_sub(1)),
                paragraph: doc.paragraph_for_visible(&visible_range),
                visible_range,
                raw_range,
            })
        }
        count => SpanResolution::Ambiguous { count },
    }
}

/// Unique resolved location of a span in `doc`, or `None` if missing or ambiguous.
pub fn resolve_span_location(doc: &ParsedMarkdown, span: &SourceSpan) -> Option<ResolvedSpan> {
    match resolve_span(doc, span) {
        SpanResolution::Unique(resolved) => Some(resolved),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_code_is_never_a_record_and_never_stripped() {
        let raw = "- ```md\n  <!-- ikb\n  :: c:a [Char committed] {\"name\":\"Ann\"}\n  -->\n  ```\n\nIntro paragraph.\n\n    <!-- indented literal -->\n\n`<!--\nmultiline inline literal\n-->`\n";
        let doc = parse_markdown(raw);
        assert!(doc.comments.is_empty());
        assert!(doc.record_regions.is_empty());
        assert_eq!(doc.visible, raw);
    }

    #[test]
    fn unclosed_comment_hides_rest_and_crlf_lines_are_exact() {
        let raw = "Para one.\r\n\r\n<!-- ikb\r\n:: c:a [Char committed] {\"name\":\"Ann\"}\r\n-->\r\nPara two.\r\n<!-- unclosed\r\nSecret tail.\r\n";
        let doc = parse_markdown(raw);
        assert_eq!(doc.paragraphs.len(), 2);
        assert_eq!(doc.paragraphs[0].line, 1);
        assert_eq!(doc.paragraphs[1].line, 6);
        assert!(!doc.visible.contains("Secret tail"));
    }

    #[test]
    fn whitespace_normalized_quote_ignores_comments_and_wrapping() {
        let raw = "<!-- ikb\r\n:: e:cup [Event committed] {\"summary\":\"Cup\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"river cup lamp smoke knife\"}]}\r\n-->\r\nriver cup lamp smoke\r\n<!--ZZSECRET--> knife cup.\r\n";
        let doc = parse_markdown(raw);
        let span = SourceSpan {
            doc_id: "a.md".into(),
            quote: Some("river   cup\nlamp smoke\tknife".into()),
            uri: None,
        };
        let SpanResolution::Unique(res) = resolve_span(&doc, &span) else {
            panic!("expected unique match");
        };
        assert_eq!(res.line, 4);
        assert_eq!(res.end_line, 5);
        assert_eq!(res.paragraph, Some(0));
    }

    #[test]
    fn duplicate_quote_is_ambiguous() {
        let doc = parse_markdown("Cup fell.\n\nCup fell.\n");
        let span = SourceSpan {
            doc_id: "a.md".into(),
            quote: Some("Cup fell.".into()),
            uri: None,
        };
        assert_eq!(
            resolve_span(&doc, &span),
            SpanResolution::Ambiguous { count: 2 }
        );
    }
}
