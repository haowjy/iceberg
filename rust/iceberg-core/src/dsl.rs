//! The Line-DSL: one record or directive per line, in a `*.ikb` file, a hidden `<!-- ikb` comment,
//! or a visible fenced `ikb` block of a `.md` file.
use super::*;
use crate::prose::parse_markdown;
use serde_json::{Map, Value};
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
    #[serde(skip)]
    pub documents: Documents,
    pub maps: RawKbMaps,
    pub locations: BTreeMap<String, SourceLocation>,
    pub passages: BTreeMap<String, Passage>,
    pub allows: Vec<AllowDirective>,
    pub errors: Vec<ParseDiagnostic>,
}

/// Fields that hold a record ID or a list of them. IDs are NFC everywhere, or a reference would miss its target.
const ID_FIELDS: &[&str] = &[
    "id",
    "actors",
    "as",
    "at_risk",
    "because_of",
    "char_id",
    "closed_by",
    "colored_by",
    "delivery_id",
    "dominant",
    "dst",
    "enforced_by",
    "event_id",
    "fact_id",
    "for",
    "for_char",
    "frame_id",
    "from",
    "holder",
    "home_place_id",
    "in",
    "kills",
    "leader_id",
    "location_id",
    "measure",
    "mentions",
    "observers",
    "on",
    "origin_event_id",
    "owner",
    "parent_id",
    "parent_place_id",
    "participants",
    "payoff_event_id",
    "posthumous_actors",
    "recipient_id",
    "scheme",
    "seen_by",
    "setup_event_id",
    "sides",
    "source_event",
    "speaker",
    "src",
    "supersedes",
    "target",
    "teller",
    "through",
    "to",
    "voice",
    "what",
    "waiver_ref",
];

pub(crate) fn is_id_field(name: &str) -> bool {
    ID_FIELDS.contains(&name)
}

const RECORD_ADVICE: &str =
    "Write it in one of the forms that 'ikb skill show schema' lists, on one line";

struct ParseProblem {
    code: Code,
    message: String,
    advice: String,
}

impl ParseProblem {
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
    fn label(&mut self, end: char) -> Option<String> {
        self.skip();
        if !self.0.starts_with('"') {
            return Some(self.argument(end)?.into());
        }
        let s = self.quoted()?;
        self.close(end)?;
        Some(s)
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
            let concept = c.label(',')?;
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
        } else if c.eat("plays(").is_some() {
            (
                "plays",
                vec![
                    ("what", c.argument(',')?.into()),
                    ("scheme", c.argument(',')?.into()),
                    ("name", c.label(')')?.into()),
                ],
            )
        } else if c.eat("says(").is_some() {
            (
                "sayings",
                vec![
                    ("speaker", c.argument(',')?.into()),
                    ("target", c.argument(',')?.into()),
                    ("how", c.argument(')')?.into()),
                ],
            )
        } else {
            let src = c.word(&[])?;
            c.gap()?;
            c.eat("-")?;
            let rel = c.word(&['-'])?;
            c.eat("->")?;
            c.gap()?;
            let mut dsts = vec![c.word(&['+'])?];
            while let Some(after) = c.0.trim_start().strip_prefix('+') {
                c.0 = after;
                c.skip();
                dsts.push(c.word(&['+'])?);
            }
            let dst = if dsts.len() == 1 {
                dsts[0].into()
            } else {
                Value::Array(dsts.into_iter().map(Into::into).collect())
            };
            (
                "edges",
                vec![("src", src.into()), ("rel", rel.into()), ("dst", dst)],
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
            Value::Object(ids) => {
                *ids = std::mem::take(ids)
                    .into_iter()
                    .map(|(side, mut piece)| {
                        normalize(&mut piece);
                        (nfc(&side), piece)
                    })
                    .collect();
            }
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

fn parse_record(line: &str) -> Result<(&'static str, String, Value), ParseProblem> {
    let RecordLine { map, header, json } = record_line(line)
        .ok_or_else(|| ParseProblem::invalid("unrecognized DSL syntax", RECORD_ADVICE))?;
    let mut fields: Map<String, Value> = serde_json::from_str(json).map_err(|e| {
        ParseProblem::invalid(
            format!("invalid JSON tail: {e}"),
            "Correct the JSON object at the end of the line",
        )
    })?;
    fn same_value(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::String(a), Value::String(b)) => nfc(a) == nfc(b),
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_value(x, y))
            }
            (a, b) => a == b,
        }
    }
    for (key, value) in header {
        if let Some(body) = fields.get(key) {
            if !same_value(&value, body) {
                return Err(ParseProblem::invalid(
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
                return Err(ParseProblem {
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
    fn read(form: &'static str, text: &'a str, known: &[&str]) -> Result<Self, ParseProblem> {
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

    fn bad(&self, message: impl Into<String>) -> ParseProblem {
        ParseProblem::invalid(message, format!("Write it as {}", self.form))
    }

    fn list(&mut self, key: &str) -> Vec<String> {
        self.values.remove(key).unwrap_or_default()
    }

    fn one(&mut self, key: &str) -> Result<Option<String>, ParseProblem> {
        match self.values.remove(key).as_deref() {
            None => Ok(None),
            Some([value]) if !value.trim().is_empty() => Ok(Some(value.clone())),
            Some(_) => Err(self.bad(format!("'{key}' takes one value"))),
        }
    }

    fn need(&mut self, key: &str) -> Result<String, ParseProblem> {
        self.one(key)?
            .ok_or_else(|| self.bad(format!("'{key}' is missing")))
    }

    fn hash(&self, key: &str, value: &str) -> Result<String, ParseProblem> {
        if value.len() == 8 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(value.to_ascii_lowercase())
        } else {
            Err(self.bad(format!("'{key}' must be 8 hex digits, not {value:?}")))
        }
    }
}

fn allow(text: &str, at: &SourceLocation) -> Result<AllowDirective, ParseProblem> {
    const FORM: &str = "@allow(CODE, target=ID, refs=[ID, ID], hash=0a1b2c3d, by=author, reason=\"why\"); refs is optional";
    let (code, rest) = text
        .strip_suffix(')')
        .and_then(|inner| inner.split_once(','))
        .ok_or_else(|| {
            ParseProblem::invalid("unrecognized @allow syntax", format!("Write it as {FORM}"))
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

fn has_explicit_spans(record: &Value) -> bool {
    record
        .get("spans")
        .and_then(Value::as_array)
        .is_some_and(|spans| !spans.is_empty())
}

impl ParseResult {
    fn lines(
        &mut self,
        file: &str,
        text: &str,
        first: usize,
        attached: Option<&Passage>,
        close: Option<usize>,
    ) {
        for (line, source) in (first..).zip(text.lines().map(str::trim)) {
            if source.is_empty() || source.starts_with('#') {
                continue;
            }
            let at = SourceLocation {
                file: file.into(),
                line,
            };
            if let Err(mut problem) = self.read(source, &at, attached) {
                if close.is_some() && source.starts_with('>') {
                    problem = ParseProblem::invalid(
                        "Block quote prefix inside an inline record comment",
                        "Start the comment on its own line in the block quote",
                    );
                } else if close == Some(line) && problem.code == RECORD_INVALID {
                    problem.advice.push_str(r"; if your text contained '-->', write '--\u003e' inside JSON strings so it does not close the HTML comment early");
                }
                self.errors.push(ParseDiagnostic {
                    file: at.file,
                    line,
                    rule_id: problem.code.rule.into(),
                    code: problem.code.code.into(),
                    message: problem.message,
                    advice: problem.advice,
                });
            }
        }
    }

    fn read(
        &mut self,
        line: &str,
        at: &SourceLocation,
        attached: Option<&Passage>,
    ) -> Result<(), ParseProblem> {
        if line.starts_with('@') {
            if let Some(text) = line.strip_prefix("@allow(") {
                self.allows.push(allow(text, at)?);
                return Ok(());
            }
            let name = line.split_whitespace().next().unwrap_or(line);
            return Err(ParseProblem::invalid(
                format!("unknown directive {name:?}"),
                "Use @allow(...)",
            ));
        }
        let (map, id, record) = parse_record(line)?;
        if let Some(first) = self.locations.get(&id) {
            return Err(ParseProblem {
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

/// Parse `(path, text)` files as one knowledge base. A `.md` path is read once via CommonMark
/// (`prose::parse_markdown`) for its hidden `<!-- ikb` comments and visible fenced `ikb` blocks.
pub fn parse_dsl_files(files: &[(String, String)]) -> ParseResult {
    let mut result = ParseResult::default();
    for (file, text) in files {
        if is_markdown_path(file) {
            let doc = parse_markdown(text);
            for &line in &doc.swallowed {
                result.errors.push(ParseDiagnostic {
                    file: file.clone(),
                    line,
                    rule_id: RECORD_INVALID.rule.into(),
                    code: RECORD_INVALID.code.into(),
                    message: "HTML comment hides a nested '<!-- ikb' block".into(),
                    advice: "Close the earlier comment with '-->' before the record block".into(),
                });
            }
            for region in &doc.record_regions {
                if region.hidden && !region.closed {
                    result.errors.push(ParseDiagnostic {
                        file: file.clone(),
                        line: region.open_line,
                        rule_id: RECORD_INVALID.rule.into(),
                        code: RECORD_INVALID.code.into(),
                        message: "unclosed '<!-- ikb' comment".into(),
                        advice: "Close the comment with '-->'".into(),
                    });
                    continue;
                }
                let attached = if region.hidden {
                    doc.next_paragraph_after(region.range.end).map(|p| Passage {
                        file: file.clone(),
                        line: p.line,
                        end_line: p.end_line,
                        paragraph: p.label.clone(),
                        hash: p.hash.clone(),
                        quote: p.text.clone(),
                    })
                } else {
                    None
                };
                for slice in &region.slices {
                    result.lines(
                        file,
                        &text[slice.clone()],
                        doc.line_of_byte(slice.start),
                        attached.as_ref(),
                        region.hidden.then_some(region.close_line),
                    );
                }
            }
            result.documents.insert(file.clone(), doc);
        } else {
            result.lines(file, text, 1, None, None);
        }
    }
    result
        .errors
        .sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    result
}
