//! What a reader sees in a Markdown document: comments removed, paragraphs numbered by their real lines.
//!
//! This module is the single owner of HTML comment stripping and paragraph extraction across the CLI,
//! MCP server, and WASM package.
use crate::dsl::nfc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ops::Range;

/// One reader-visible paragraph, numbered by its real 1-based lines in the source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paragraph {
    pub label: String,
    pub line: usize,
    pub end_line: usize,
    pub hash: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ReaderLine {
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub visible: String,
    pub had_comment: bool,
}

pub(crate) fn short_sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))[..8].into()
}

/// True if `line` (without line ending) has 0..=3 leading spaces and opens a fenced code block.
pub(crate) fn fence_open(line: &str) -> Option<(char, usize, &str)> {
    let content = line.trim_start_matches(' ');
    if line.len() - content.len() >= 4 || content.starts_with('\t') {
        return None;
    }
    let mark = content.chars().next()?;
    if !matches!(mark, '`' | '~') {
        return None;
    }
    let run = content.chars().take_while(|c| *c == mark).count();
    if run < 3 {
        return None;
    }
    let info = &content[run..];
    if mark == '`' && info.contains('`') {
        return None;
    }
    Some((mark, run, info))
}

/// True if `line` (without line ending) closes an open code fence `(open, length)`.
pub(crate) fn fence_close(line: &str, open: char, length: usize) -> bool {
    let content = line.trim_start_matches(' ');
    if line.len() - content.len() >= 4 || content.starts_with('\t') {
        return false;
    }
    let run = content.chars().take_while(|c| *c == open).count();
    run >= length && content[run..].trim().is_empty()
}

/// Find the byte end (exclusive) of a CommonMark inline code span starting at byte 0 of `s` (which must start with `` ` ``).
pub(crate) fn inline_code_span_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let ticks = bytes.iter().take_while(|&&b| b == b'`').count();
    if ticks == 0 {
        return None;
    }
    let mut i = ticks;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|&&b| b == b'`').count();
            if run == ticks {
                return Some(i + run);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

/// Scan `text` once into real 1-based lines with HTML comments removed (respecting code fences and inline code spans).
///
/// An unclosed `<!--` hides everything through the end of the file so no partial comment leaks.
pub(crate) fn scan_reader_lines(text: &str) -> Vec<ReaderLine> {
    let mut out = Vec::new();
    let mut in_comment = false;
    let mut fence: Option<(char, usize)> = None;
    let mut byte_start = 0;

    for (idx, chunk) in text.split_inclusive('\n').enumerate() {
        let line_num = idx + 1;
        let byte_end = byte_start + chunk.len();
        let raw = chunk.strip_suffix('\n').unwrap_or(chunk);
        let raw = raw.strip_suffix('\r').unwrap_or(raw);

        if let Some((open, len)) = fence {
            if fence_close(raw, open, len) {
                fence = None;
            }
            out.push(ReaderLine {
                line: line_num,
                byte_start,
                byte_end,
                visible: raw.to_string(),
                had_comment: false,
            });
            byte_start = byte_end;
            continue;
        }

        if !in_comment {
            if let Some((mark, run, _)) = fence_open(raw) {
                fence = Some((mark, run));
                out.push(ReaderLine {
                    line: line_num,
                    byte_start,
                    byte_end,
                    visible: raw.to_string(),
                    had_comment: false,
                });
                byte_start = byte_end;
                continue;
            }
        }

        let mut visible = String::new();
        let mut had_comment = in_comment;
        let mut pos = 0;
        let bytes = raw.as_bytes();

        while pos < bytes.len() {
            if in_comment {
                had_comment = true;
                match raw[pos..].find("-->") {
                    Some(end) => {
                        pos += end + 3;
                        in_comment = false;
                        // Avoid doubling spaces at the seam where an inline comment was removed.
                        if visible.ends_with(' ')
                            && !visible.trim().is_empty()
                            && raw[pos..].starts_with(' ')
                        {
                            pos += 1;
                        }
                    }
                    None => {
                        pos = bytes.len();
                    }
                }
                continue;
            }

            if bytes[pos] == b'`' {
                if let Some(span_len) = inline_code_span_end(&raw[pos..]) {
                    visible.push_str(&raw[pos..pos + span_len]);
                    pos += span_len;
                    continue;
                }
                let run = bytes[pos..].iter().take_while(|&&b| b == b'`').count();
                visible.push_str(&raw[pos..pos + run]);
                pos += run;
                continue;
            }

            if raw[pos..].starts_with("<!--") {
                had_comment = true;
                in_comment = true;
                pos += 4;
                continue;
            }

            // Advance to next potential backtick or `<` for fast linear scanning.
            let next = bytes[pos + 1..]
                .iter()
                .position(|&b| b == b'`' || b == b'<')
                .map_or(bytes.len(), |off| pos + 1 + off);
            visible.push_str(&raw[pos..next]);
            pos = next;
        }

        if had_comment && !visible.trim().is_empty() {
            // Trim trailing spaces left only because a comment followed at end-of-line.
            if raw.trim_end().ends_with("-->") || in_comment {
                let trimmed = visible.trim_end_matches(' ').len();
                visible.truncate(trimmed);
            }
        }

        out.push(ReaderLine {
            line: line_num,
            byte_start,
            byte_end,
            visible,
            had_comment,
        });
        byte_start = byte_end;
    }

    out
}

/// Remove all HTML comments from a Markdown document, leaving what a blind reader or publisher sees.
pub fn strip_comments(text: &str) -> String {
    let scanned = scan_reader_lines(text);
    let mut out: Vec<&str> = Vec::new();
    let mut dropped_since_text = false;

    for row in &scanned {
        let blank = row.visible.trim().is_empty();
        if blank && row.had_comment {
            dropped_since_text = true;
            continue;
        }
        if blank {
            if dropped_since_text && (out.is_empty() || out.last().is_some_and(|l| l.is_empty())) {
                continue;
            }
            out.push("");
        } else {
            dropped_since_text = false;
            out.push(&row.visible);
        }
    }

    if dropped_since_text {
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
    }

    if out.is_empty() {
        return String::new();
    }
    let mut rendered = out.join("\n");
    if text.ends_with('\n') {
        rendered.push('\n');
    }
    rendered
}

/// Paragraphs as a reader sees them, with their real line ranges and raw byte ranges in `text`.
pub(crate) fn paragraphs_from_scan(scanned: &[ReaderLine]) -> Vec<(Paragraph, Range<usize>)> {
    let mut found = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let (mut start_line, mut end_line) = (0usize, 0usize);
    let (mut byte_start, mut byte_end) = (0usize, 0usize);

    let flush = |found: &mut Vec<(Paragraph, Range<usize>)>,
                 lines: &mut Vec<&str>,
                 start_line: usize,
                 end_line: usize,
                 byte_start: usize,
                 byte_end: usize| {
        if lines.is_empty() {
            return;
        }
        let body = lines.join("\n");
        lines.clear();
        let collapsed: Vec<_> = body.split_whitespace().collect();
        let text = collapsed.join(" ");
        let hash = short_sha256(&nfc(&text));
        let label = format!("p{}", found.len() + 1);
        found.push((
            Paragraph {
                label,
                line: start_line,
                end_line,
                hash,
                text,
            },
            byte_start..byte_end,
        ));
    };

    for row in scanned {
        if !row.visible.trim().is_empty() {
            if lines.is_empty() {
                start_line = row.line;
                byte_start = row.byte_start;
            }
            end_line = row.line;
            byte_end = row.byte_end;
            lines.push(&row.visible);
        } else if !row.had_comment && !lines.is_empty() {
            flush(
                &mut found, &mut lines, start_line, end_line, byte_start, byte_end,
            );
        }
    }
    flush(
        &mut found, &mut lines, start_line, end_line, byte_start, byte_end,
    );
    found
}

/// The reader-visible paragraphs of a Markdown document, numbered by their real lines.
pub fn paragraphs(text: &str) -> Vec<Paragraph> {
    let scanned = scan_reader_lines(text);
    paragraphs_from_scan(&scanned)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

/// The reader-visible paragraphs together with their byte ranges in `text`.
pub fn paragraphs_with_ranges(text: &str) -> Vec<(Paragraph, Range<usize>)> {
    let scanned = scan_reader_lines(text);
    paragraphs_from_scan(&scanned)
}

/// The 1-based line number of `byte_offset` in `text` (CRLF-safe).
pub fn line_at_byte(text: &str, byte_offset: usize) -> usize {
    let end = byte_offset.min(text.len());
    1 + text.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}
