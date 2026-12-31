//! The Line-DSL: one record or directive per line, in a `*.ikb` file or a fenced `ikb` block of a `.md` file.
use super::*;
use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceLocation {
    pub file: String,
    pub line: usize,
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
/// `validate_raw_maps` does that, and `locations` says where each one was written.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParseResult {
    pub maps: RawKbMaps,
    pub locations: BTreeMap<String, SourceLocation>,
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
    "Write it in one of the forms that 'iceberg skill show schema' lists, on one line";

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
    let RecordLine { map, header, json } = record_line(line).ok_or_else(|| {
        Problem::invalid(format!("unrecognized DSL syntax: {line:?}"), RECORD_ADVICE)
    })?;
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

/// The lines of every fenced `ikb` block a reader of the page sees, with their numbers in the file.
fn fenced_lines(text: &str) -> Vec<(usize, &str)> {
    let mut lines = Vec::new();
    let mut fence: Option<(char, usize, bool)> = None;
    let mut commented = false;
    for (i, line) in text.split('\n').enumerate() {
        let line = line.trim_end();
        if commented {
            let Some((_, after)) = line.split_once("-->") else {
                continue;
            };
            commented = open_comment(after);
            continue;
        }
        // Four spaces or a tab introduce indented code, not a fence (including a closing one).
        let content = line.trim_start_matches(' ');
        if line.len() - content.len() >= 4 || content.starts_with('\t') {
            if let Some((_, _, true)) = fence {
                lines.push((i + 1, content.trim_start()));
            }
            continue;
        }
        let line = content;
        let mark = line.chars().next().unwrap_or_default();
        let run = if matches!(mark, '`' | '~') {
            line.chars().take_while(|c| *c == mark).count()
        } else {
            0
        };
        match fence {
            Some((open, length, ikb)) => {
                if mark == open && run >= length && run == line.len() {
                    fence = None;
                } else if ikb {
                    lines.push((i + 1, line));
                }
            }
            None if run >= 3 && (mark == '~' || !line[run..].contains('`')) => {
                let ikb = line[run..].split_whitespace().next() == Some("ikb");
                fence = Some((mark, run, ikb));
            }
            // Markdown ends a paragraph at a fence, so only a comment that starts its line can hide a block.
            None => commented = open_comment(line),
        }
    }
    lines
}

fn open_comment(mut line: &str) -> bool {
    while let Some(comment) = line.trim_start().strip_prefix("<!--") {
        let Some((_, rest)) = comment.split_once("-->") else {
            return true;
        };
        line = rest;
    }
    false
}

impl ParseResult {
    fn read(&mut self, line: &str, at: &SourceLocation) -> Result<(), Problem> {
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
        self.maps
            .map_mut(map)
            .insert(id.clone(), record.to_string());
        self.locations.insert(id, at.clone());
        Ok(())
    }
}

/// Parse `(path, text)` files as one knowledge base. A `.md` path is read for its fenced `ikb` blocks.
pub fn parse_dsl_files(files: &[(String, String)]) -> ParseResult {
    let mut result = ParseResult::default();
    for (file, text) in files {
        let lines = if file.to_ascii_lowercase().ends_with(".md") {
            fenced_lines(text)
        } else {
            (1..).zip(text.split('\n').map(str::trim)).collect()
        };
        for (number, line) in lines {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let at = SourceLocation {
                file: file.clone(),
                line: number,
            };
            if let Err(problem) = result.read(line, &at) {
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
    result
}
