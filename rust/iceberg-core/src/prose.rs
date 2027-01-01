//! CommonMark block structure, reader copy and source positions for one revision.
use crate::schema::SourceSpan;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::{OnceCell, RefCell},
    collections::BTreeMap,
    ops::Range,
};
use unicode_segmentation::UnicodeSegmentation;

pub type Documents = BTreeMap<String, ParsedMarkdown>;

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
    content_end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordRegion {
    pub hidden: bool,
    pub closed: bool,
    pub open_line: usize,
    pub close_line: usize,
    pub range: Range<usize>,
    pub slices: Vec<Range<usize>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub struct ParsedMarkdown {
    pub visible: String,
    pub line_starts: Vec<usize>,
    pub record_regions: Vec<RecordRegion>,
    pub paragraphs: Vec<Paragraph>,
    pub swallowed: Vec<usize>,
    // (visible start, source range) of each verbatim segment.
    segments: Vec<(usize, Range<usize>)>,
    // Emphasis marks, link brackets and targets: in the copy, not in a quote.
    markup: Vec<Range<usize>>,
    search: OnceCell<Search>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSpan {
    pub visible_range: Range<usize>,
    pub line: usize,
    pub end_line: usize,
    pub paragraphs: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpanResolution {
    Unique(ResolvedSpan),
    Missing,
    Ambiguous { count: usize },
}

pub fn short_sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))[..8].into()
}

pub fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl From<String> for ParsedMarkdown {
    fn from(text: String) -> Self {
        parse_markdown(&text)
    }
}
impl From<&str> for ParsedMarkdown {
    fn from(text: &str) -> Self {
        parse_markdown(text)
    }
}

impl ParsedMarkdown {
    pub fn line_of_byte(&self, byte: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= byte)
    }

    pub(crate) fn visible_line(&self, v: usize) -> usize {
        self.line_of_byte(self.raw(v))
    }
    fn raw(&self, v: usize) -> usize {
        let (start, range) = &self.segments[self.segments.partition_point(|(s, _)| *s <= v) - 1];
        range.start + (v - start)
    }

    fn shown(&self, raw: usize) -> usize {
        let i = self.segments.partition_point(|(_, r)| r.end <= raw);
        self.segments
            .get(i)
            .map_or(self.visible.len(), |(v, r)| v + raw.saturating_sub(r.start))
    }

    pub fn next_paragraph_after(&self, end: usize) -> Option<&Paragraph> {
        self.paragraphs
            .get(self.paragraphs.partition_point(|p| p.content_end <= end))
    }

    fn paragraph(&mut self, range: Range<usize>, text_ends: &[usize]) {
        let mut start = self.shown(range.start);
        let mut end = self.shown(range.end);
        let text = &self.visible[start..end];
        if text.trim().is_empty() {
            return;
        }
        start += text.len() - text.trim_start().len();
        end = start + text.trim().len();
        let last = self.raw(end - 1) + 1;
        // A closing emphasis marker or link destination after an inline
        // comment is not prose. HTML block tails have no Text event.
        let content_end = text_ends[..text_ends.partition_point(|&n| n <= last)]
            .last()
            .copied()
            .filter(|&n| n > range.start)
            .unwrap_or(last);
        let text = normalize_whitespace(&self.visible[start..end]);
        self.paragraphs.push(Paragraph {
            label: format!("p{}", self.paragraphs.len() + 1),
            line: self.visible_line(start),
            end_line: self.visible_line(end - 1),
            hash: short_sha256(&text),
            text,
            visible_range: start..end,
            content_end,
        });
    }

    fn region(
        &self,
        range: Range<usize>,
        hidden: bool,
        closed: bool,
        slices: Vec<Range<usize>>,
    ) -> RecordRegion {
        RecordRegion {
            open_line: self.line_of_byte(range.start),
            close_line: self.line_of_byte(range.end - 1),
            range,
            hidden,
            closed,
            slices,
        }
    }

    fn copy(&mut self, raw: &str, range: Range<usize>) {
        if !range.is_empty() {
            self.segments.push((self.visible.len(), range.clone()));
            self.visible.push_str(&raw[range]);
        }
    }

    // A whole-line comment between blocks leaves a blank line. Adjacent
    // comments and blanks need no additional separator.
    fn reader_copy(&mut self, raw: &str, comments: Vec<Range<usize>>) {
        let mut cursor = 0;
        for range in comments {
            let start = self.line_starts[self.line_of_byte(range.start) - 1];
            let end = self
                .line_starts
                .get(self.line_of_byte(range.end - 1))
                .copied()
                .unwrap_or(raw.len());
            let before = &raw[start..range.start];
            let after = &raw[range.end..end];
            let alone = before.trim().is_empty() && after.trim().is_empty();
            self.copy(raw, cursor..if alone { start } else { range.start });
            cursor = if alone {
                if self
                    .visible
                    .lines()
                    .next_back()
                    .is_some_and(|s| !s.trim().is_empty())
                    && raw[end..]
                        .lines()
                        .next()
                        .is_some_and(|s| !s.trim().is_empty())
                {
                    end - (after.len() - after.trim_end_matches(['\r', '\n']).len())
                } else {
                    end
                }
            } else if before.trim().is_empty() {
                range.end + after.len() - after.trim_start_matches([' ', '\t']).len()
            } else {
                range.end + usize::from(before.ends_with(' ') && after.starts_with(' '))
            };
        }
        self.copy(raw, cursor..raw.len());
    }
}

fn ikb_body(body: &str) -> Option<usize> {
    let text = body.trim_start();
    if !text.get(..3)?.eq_ignore_ascii_case("ikb") {
        return None;
    }
    let rest = &text[3..];
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then_some(body.len() - rest.len())
}

/// Scan outside literal code too for *unfinished* comments, which CommonMark
/// may treat as ordinary text. HTML event ranges omit block quote prefixes.
fn comments(doc: &mut ParsedMarkdown, raw: &str, code: &[Range<usize>], html: &[Range<usize>]) {
    let mut drops: Vec<Range<usize>> = Vec::new();
    let mut cursor = 0;
    while let Some(i) = raw[cursor..].find("<!--") {
        let open = cursor + i;
        if let Some(r) = code
            .get(code.partition_point(|r| r.end <= open))
            .filter(|r| r.start <= open)
        {
            cursor = r.end;
            continue;
        }
        cursor = open + 4;
        if raw[..open]
            .bytes()
            .rev()
            .take_while(|&b| b == b'\\')
            .count()
            % 2
            == 1
        {
            continue;
        }
        let short = raw[cursor..].starts_with('>') || raw[cursor..].starts_with("->");
        let close = if short {
            Some(cursor)
        } else {
            raw[cursor..].find("-->").map(|i| cursor + i)
        };
        let end = if short {
            cursor + 1 + usize::from(raw[cursor..].starts_with('-'))
        } else {
            close.map_or(raw.len(), |c| c + 3)
        };
        let body = cursor..close.unwrap_or(raw.len());
        let mut slices: Vec<_> = html[html.partition_point(|r| r.end <= body.start)..]
            .iter()
            .take_while(|r| r.start < body.end)
            .map(|r| r.start.max(body.start)..r.end.min(body.end))
            .collect();
        // Inline comments can be a single event, or plain text when incomplete.
        if slices.is_empty() {
            slices.push(body.clone());
        }
        if raw[body.clone()]
            .match_indices("<!--")
            .any(|(i, _)| ikb_body(&raw[body.start + i + 4..body.end]).is_some())
        {
            doc.swallowed.push(doc.line_of_byte(open));
        } else if let Some(first) = slices
            .iter()
            .position(|r| !raw[r.clone()].trim().is_empty())
        {
            if let Some(skip) = ikb_body(&raw[slices[first].clone()]) {
                slices.drain(..first);
                slices[0].start += skip;
                doc.record_regions
                    .push(doc.region(open..end, true, close.is_some(), slices));
            }
        }
        if let Some(last) = drops
            .last_mut()
            .filter(|r| raw[r.end..open].trim_matches([' ', '\t']).is_empty())
        {
            last.end = end;
        } else {
            drops.push(open..end);
        }
        cursor = end;
    }
    doc.record_regions.retain(|r| {
        r.hidden
            || !drops
                .get(drops.partition_point(|d| d.end <= r.range.start))
                .is_some_and(|d| d.contains(&r.range.start))
    });
    doc.record_regions.sort_by_key(|r| r.range.start);
    doc.reader_copy(raw, drops);
}

/// Read block boundaries before removing comments. In a tight list CommonMark
/// omits paragraph tags. HTML blocks may also have prose after a closing '-->'.
pub fn parse_markdown(raw: &str) -> ParsedMarkdown {
    let mut doc = ParsedMarkdown::default();
    doc.line_starts.push(0);
    doc.line_starts.extend(
        raw.match_indices('\n')
            .map(|(i, _)| i + 1)
            .filter(|i| *i < raw.len()),
    );
    let mut code = Vec::new();
    let mut html = Vec::new();
    let mut text_ends = Vec::new();
    let mut blocks = Vec::new();
    let mut fence = None;
    let mut tight: Option<Range<usize>> = None;
    let mut items = 0;
    let mut inside = false;
    // Markup runs from a tag's start to its first content, and from its last
    // content to its end.
    let mut mark = None;
    let mut content = 0;
    for (event, r) in Parser::new(raw).into_offset_iter() {
        match event {
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Link { .. } | Tag::Image { .. }) => {
                mark.get_or_insert(r.start);
            }
            Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Link | TagEnd::Image) => {
                doc.markup.push(mark.take().unwrap_or(content)..r.end);
                content = r.end;
            }
            Event::Start(_) | Event::End(_) => {}
            _ => {
                if let Some(start) = mark.take() {
                    doc.markup.push(start..r.start);
                }
                content = r.end;
            }
        }
        if matches!(
            event,
            Event::Start(
                Tag::Paragraph
                    | Tag::Heading { .. }
                    | Tag::CodeBlock(_)
                    | Tag::HtmlBlock
                    | Tag::List(_)
                    | Tag::BlockQuote(_)
            ) | Event::End(TagEnd::Item)
        ) {
            if let Some(range) = tight.take() {
                blocks.push(range);
            }
        }
        match event {
            Event::Start(Tag::Item) => items += 1,
            Event::End(TagEnd::Item) => items -= 1,
            Event::Start(Tag::Paragraph) => {
                blocks.push(r);
                inside = true;
            }
            Event::Start(Tag::Heading { .. }) => inside = true,
            Event::Start(Tag::HtmlBlock) => {
                if raw[r.clone()].starts_with("<!--") {
                    blocks.push(r);
                }
                inside = true;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                inside = true;
                code.push(r.clone());
                if matches!(kind, CodeBlockKind::Fenced(info) if info.split_whitespace().next().is_some_and(|s| s.eq_ignore_ascii_case("ikb")))
                {
                    fence = Some(doc.region(r, false, true, vec![]));
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(region) = fence.take() {
                    doc.record_regions.push(region);
                }
                inside = false;
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::HtmlBlock) => {
                inside = false
            }
            Event::Html(_) => html.push(r),
            Event::Text(_) if fence.is_some() => {
                if let Some(f) = &mut fence {
                    f.slices.push(r);
                }
            }
            Event::Text(_) | Event::Code(_) | Event::InlineHtml(_) => {
                if !matches!(event, Event::InlineHtml(_)) && !raw[r.clone()].trim().is_empty() {
                    text_ends.push(r.end);
                }
                if matches!(event, Event::Code(_)) {
                    code.push(r.clone());
                }
                if items > 0 && !inside {
                    tight.get_or_insert(r.clone()).end = r.end;
                }
            }
            _ => {}
        }
    }
    comments(&mut doc, raw, &code, &html);
    for block in blocks {
        doc.paragraph(block, &text_ends);
    }
    doc
}

pub fn strip_comments(raw: &str) -> String {
    parse_markdown(raw).visible
}
pub fn paragraphs(raw: &str) -> Vec<Paragraph> {
    parse_markdown(raw).paragraphs
}

/// Only explicit quotes need this index. Map a normalized byte to a visible
/// one by the cumulative shift at the last whitespace, markup or record fence.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Search {
    text: String,
    shifts: Vec<(usize, usize)>,
    boundaries: Vec<bool>,
    // Validation and edit comparison share each result in this revision.
    quotes: RefCell<BTreeMap<String, SpanResolution>>,
}

impl Search {
    fn new(doc: &ParsedMarkdown) -> Self {
        let mut index = Search::default();
        let mut skips: Vec<_> = doc
            .record_regions
            .iter()
            .filter(|r| !r.hidden)
            .map(|r| (&r.range, true))
            .chain(doc.markup.iter().map(|r| (r, false)))
            .map(|(r, parts)| (doc.shown(r.start), doc.shown(r.end), parts))
            .collect();
        skips.sort_unstable();
        skips.push((doc.visible.len(), doc.visible.len(), false));
        let mut start = 0;
        let mut space = false;
        for (from, to, parts) in skips {
            for (i, c) in doc.visible[start..from].char_indices() {
                if c.is_whitespace() {
                    space = true;
                    continue;
                }
                if space && !index.text.is_empty() {
                    index.text.push(' ');
                }
                space = false;
                let shift = start + i - index.text.len();
                if index.shifts.last().is_none_or(|&(_, s)| s != shift) {
                    index.shifts.push((index.text.len(), shift));
                }
                index.text.push(c);
            }
            space |= parts;
            start = to;
        }
        index.boundaries = vec![false; index.text.len() + 1];
        for (i, word) in index.text.split_word_bound_indices() {
            index.boundaries[i] = true;
            // UAX #29 breaks between Han and Hiragana but groups Katakana.
            if word.starts_with(|c| matches!(c, 'ァ'..='ヿ' | 'ㇰ'..='ㇿ' | 'ｦ'..='ﾟ')) {
                for (j, _) in word.grapheme_indices(true) {
                    index.boundaries[i + j] = true;
                }
            }
        }
        index.boundaries[index.text.len()] = true;
        index
    }
    fn visible(&self, pos: usize) -> usize {
        pos + self.shifts[self.shifts.partition_point(|&(start, _)| start <= pos) - 1].1
    }
}

pub fn resolve_span(doc: &ParsedMarkdown, span: &SourceSpan) -> SpanResolution {
    let quote = normalize_whitespace(span.quote.as_deref().unwrap_or_default());
    let index = doc.search.get_or_init(|| Search::new(doc));
    if let Some(hit) = index.quotes.borrow().get(&quote) {
        return hit.clone();
    }
    // Copied from the source, a quote carries the same markup.
    let needle = Search::new(&parse_markdown(&quote)).text;
    if needle.is_empty() {
        return SpanResolution::Missing;
    }
    let mut count = 0;
    let mut cursor = 0;
    let mut hit = 0;
    while let Some(i) = index.text[cursor..].find(&needle) {
        let start = cursor + i;
        if index.boundaries[start] && index.boundaries[start + needle.len()] {
            count += 1;
            hit = start;
        }
        // Count overlapping matches too.
        cursor = start + needle.chars().next().unwrap().len_utf8();
    }
    let result = match count {
        0 => SpanResolution::Missing,
        1 => {
            let start = index.visible(hit);
            let end = index.visible(hit + needle.len() - 1) + 1;
            SpanResolution::Unique(ResolvedSpan {
                line: doc.visible_line(start),
                end_line: doc.visible_line(end - 1),
                paragraphs: doc
                    .paragraphs
                    .partition_point(|p| p.visible_range.end <= start)
                    ..doc
                        .paragraphs
                        .partition_point(|p| p.visible_range.start < end),
                visible_range: start..end,
            })
        }
        count => SpanResolution::Ambiguous { count },
    };
    index.quotes.borrow_mut().insert(quote, result.clone());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_ignore_emphasis_and_links() {
        let doc = parse_markdown(concat!(
            "\"Ever heard of the [Heavenly *Doctor*](../kb/a_(b).md)?\" he ***really*** asked.\n\n",
            "**Un**likely, [<!-- x -->she said][ref]. 2 * 3 * 4. snake_case_name\n\n[ref]: b.md\n",
        ));
        let line = |quote: &str| {
            let span = SourceSpan {
                doc_id: "a.md".into(),
                quote: Some(quote.into()),
                uri: None,
            };
            match resolve_span(&doc, &span) {
                SpanResolution::Unique(hit) => hit.line,
                _ => 0,
            }
        };
        for quote in [
            "heard of the Heavenly Doctor?\" he really asked.",
            "the [Heavenly *Doctor*](../kb/a_(b).md)?\" he ***really***",
            "Doctor",
        ] {
            assert_eq!(line(quote), 1, "{quote}");
        }
        for quote in ["Unlikely, she said.", "2 * 3 * 4.", "snake_case_name"] {
            assert_eq!(line(quote), 3, "{quote}");
        }
        for quote in ["kb", "Un", "the Heavenly asked"] {
            assert_eq!(line(quote), 0, "{quote}");
        }
    }

    #[test]
    fn literal_code_is_never_a_record_and_never_stripped() {
        let raw = "- ```md\n  <!-- ikb\n  :: c:a [Char committed] {\"name\":\"Ann\"}\n  -->\n  ```\n\nIntro paragraph.\n\n    <!-- indented literal -->\n\n`<!--\nmultiline inline literal\n-->`\n";
        let doc = parse_markdown(raw);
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
        assert_eq!(res.paragraphs, 0..2);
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
