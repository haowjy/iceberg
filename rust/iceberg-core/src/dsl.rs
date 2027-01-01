//! The Line-DSL: one record or directive per line, in a `*.ikb` file, a hidden `<!-- ikb` comment,
//! or a visible fenced `ikb` block of a `.md` file.
use super::*;
use crate::prose::{
    fence_close, fence_open, inline_code_span_end, paragraphs_from_scan, scan_reader_lines,
};
use serde_json::{Map, Value};
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceLocation {
    pub file: String,
    pub line: usize,
}

/// The paragraph a hidden `<!-- ikb` record belongs to (worked out from where it sits, never stored).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Passage {
    pub file: String,
    pub line: usize,
    pub end_line: usize,
    pub paragraph: String,
    pub hash: String,
    pub quote: String,
}

/// One non-empty line inside a visible `ikb` fence or a hidden `<!-- ikb` comment of a `.md` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdRecordLine {
    pub line: usize,
    /// Exact byte range of the trimmed line content inside the source Markdown text.
    pub range: Range<usize>,
    /// True if inside `<!-- ikb ... -->`; false if inside a visible ` ```ikb ` fence.
    pub hidden: bool,
    /// True if `-->` closed the hidden comment on this same line right after this text.
    pub closed_on_same_line: bool,
}

/// One hidden `<!-- ikb ... -->` comment block in a Markdown file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenBlock {
    pub open_line: usize,
    pub close_line: usize,
    /// Exact byte range from `<!--` through the closing `-->`.
    pub byte_range: Range<usize>,
    pub lines: Vec<MdRecordLine>,
    /// The paragraph right below this comment, if any (no blank line between them).
    pub attached: Option<Passage>,
}

/// The result of scanning one Markdown file for visible `ikb` fences and hidden `<!-- ikb` comments.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MdScan {
    pub fence_lines: Vec<MdRecordLine>,
    pub hidden_blocks: Vec<HiddenBlock>,
    pub errors: Vec<ParseDiagnostic>,
}

/// `@reviewed-at`: the paragraphs and records a chapter's notes were last checked against.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReviewedAtDirective {
    pub file: String,
    pub line: usize,
    pub page: Option<i64>,
    pub records: Option<String>,
    /// Paragraph label and hash, in the order written.
    pub paragraphs: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AllowedBy {
    Author,
    Agent,
}

/// `@allow`: accept one warning on `target` until it or a record in `refs` changes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AllowDirective {
    pub file: String,
    pub line: usize,
    pub code: String,
    pub target: String,
    pub refs: Vec<String>,
    pub hash: String,
    pub by: AllowedBy,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParseDiagnostic {
    pub file: String,
    pub line: usize,
    pub rule_id: String,
    pub code: String,
    pub message: String,
    pub advice: String,
}

/// A line with an error adds nothing to `maps`. Records are not checked against the schema here:
/// `validate_raw_maps` does that, `locations` says where each one was written, and `passages`
/// says which paragraph a hidden `<!-- ikb` record without explicit `spans` belongs to.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParseResult {
    pub maps: RawKbMaps,
    pub locations: BTreeMap<String, SourceLocation>,
    pub passages: BTreeMap<String, Passage>,
    pub stamps: Vec<ReviewedAtDirective>,
    pub allows: Vec<AllowDirective>,
    pub errors: Vec<ParseDiagnostic>,
}

/// Fields that hold a record ID or a list of them. IDs are NFC everywhere, or a reference would miss its target.
const ID_FIELDS: &[&str] = &[
    "id",
    "actors",
    "addressed_to",
    "at_risk",
    "closed_by",
    "delivery_id",
    "dst",
    "enforced_by",
    "event_id",
    "fact_id",
    "for_char",
    "frame_id",
    "holder",
    "home_place_id",
    "kills",
    "leader_id",
    "location_id",
    "mentions",
    "narrator_id",
    "observers",
    "origin_event_id",
    "parent_id",
    "parent_place_id",
    "participants",
    "payoff_event_id",
    "posthumous_actors",
    "recipient_id",
    "referenced_event_id",
    "setup_event_id",
    "source_event",
    "src",
    "supersedes",
    "target",
    "waiver_ref",
];

pub(crate) fn is_id_field(name: &str) -> bool {
    ID_FIELDS.contains(&name)
}

const RECORD_ADVICE: &str =
    "Write it in one of the forms that 'ikb skill show schema' lists, on one line";
const COMMENT_CLOSE_MSG: &str = "'-->' inside a hidden ikb block ends the HTML comment early";
const COMMENT_CLOSE_ADVICE: &str = "Write '--\\u003e' inside JSON strings instead of '-->'";

struct Problem {
    code: Code,
    message: String,
    advice: String,
}

impl Problem {
    fn invalid(message: impl Into<String>, advice: impl Into<String>) -> Self {
        Self {
            code: RECORD_INVALID,
            message: message.into(),
            advice: advice.into(),
        }
    }
}

/// The one spelling an ID has in every record.
pub fn nfc(text: &str) -> String {
    text.nfc().collect()
}

struct Cursor<'a>(&'a str);

impl<'a> Cursor<'a> {
    fn eat(&mut self, literal: &str) -> Option<()> {
        self.0 = self.0.strip_prefix(literal)?;
        Some(())
    }
    fn skip(&mut self) {
        self.0 = self.0.trim_start();
    }
    fn gap(&mut self) -> Option<()> {
        let before = self.0.len();
        self.skip();
        (self.0.len() < before).then_some(())
    }
    /// Characters up to whitespace or `stop`, at least one.
    fn word(&mut self, stop: &[char]) -> Option<&'a str> {
        let end = self
            .0
            .find(|c: char| c.is_whitespace() || stop.contains(&c))
            .unwrap_or(self.0.len());
        let (word, rest) = self.0.split_at(end);
        self.0 = rest;
        (!word.is_empty()).then_some(word)
    }
    fn quoted(&mut self) -> Option<String> {
        let mut values = serde_json::Deserializer::from_str(self.0).into_iter::<String>();
        let text = values.next()?.ok()?;
        self.0 = &self.0[values.byte_offset()..];
        Some(text)
    }
    /// One argument of a call, and the `end` that closes it.
    fn argument(&mut self, end: char) -> Option<&'a str> {
        self.skip();
        let word = self.word(&[end])?;
        self.close(end)?;
        Some(word)
    }
    fn close(&mut self, end: char) -> Option<()> {
        self.skip();
        self.eat(end.encode_utf8(&mut [0; 4]))
    }
}

struct RecordLine<'a> {
    map: &'static str,
    header: Vec<(&'static str, Value)>,
    json: &'a str,
}

fn record_line(line: &str) -> Option<RecordLine<'_>> {
    let mut c = Cursor(line);
    let (map, mut header) = if c.eat("::").is_some() {
        c.gap()?;
        let id = c.word(&[])?;
        c.gap()?;
        c.eat("[")?;
        let kind = c.word(&[])?;
        c.gap()?;
        ("nodes", vec![("id", id.into()), ("kind", kind.into())])
    } else {
        let (map, mut header): (_, Vec<(_, Value)>) = if c.eat("delivery(").is_some() {
            (
                "deliveries",
                vec![
                    ("recipient_id", c.argument(',')?.into()),
                    ("channel", c.argument(')')?.into()),
                ],
            )
        } else if c.eat("believes(").is_some() {
            (
                "beliefs",
                vec![
                    ("holder", c.argument(',')?.into()),
                    ("target", c.argument(',')?.into()),
                    ("epistemic_state", c.argument(')')?.into()),
                ],
            )
        } else if c.eat("reader_knows(").is_some() {
            let target = c.argument(',')?;
            let page = match c.argument(',')? {
                "-" => Value::Null,
                page => page.parse::<i64>().ok()?.into(),
            };
            (
                "reader",
                vec![
                    ("target", target.into()),
                    ("revealed_at_page", page),
                    ("reliability", c.argument(')')?.into()),
                ],
            )
        } else if c.eat("signal(").is_some() {
            c.skip();
            let concept = if c.0.starts_with('"') {
                let concept = c.quoted()?;
                c.close(',')?;
                concept
            } else {
                c.argument(',')?.into()
            };
            let target = match c.argument(',')? {
                "-" => Value::Null,
                target => target.into(),
            };
            let value = serde_json::from_str(c.argument(')')?).ok()?;
            (
                "signals",
                vec![
                    ("concept", concept.into()),
                    ("target", target),
                    ("value", value),
                ],
            )
        } else {
            let src = c.word(&[])?;
            c.gap()?;
            c.eat("-")?;
            let rel = c.word(&['-'])?;
            c.eat("->")?;
            c.gap()?;
            let dst = c.word(&[])?;
            (
                "edges",
                vec![
                    ("src", src.into()),
                    ("rel", rel.into()),
                    ("dst", dst.into()),
                ],
            )
        };
        c.gap()?;
        header.push(("id", c.word(&[]).filter(|id| id.starts_with('^'))?.into()));
        c.gap()?;
        c.eat("[")?;
        (map, header)
    };
    header.push(("canon_status", c.word(&[']'])?.into()));
    c.eat("]")?;
    c.gap()?;
    c.0.starts_with('{').then_some(RecordLine {
        map,
        header,
        json: c.0,
    })
}

fn normalize_ids(fields: &mut Map<String, Value>) {
    fn normalize(value: &mut Value) {
        match value {
            Value::String(id) => *id = nfc(id),
            Value::Array(ids) => ids.iter_mut().for_each(normalize),
            _ => {}
        }
    }
    for (key, value) in fields.iter_mut() {
        match value {
            Value::Object(inner) if key == "stakes" || key == "props" => normalize_ids(inner),
            _ if is_id_field(key) => normalize(value),
            _ => {}
        }
    }
}

fn parse_record(line: &str) -> Result<(&'static str, String, Value), Problem> {
    let RecordLine { map, header, json } = record_line(line)
        .ok_or_else(|| Problem::invalid("unrecognized DSL syntax", RECORD_ADVICE))?;
    let mut fields: Map<String, Value> = serde_json::from_str(json).map_err(|e| {
        Problem::invalid(
            format!("invalid JSON tail: {e}"),
            "Correct the JSON object at the end of the line",
        )
    })?;
    for (key, value) in header {
        if let Some(body) = fields.get(key) {
            let same = match (&value, body) {
                (Value::String(a), Value::String(b)) => nfc(a) == nfc(b),
                (a, b) => a == b,
            };
            if !same {
                return Err(Problem::invalid(
                    format!("conflicting header/body field '{key}': header={value}, body={body}"),
                    format!("Remove {key} from the JSON, or make it {value}"),
                ));
            }
        }
        fields.insert(key.into(), value);
    }
    normalize_ids(&mut fields);
    let id = fields["id"].as_str().unwrap_or_default().to_string();
    for clock in ["story", "page"] {
        let bound = |end: &str| fields.get(&format!("valid_{end}_{clock}"))?.as_i64();
        if let (Some(from), Some(until)) = (bound("from"), bound("until")) {
            if from >= until {
                return Err(Problem {
                    code: INTERVAL_INVERTED,
                    message: format!("invalid {clock} interval [{from}, {until})"),
                    advice: format!(
                        "Set valid_until_{clock} on {id} later than valid_from_{clock} ({from})"
                    ),
                });
            }
        }
    }
    Ok((map, id, fields.into()))
}

/// The `key=value` pairs of a directive. A value is a word, a quoted string or a `[list]`.
struct Args<'a> {
    form: &'static str,
    values: BTreeMap<&'a str, Vec<String>>,
}

impl<'a> Args<'a> {
    fn read(form: &'static str, text: &'a str, known: &[&str]) -> Result<Self, Problem> {
        let mut args = Args {
            form,
            values: BTreeMap::new(),
        };
        let mut c = Cursor(text);
        c.skip();
        while !c.0.is_empty() {
            let (key, value) = Self::pair(&mut c)
                .ok_or_else(|| args.bad(format!("expected key=value at {:?}", c.0)))?;
            if !known.contains(&key) {
                return Err(args.bad(format!("unknown argument '{key}'")));
            }
            if args.values.insert(key, value).is_some() {
                return Err(args.bad(format!("'{key}' is given twice")));
            }
        }
        Ok(args)
    }

    fn pair(c: &mut Cursor<'a>) -> Option<(&'a str, Vec<String>)> {
        let key = c.word(&['=', ','])?;
        c.eat("=")?;
        let value = if c.eat("[").is_some() {
            let (list, rest) = c.0.split_once(']')?;
            c.0 = rest;
            list.split(',')
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect()
        } else if c.0.starts_with('"') {
            vec![c.quoted()?]
        } else {
            vec![c.word(&[','])?.to_string()]
        };
        let end = c.0.len();
        c.skip();
        let _ = c.eat(",");
        c.skip();
        (c.0.is_empty() || c.0.len() < end).then_some((key, value))
    }

    fn bad(&self, message: impl Into<String>) -> Problem {
        Problem::invalid(message, format!("Write it as {}", self.form))
    }

    fn list(&mut self, key: &str) -> Vec<String> {
        self.values.remove(key).unwrap_or_default()
    }

    fn one(&mut self, key: &str) -> Result<Option<String>, Problem> {
        match self.values.remove(key).as_deref() {
            None => Ok(None),
            Some([value]) if !value.trim().is_empty() => Ok(Some(value.clone())),
            Some(_) => Err(self.bad(format!("'{key}' takes one value"))),
        }
    }

    fn need(&mut self, key: &str) -> Result<String, Problem> {
        self.one(key)?
            .ok_or_else(|| self.bad(format!("'{key}' is missing")))
    }

    fn hash(&self, key: &str, value: &str) -> Result<String, Problem> {
        if value.len() == 8 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(value.to_ascii_lowercase())
        } else {
            Err(self.bad(format!("'{key}' must be 8 hex digits, not {value:?}")))
        }
    }
}

fn reviewed_at(text: &str, at: &SourceLocation) -> Result<ReviewedAtDirective, Problem> {
    let mut args = Args::read(
        "@reviewed-at page=12 records=0a1b2c3d paragraphs=[p1:0a1b2c3d, p2:4e5f6a7b]; page and records are optional",
        text,
        &["page", "records", "paragraphs"],
    )?;
    let page = args
        .one("page")?
        .map(|page| {
            page.parse()
                .map_err(|_| args.bad(format!("'page' must be a whole number, not {page:?}")))
        })
        .transpose()?;
    let records = args
        .one("records")?
        .map(|hash| args.hash("records", &hash))
        .transpose()?;
    if !args.values.contains_key("paragraphs") {
        return Err(args.bad("'paragraphs' is missing"));
    }
    let mut paragraphs: Vec<(String, String)> = Vec::new();
    for item in args.list("paragraphs") {
        let (label, hash) = item
            .rsplit_once(':')
            .filter(|(label, _)| !label.is_empty())
            .ok_or_else(|| args.bad(format!("expected label:hash, not {item:?}")))?;
        if paragraphs.iter().any(|(seen, _)| seen == label) {
            return Err(args.bad(format!("paragraph '{label}' is given twice")));
        }
        paragraphs.push((label.into(), args.hash(label, hash)?));
    }
    Ok(ReviewedAtDirective {
        file: at.file.clone(),
        line: at.line,
        page,
        records,
        paragraphs,
    })
}

fn allow(text: &str, at: &SourceLocation) -> Result<AllowDirective, Problem> {
    const FORM: &str = "@allow(CODE, target=ID, refs=[ID, ID], hash=0a1b2c3d, by=author, reason=\"why\"); refs is optional";
    let (code, rest) = text
        .strip_suffix(')')
        .and_then(|inner| inner.split_once(','))
        .ok_or_else(|| {
            Problem::invalid("unrecognized @allow syntax", format!("Write it as {FORM}"))
        })?;
    let mut args = Args::read(FORM, rest, &["target", "refs", "hash", "by", "reason"])?;
    let code = code.trim();
    if !CODES.iter().any(|known| known.code == code) {
        return Err(args.bad(format!("unknown diagnostic code {code:?}")));
    }
    let hash = args.need("hash")?;
    Ok(AllowDirective {
        file: at.file.clone(),
        line: at.line,
        code: code.into(),
        target: nfc(&args.need("target")?),
        refs: args.list("refs").iter().map(|id| nfc(id)).collect(),
        hash: args.hash("hash", &hash)?,
        by: match args.need("by")?.as_str() {
            "author" => AllowedBy::Author,
            "agent" => AllowedBy::Agent,
            other => return Err(args.bad(format!("'by' must be author or agent, not {other:?}"))),
        },
        reason: args.need("reason")?,
    })
}

fn trimmed_range(base: usize, s: &str) -> Option<Range<usize>> {
    let start = s.len() - s.trim_start().len();
    let trimmed = s[start..].trim_end();
    (!trimmed.is_empty()).then_some(base + start..base + start + trimmed.len())
}

/// Returns the remainder after `ikb` if `after_open` (immediately after `<!--`) opens a hidden `ikb` block.
fn ikb_comment_rest(after_open: &str) -> Option<(usize, &str)> {
    let lead = after_open.len() - after_open.trim_start_matches([' ', '\t']).len();
    let rest = after_open[lead..].strip_prefix("ikb")?;
    if rest.is_empty() || rest.starts_with([' ', '\t']) {
        Some((lead + 3, rest))
    } else {
        None
    }
}

fn scan_error(file: &str, line: usize, message: &str, advice: &str) -> ParseDiagnostic {
    ParseDiagnostic {
        file: file.into(),
        line,
        rule_id: RECORD_INVALID.rule.into(),
        code: RECORD_INVALID.code.into(),
        message: message.into(),
        advice: advice.into(),
    }
}

/// Scan a Markdown file for visible fenced `ikb` blocks and hidden `<!-- ikb` comments.
pub fn scan_markdown(file: &str, text: &str) -> MdScan {
    enum Comment {
        Other,
        Ikb {
            open_line: usize,
            open_byte: usize,
            lines: Vec<MdRecordLine>,
        },
    }

    let mut scan = MdScan::default();
    let mut fence: Option<(char, usize, bool)> = None;
    let mut comment: Option<Comment> = None;
    let mut byte_start = 0usize;

    for (idx, chunk) in text.split_inclusive('\n').enumerate() {
        let line_num = idx + 1;
        let line_end = byte_start + chunk.len();
        let raw = chunk.strip_suffix('\n').unwrap_or(chunk);
        let raw = raw.strip_suffix('\r').unwrap_or(raw);

        if let Some((open, length, ikb)) = fence {
            if fence_close(raw, open, length) {
                fence = None;
            } else if ikb {
                if let Some(range) = trimmed_range(byte_start, raw) {
                    scan.fence_lines.push(MdRecordLine {
                        line: line_num,
                        range,
                        hidden: false,
                        closed_on_same_line: false,
                    });
                }
            }
            byte_start = line_end;
            continue;
        }

        // Indented code blocks (4+ spaces or tab) only apply outside comments and fences.
        let mut pos = 0usize;
        if comment.is_none() {
            if let Some((mark, run, info)) = fence_open(raw) {
                let ikb = info.split_whitespace().next() == Some("ikb");
                fence = Some((mark, run, ikb));
                byte_start = line_end;
                continue;
            }
            let content = raw.trim_start_matches(' ');
            if raw.len() - content.len() >= 4 || content.starts_with('\t') {
                byte_start = line_end;
                continue;
            }
        }

        let bytes = raw.as_bytes();
        while pos < bytes.len() || matches!(comment, Some(Comment::Ikb { .. })) {
            match comment.take() {
                Some(Comment::Other) => {
                    if let Some(rel) = raw[pos..].find("-->") {
                        pos += rel + 3;
                    } else {
                        comment = Some(Comment::Other);
                        break;
                    }
                }
                Some(Comment::Ikb {
                    open_line,
                    open_byte,
                    mut lines,
                }) => {
                    if let Some(rel) = raw[pos..].find("-->") {
                        let before = &raw[pos..pos + rel];
                        let after = &raw[pos + rel + 3..];
                        let close_byte = byte_start + pos + rel + 3;
                        let before_empty = before.trim().is_empty();
                        let after_empty = after.trim().is_empty();
                        if !before_empty && !after_empty {
                            scan.errors.push(scan_error(
                                file,
                                line_num,
                                COMMENT_CLOSE_MSG,
                                COMMENT_CLOSE_ADVICE,
                            ));
                            scan.hidden_blocks.push(HiddenBlock {
                                open_line,
                                close_line: line_num,
                                byte_range: open_byte..close_byte,
                                lines,
                                attached: None,
                            });
                            break;
                        }
                        if let Some(range) = trimmed_range(byte_start + pos, before) {
                            lines.push(MdRecordLine {
                                line: line_num,
                                range,
                                hidden: true,
                                closed_on_same_line: true,
                            });
                        }
                        scan.hidden_blocks.push(HiddenBlock {
                            open_line,
                            close_line: line_num,
                            byte_range: open_byte..close_byte,
                            lines,
                            attached: None,
                        });
                        pos += rel + 3;
                        if after_empty {
                            break;
                        }
                    } else {
                        if let Some(range) = trimmed_range(byte_start + pos, &raw[pos..]) {
                            lines.push(MdRecordLine {
                                line: line_num,
                                range,
                                hidden: true,
                                closed_on_same_line: false,
                            });
                        }
                        comment = Some(Comment::Ikb {
                            open_line,
                            open_byte,
                            lines,
                        });
                        break;
                    }
                }
                None => {
                    if pos >= bytes.len() {
                        break;
                    }
                    if bytes[pos] == b'`' {
                        if let Some(span_len) = inline_code_span_end(&raw[pos..]) {
                            pos += span_len;
                        } else {
                            pos += bytes[pos..].iter().take_while(|&&b| b == b'`').count();
                        }
                        continue;
                    }
                    if raw[pos..].starts_with("<!--") {
                        let open_byte = byte_start + pos;
                        let after_open = &raw[pos + 4..];
                        if let Some((ikb_off, rest)) = ikb_comment_rest(after_open) {
                            let rest_pos = pos + 4 + ikb_off;
                            if let Some(rel) = rest.find("-->") {
                                let inner = &rest[..rel];
                                let after = &rest[rel + 3..];
                                let close_byte = byte_start + rest_pos + rel + 3;
                                let after_trim = after.trim();
                                if !after_trim.is_empty() && !after_trim.starts_with("<!--") {
                                    // Could be prose after a valid single-line comment OR broken JSON from `-->` inside a record!
                                    // If `inner` has an unclosed `{` or `"` or fails as a record when `after` closes it, it's early `-->`.
                                    let looks_early = !inner.trim().is_empty()
                                        && (after.contains("-->")
                                            || after.trim_start().starts_with('"')
                                            || record_line(inner.trim()).is_none()
                                                && inner.contains('{'));
                                    if looks_early {
                                        scan.errors.push(scan_error(
                                            file,
                                            line_num,
                                            COMMENT_CLOSE_MSG,
                                            COMMENT_CLOSE_ADVICE,
                                        ));
                                        break;
                                    }
                                }
                                let mut lines = Vec::new();
                                if let Some(range) = trimmed_range(byte_start + rest_pos, inner) {
                                    lines.push(MdRecordLine {
                                        line: line_num,
                                        range,
                                        hidden: true,
                                        closed_on_same_line: true,
                                    });
                                }
                                scan.hidden_blocks.push(HiddenBlock {
                                    open_line: line_num,
                                    close_line: line_num,
                                    byte_range: open_byte..close_byte,
                                    lines,
                                    attached: None,
                                });
                                pos = rest_pos + rel + 3;
                            } else {
                                let mut lines = Vec::new();
                                if let Some(range) = trimmed_range(byte_start + rest_pos, rest) {
                                    lines.push(MdRecordLine {
                                        line: line_num,
                                        range,
                                        hidden: true,
                                        closed_on_same_line: false,
                                    });
                                }
                                comment = Some(Comment::Ikb {
                                    open_line: line_num,
                                    open_byte,
                                    lines,
                                });
                                break;
                            }
                        } else if let Some(rel) = after_open.find("-->") {
                            pos += 4 + rel + 3;
                        } else {
                            comment = Some(Comment::Other);
                            break;
                        }
                        continue;
                    }
                    pos = bytes[pos + 1..]
                        .iter()
                        .position(|&b| b == b'`' || b == b'<')
                        .map_or(bytes.len(), |off| pos + 1 + off);
                }
            }
        }
        byte_start = line_end;
    }

    if let Some(Comment::Ikb { open_line, .. }) = comment {
        scan.errors.push(scan_error(
            file,
            open_line,
            "unclosed '<!-- ikb' comment",
            "Close the comment with '-->'",
        ));
    }

    if !scan.hidden_blocks.is_empty() {
        let reader_lines = scan_reader_lines(text);
        let paragraphs = paragraphs_from_scan(&reader_lines);
        let para_at = |target_line: usize| -> Option<Passage> {
            paragraphs
                .iter()
                .find(|(p, _)| p.line <= target_line && target_line <= p.end_line)
                .map(|(p, _)| Passage {
                    file: file.into(),
                    line: p.line,
                    end_line: p.end_line,
                    paragraph: p.label.clone(),
                    hash: p.hash.clone(),
                    quote: p.text.clone(),
                })
        };
        for block in &mut scan.hidden_blocks {
            // Check prose immediately after `-->` on the closing line first.
            if let Some(row) = reader_lines.get(block.close_line - 1) {
                let rem = &text[block.byte_range.end.min(row.byte_end)..row.byte_end];
                if !crate::prose::strip_comments(rem).trim().is_empty() {
                    block.attached = para_at(block.close_line);
                    continue;
                }
            }
            // Otherwise skip adjacent comment-only lines until prose (attach) or blank line / EOF (unattached).
            for row in reader_lines.iter().skip(block.close_line) {
                if !row.visible.trim().is_empty() {
                    block.attached = para_at(row.line);
                    break;
                }
                if !row.had_comment {
                    break;
                }
            }
        }
    }

    scan
}

fn has_explicit_spans(record: &Value) -> bool {
    record
        .get("spans")
        .and_then(Value::as_array)
        .is_some_and(|spans| !spans.is_empty())
}

impl ParseResult {
    fn read(
        &mut self,
        line: &str,
        at: &SourceLocation,
        attached: Option<&Passage>,
    ) -> Result<(), Problem> {
        if line.starts_with('@') {
            if let Some(text) = line.strip_prefix("@allow(") {
                self.allows.push(allow(text, at)?);
                return Ok(());
            }
            let (name, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if name != "@reviewed-at" {
                return Err(Problem::invalid(
                    format!("unknown directive {name:?}"),
                    "Use @reviewed-at or @allow(...)",
                ));
            }
            self.stamps.push(reviewed_at(rest, at)?);
            return Ok(());
        }
        let (map, id, record) = parse_record(line)?;
        if let Some(first) = self.locations.get(&id) {
            return Err(Problem {
                code: ID_DUPLICATED,
                message: format!(
                    "duplicate record ID {id:?}: {}:{} and {}:{}",
                    first.file, first.line, at.file, at.line
                ),
                advice: format!(
                    "Merge the two lines, or give the record at {}:{} its own ID",
                    at.file, at.line
                ),
            });
        }
        if let Some(passage) = attached {
            if !has_explicit_spans(&record) {
                self.passages.insert(id.clone(), passage.clone());
            }
        }
        self.maps
            .map_mut(map)
            .insert(id.clone(), record.to_string());
        self.locations.insert(id, at.clone());
        Ok(())
    }
}

fn is_markdown_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

/// Parse `(path, text)` files as one knowledge base. A `.md` path is read for its hidden `<!-- ikb` comments and
/// visible fenced `ikb` blocks.
pub fn parse_dsl_files(files: &[(String, String)]) -> ParseResult {
    let mut result = ParseResult::default();
    for (file, text) in files {
        if is_markdown_path(file) {
            let scan = scan_markdown(file, text);
            result.errors.extend(scan.errors);
            let mut items: Vec<(usize, &str, Option<&Passage>, bool)> = Vec::new();
            for line in &scan.fence_lines {
                items.push((line.line, &text[line.range.clone()], None, false));
            }
            for block in &scan.hidden_blocks {
                for line in &block.lines {
                    items.push((
                        line.line,
                        &text[line.range.clone()],
                        block.attached.as_ref(),
                        line.closed_on_same_line,
                    ));
                }
            }
            items.sort_by_key(|(num, ..)| *num);
            for (number, line, attached, closed_same_line) in items {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let at = SourceLocation {
                    file: file.clone(),
                    line: number,
                };
                if let Err(mut problem) = result.read(line, &at, attached) {
                    if closed_same_line && line.contains('{') && problem.code == RECORD_INVALID {
                        problem.message = COMMENT_CLOSE_MSG.into();
                        problem.advice = COMMENT_CLOSE_ADVICE.into();
                    }
                    result.errors.push(ParseDiagnostic {
                        file: at.file,
                        line: at.line,
                        rule_id: problem.code.rule.into(),
                        code: problem.code.code.into(),
                        message: problem.message,
                        advice: problem.advice,
                    });
                }
            }
        } else {
            for (number, line) in (1..).zip(text.split('\n').map(str::trim)) {
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let at = SourceLocation {
                    file: file.clone(),
                    line: number,
                };
                if let Err(problem) = result.read(line, &at, None) {
                    result.errors.push(ParseDiagnostic {
                        file: at.file,
                        line: at.line,
                        rule_id: problem.code.rule.into(),
                        code: problem.code.code.into(),
                        message: problem.message,
                        advice: problem.advice,
                    });
                }
            }
        }
    }
    result
        .errors
        .sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    result
}
