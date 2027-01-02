//! Markdown for reading or for pasting into a prompt.
use super::*;
use crate::parts::Telling;
use crate::schema::*;
use serde_json::Value;

fn spaced(name: &str) -> String {
    name.replace('_', " ")
}

/// A field as an author would call it.
fn field_name(key: &str) -> String {
    match key {
        "t_story" => "story time".into(),
        "t_page" => "page".into(),
        key => spaced(key.trim_end_matches("_id")),
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

const BRIEF_SECTIONS: [(&str, &[&str]); 17] = [
    ("Outline", &["Part"]),
    ("Schemes", &["Scheme", "Play"]),
    ("Parallels", &["Parallel"]),
    (
        "People, places and things",
        &["Char", "Group", "Place", "Object", "Voice", "Image"],
    ),
    ("Events", &["Event"]),
    ("Facts", &["Fact"]),
    ("Threads", &["Thread"]),
    ("Wants", &["Want"]),
    ("Reader expectations", &["Expectation"]),
    ("Rules", &["Constraint"]),
    ("Problems", &["Problem"]),
    ("How they relate", &["Edge"]),
    ("What was said", &["Saying"]),
    ("What was told", &["Delivery"]),
    ("Beliefs", &["Belief"]),
    ("What the reader knows", &["Reader"]),
    ("Signals", &["Signal"]),
];

fn join_names(ids: &Targets, f: impl Fn(&str) -> String) -> String {
    ids.iter().map(f).collect::<Vec<_>>().join(" and ")
}

fn bullet(r: &Record, labels: &HashMap<&str, String>, names_only: bool) -> String {
    let name = |id: &str| match labels.get(id) {
        Some(label) => label.clone(),
        None => format!("`{id}`"),
    };
    let label_only = [r.label_field()];
    let (said, claim): (&[&str], String) = match &r.body {
        Body::Edge(e) => (
            &["src", "rel", "dst"],
            format!(
                "{} → {} → {}",
                name(&e.src),
                spaced(&word(&e.rel)),
                join_names(&e.dst, name)
            ),
        ),
        Body::Delivery(d) => (
            &["recipient_id", "channel", "summary"],
            format!(
                "{}, by {}: {}",
                name(&d.recipient_id),
                spaced(&word(&d.channel)),
                d.summary
            ),
        ),
        Body::Belief(b) => (
            &["holder", "target", "epistemic_state"],
            format!(
                "{} ({}): {}",
                name(&b.holder),
                spaced(&word(&b.epistemic_state)),
                name(&b.target)
            ),
        ),
        Body::Reader(x) => (
            &["target", "revealed_at_page"],
            match x.revealed_at_page {
                Some(page) => format!("{} (page {page})", name(&x.target)),
                None => name(&x.target),
            },
        ),
        Body::Signal(s) => (
            &["concept", "target", "value"],
            match &s.target {
                Some(t) => format!("{} {} for {}", s.concept, Value::from(s.value), name(t)),
                None => format!("{} {}", s.concept, Value::from(s.value)),
            },
        ),
        Body::Play(p) => (
            &["what", "scheme", "name"],
            format!(
                "“{}” plays {} in {}",
                name(&p.what),
                p.name,
                name(&p.scheme)
            ),
        ),
        Body::Saying(s) => (
            &["speaker", "target", "how", "words"],
            match (&s.target, s.how) {
                (Some(t), Some(h)) if s.words.is_empty() => {
                    format!("{} {} {}", name(&s.speaker), spaced(&word(&h)), name(t))
                }
                (Some(t), Some(h)) => format!(
                    "{} {} {}: “{}”",
                    name(&s.speaker),
                    spaced(&word(&h)),
                    name(t),
                    one_line(&s.words)
                ),
                _ => format!("{}: “{}”", name(&s.speaker), one_line(&s.words)),
            },
        ),
        Body::Parallel(p) => (
            &["sides"],
            match &p.sides {
                Sides::Top(ids) => ids
                    .iter()
                    .map(|id| name(id))
                    .collect::<Vec<_>>()
                    .join(" | "),
                Sides::BySide(map) => map
                    .iter()
                    .map(|(k, v)| format!("{}: {}", name(k), name(v)))
                    .collect::<Vec<_>>()
                    .join("; "),
            },
        ),
        _ => (&label_only[..], format!("**{}**", name(&r.id))),
    };
    let mut marks = vec![format!("`{}`", r.id)];
    if r.is_node() && r.label_field() == "name" {
        marks.push(r.kind().into());
    }
    marks.extend(r.marks());
    let mut line = format!("- {claim} ({})", marks.join(", "));
    if !names_only {
        let tail: Vec<_> = r
            .tail(said)
            .into_iter()
            .map(|(key, value)| match value {
                Value::String(s) => format!("{key}: {s}"),
                mut value => {
                    value.sort_all_objects();
                    format!("{key}: {value}")
                }
            })
            .collect();
        if !tail.is_empty() {
            line += &format!(" {}", tail.join("; "));
        }
    }
    one_line(&line)
}

fn push_section(lines: &mut Vec<String>, heading: &str, rows: Vec<String>) {
    if !rows.is_empty() {
        lines.extend([String::new(), format!("## {heading}"), String::new()]);
        lines.extend(rows);
    }
}

/// What the character of a pov `key` may know, by kind, each kind in the order given.
///
/// It shows `records` and `traces`, which must already be projected for `key`, and says nothing about the rest. A
/// belief is worded as its holder would, never as right or wrong.
pub fn render_pov_markdown<'a>(
    key: &ProjectionKey,
    records: impl IntoIterator<Item = &'a Record>,
    traces: &[ObservableTrace],
    names_only: bool,
) -> String {
    let records: Vec<_> = records.into_iter().collect();
    let labels: HashMap<&str, String> = records
        .iter()
        .filter_map(|r| Some((r.id.as_str(), one_line(r.label()?))))
        .collect();
    let who = key.pov_char_id.as_deref().unwrap_or("the author");
    let cuts: Vec<_> = [("page", key.as_of_page), ("story time", key.as_of_story)]
        .into_iter()
        .filter_map(|(clock, at)| Some(format!("{clock} {}", at?)))
        .collect();
    let mut title = format!(
        "# What {} may know",
        labels.get(who).map_or(who, String::as_str)
    );
    if !cuts.is_empty() {
        title += &format!(", as of {}", cuts.join(", "));
    }
    let framed_ids: HashSet<&str> = records
        .iter()
        .filter(|r| r.frame_id.is_some())
        .map(|r| r.id.as_str())
        .collect();
    let (story, framed): (Vec<_>, Vec<_>) = records.into_iter().partition(|r| {
        r.frame_id.is_none()
            && !matches!(&r.body, Body::Saying(s) if s.event_id.as_deref().is_some_and(|id| framed_ids.contains(id)))
    });
    let mut lines = vec![title];
    for (heading, kinds) in BRIEF_SECTIONS {
        let rows = story
            .iter()
            .filter(|r| kinds.contains(&r.kind()))
            .map(|r| bullet(r, &labels, names_only))
            .collect();
        push_section(&mut lines, heading, rows);
    }
    let tale_rows = framed
        .iter()
        .map(|r| bullet(r, &labels, names_only))
        .collect();
    push_section(&mut lines, "Inside tales", tale_rows);
    let signs = traces.iter().map(|t| {
        if t.tentative {
            format!("- [tentative] {}", one_line(&t.text))
        } else {
            format!("- {}", one_line(&t.text))
        }
    });
    push_section(&mut lines, "In plain sight", signs.collect());
    lines.join("\n")
}

/// A diagnostic, with where its record is written if a file holds it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct CheckRow {
    pub file: Option<String>,
    pub line: Option<usize>,
    pub severity: String,
    pub rule_id: String,
    pub code: String,
    pub subject_id: Option<String>,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub witness_ids: Vec<String>,
    pub message: String,
    pub advice: Option<String>,
}

/// The commit that the records were compared with.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct CheckBase {
    #[serde(rename = "ref")]
    pub reference: String,
    pub commit: String,
    pub unread_lines: usize,
}

/// A passage elsewhere whose records rest on a record of an edited paragraph.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AffectedPassage {
    pub file: String,
    pub line: usize,
    pub direct: bool,
    pub records: Vec<String>,
}

/// A changed paragraph with unchanged records, or an edit to a record with a counterpart.
/// When the passage is gone (`removed: true`), `line` is `None` (never a fabricated or declaration line).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct EditNote {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default)]
    pub removed: bool,
    pub preview: Option<String>,
    pub records: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub record_change: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counterparts: Vec<String>,
    #[serde(default)]
    pub rests_on_passages: Vec<AffectedPassage>,
}

/// What a check of a project found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct CheckReport {
    pub diagnostics: Vec<CheckRow>,
    #[serde(default)]
    pub edit_notes: Vec<EditNote>,
    pub base: Option<CheckBase>,
    #[serde(default)]
    pub suppressed: Vec<AllowedDiagnostic>,
}

impl CheckRow {
    fn place(&self) -> String {
        match (&self.file, self.line) {
            (Some(file), Some(line)) => format!("{file}:{line}"),
            _ => self.subject_id.clone().unwrap_or_else(|| "-".into()),
        }
    }
}

impl std::fmt::Display for CheckRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (at, severity) = (self.place(), &self.severity);
        write!(f, "{at}: {severity} [{}]: {}", self.code, self.message)?;
        match self.advice.as_deref().filter(|a| !a.is_empty()) {
            Some(advice) => write!(f, " — {advice}"),
            None => Ok(()),
        }
    }
}

impl CheckReport {
    pub fn base_line(&self) -> String {
        let Some(base) = &self.base else {
            return "no base revision: ripple and trust-delta checks skipped".into();
        };
        let commit: String = base.commit.chars().take(8).collect();
        let mut line = format!("compared with {} ({commit})", base.reference);
        if base.unread_lines > 0 {
            line += &format!(
                ", without the {} line(s) there that cannot be read",
                base.unread_lines
            );
        }
        line
    }
}

impl AllowedDiagnostic {
    pub fn line(&self) -> String {
        let a = &self.allow;
        format!(
            "{}:{}: allowed [{}] on {} by {} (hash={}): {}",
            a.file,
            a.line,
            a.code,
            a.target,
            word(&a.by),
            a.hash,
            a.reason
        )
    }
}

fn format_affected(p: &AffectedPassage, md: bool) -> String {
    const SHOW: usize = 3;
    let loc = if md {
        format!("`{}:{}`", p.file, p.line)
    } else {
        format!("{}:{}", p.file, p.line)
    };
    let names = if p.records.len() <= SHOW {
        p.records.join(", ")
    } else {
        format!(
            "{}, +{} more",
            p.records[..SHOW - 1].join(", "),
            p.records.len() - (SHOW - 1)
        )
    };
    format!("{loc} ({names})")
}

impl EditNote {
    pub fn place(&self) -> String {
        match self.line {
            Some(line) => format!("{}:{line}", self.file),
            None => self.file.clone(),
        }
    }

    fn summary(&self) -> String {
        let what = match (self.record_change, self.removed) {
            (true, true) => "record removed",
            (true, false) => "record changed",
            (false, true) => "paragraph removed, records unchanged",
            (false, false) => "paragraph changed, records unchanged",
        };
        let mut text = format!("{what}: {}", self.records.join(", "));
        if !self.counterparts.is_empty() {
            text += &format!(" — answers {}", self.counterparts.join(", "));
        }
        text
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!("{}: note: {}", self.place(), self.summary())];
        for (label, direct) in [("direct", true), ("further", false)] {
            let group: Vec<_> = self
                .rests_on_passages
                .iter()
                .filter(|p| p.direct == direct)
                .map(|p| format_affected(p, false))
                .collect();
            if !group.is_empty() {
                lines.push(format!("  {label}: {}", group.join(", ")));
            }
        }
        lines
    }
}

/// The Markdown form of a check.
pub fn render_check_markdown(report: &CheckReport) -> String {
    let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let (errors, warnings): (Vec<_>, Vec<_>) = report
        .diagnostics
        .iter()
        .filter(|r| matches!(r.severity.as_str(), "error" | "warning"))
        .partition(|r| r.severity == "error");
    let warned = warnings.len();
    let (ripple, other): (Vec<_>, Vec<_>) = warnings
        .into_iter()
        .partition(|r| r.rule_id == "R7_STALE_DEPENDENCY");
    let mut lines = vec![
        format!(
            "# Continuity check: {}, {}",
            count(errors.len(), "error"),
            count(warned, "warning")
        ),
        String::new(),
        report.base_line(),
    ];
    for (heading, rows) in [
        ("Errors", errors),
        ("Ripple: reread these", ripple),
        ("Other warnings", other),
    ] {
        let rows = rows.into_iter().map(|r| {
            let message = one_line(&r.message);
            let to_do = match r.advice.as_deref().filter(|a| !a.is_empty()) {
                Some(advice) => format!(". *To do:* {}", one_line(advice)),
                None => String::new(),
            };
            format!("- `{}` **{}** {message}{to_do}", r.place(), r.code)
        });
        push_section(&mut lines, heading, rows.collect());
    }
    let suppressed = report.suppressed.iter().map(|s| format!("- {}", s.line()));
    push_section(&mut lines, "Suppressed warnings", suppressed.collect());
    let edited: Vec<_> = report
        .edit_notes
        .iter()
        .map(|n| {
            let mut rows = vec![format!("- `{}` {}", n.place(), n.summary())];
            for (label, direct) in [("direct", true), ("further", false)] {
                let group: Vec<_> = n
                    .rests_on_passages
                    .iter()
                    .filter(|p| p.direct == direct)
                    .map(|p| format_affected(p, true))
                    .collect();
                if !group.is_empty() {
                    rows.push(format!("  - {label}: {}", group.join(", ")));
                }
            }
            rows.join("\n")
        })
        .collect();
    push_section(&mut lines, "Edited paragraphs: check these records", edited);
    lines.join("\n")
}

/// The most characters of a passage's surroundings to show on either side of it.
const CONTEXT: usize = 160;

/// A whole project as a page an author can read: every record in words, with a link to where it was found and the
/// passage itself.
///
/// It is the author's view: it holds every secret. Tentative records are included and marked; what was set aside,
/// replaced or only supposed is not. A passage comes from `source_texts`, keyed as in `validate_raw_maps`, or else
/// from the quote on the record. A link is the document's ID after `link_prefix`, which leads from the page to the
/// folder the IDs are relative to.
pub fn render_project_markdown(
    maps: &RawKbMaps,
    source_texts: &Documents,
    link_prefix: &str,
) -> Result<String, ProjectionError> {
    render_project_markdown_with_passages(maps, &BTreeMap::new(), source_texts, link_prefix, false)
}

/// Like `render_project_markdown`, also quoting paragraphs attached via hidden `<!-- ikb` blocks.
pub fn render_project_markdown_with_passages(
    maps: &RawKbMaps,
    passages: &BTreeMap<String, Passage>,
    source_texts: &Documents,
    link_prefix: &str,
    canon_only: bool,
) -> Result<String, ProjectionError> {
    let q = QueryContext {
        canon_only,
        ..Default::default()
    };
    let snap = snapshot(maps, &q)?;
    let page = Page {
        snap: &snap,
        passages,
        texts: source_texts,
        link_prefix,
    };
    Ok(page.render())
}

struct Page<'a> {
    snap: &'a Snapshot,
    passages: &'a BTreeMap<String, Passage>,
    texts: &'a Documents,
    link_prefix: &'a str,
}

impl Page<'_> {
    fn render(&self) -> String {
        let nodes = |kinds: &[&str]| -> Vec<&Record> {
            let mut found: Vec<_> = self
                .snap
                .nodes()
                .filter(|r| r.frame_id.is_none() && kinds.contains(&r.kind()))
                .collect();
            found.sort_by_key(|r| (kinds.iter().position(|k| *k == r.kind()), r.label(), &r.id));
            found
        };
        let mut framed: Vec<_> = self
            .snap
            .nodes()
            .filter(|r| r.frame_id.is_some() && !matches!(r.body, Body::Event(_)))
            .collect();
        framed.sort_by_key(|r| (r.kind(), r.label(), &r.id));
        let (mut events, mut tales): (Vec<_>, Vec<_>) =
            self.snap.events().partition(|(r, _)| r.frame_id.is_none());
        tales.sort_by_key(|(r, e)| (e.t_page.is_none(), e.t_page, &r.id));
        events.sort_by_key(|(r, e)| {
            let (story, page) = (e.t_story, e.t_page);
            (story.is_none(), story, page.is_none(), page, &r.id)
        });
        let (open, closed): (Vec<_>, Vec<_>) = self
            .snap
            .threads()
            .filter(|(r, _)| r.frame_id.is_none())
            .partition(|(_, t)| t.is_open());
        let only = |found: Vec<(&Record, &Thread)>| -> String {
            found.into_iter().map(|(r, _)| self.node(r)).collect()
        };
        let all =
            |found: Vec<&Record>| -> String { found.into_iter().map(|r| self.node(r)).collect() };
        let mut out = String::from("# Story notes\n");
        for (heading, body) in [
            ("Outline", self.outline()),
            ("Schemes", all(nodes(&["Scheme"]))),
            ("Steps and roles", self.plays()),
            ("Parallels", all(nodes(&["Parallel"]))),
            ("Characters", all(nodes(&["Char"]))),
            ("Wants", all(nodes(&["Want"]))),
            ("Reader expectations", all(nodes(&["Expectation"]))),
            ("Voices & Images", all(nodes(&["Voice", "Image"]))),
            ("Places & Objects", all(nodes(&["Place", "Object"]))),
            ("Groups & Rules", all(nodes(&["Group", "Constraint"]))),
            (
                "Timeline",
                events.into_iter().map(|(r, _)| self.node(r)).collect(),
            ),
            ("Facts & Secrets", all(nodes(&["Fact"]))),
            (
                "Inside tales",
                all(tales.into_iter().map(|(r, _)| r).chain(framed).collect()),
            ),
            ("Sayings", self.sayings()),
            ("Who Knows What", self.knowledge()),
            ("Open Threads", only(open)),
            ("Closed Threads", only(closed)),
            ("Problems", all(nodes(&["Problem"]))),
            ("Signals", self.signals()),
            ("Other Links", self.loose_edges()),
        ] {
            if !body.is_empty() {
                out += &format!("\n## {heading}\n{body}");
            }
        }
        out
    }

    /// The Parts as a nested list, with what can be counted of each.
    fn outline(&self) -> String {
        let telling = Telling::new(self.snap);
        let mut out = String::from("\n");
        let tops = telling.layout.children("").iter().rev();
        let mut queue: Vec<_> = tops.map(|id| (*id, 0)).collect();
        if queue.is_empty() {
            return String::new();
        }
        while let Some((id, depth)) = queue.pop() {
            let indent = "  ".repeat(depth);
            let Some(r) = self.snap.get(id) else { continue };
            let Body::Part(p) = &r.body else { continue };
            out += &format!("{indent}- **{}** `{id}`", one_line(&p.summary));
            let marks: Vec<_> = telling
                .layout
                .effective_level(id)
                .map(one_line)
                .into_iter()
                .chain(r.marks())
                .collect();
            if !marks.is_empty() {
                out += &format!(" · {}", marks.join(" · "));
            }
            out += "\n";
            for (name, text) in [
                ("Before", &p.before),
                ("Change", &p.change),
                ("After", &p.after),
                ("Notes", &p.description),
            ] {
                if !text.trim().is_empty() {
                    out += &format!("{indent}  - **{name}:** {}\n", one_line(text));
                }
            }
            let said = [
                "summary",
                "description",
                "level",
                "parent_id",
                "before",
                "change",
                "after",
            ];
            let rows = self.rows(r, &said);
            for row in rows.lines() {
                out += &match row {
                    "" => "\n".into(),
                    row => format!("{indent}  {row}\n"),
                };
            }
            let counts = telling.counts(id);
            let n = |name: &str| counts.get(name).and_then(Value::as_u64);
            let mut said = Vec::new();
            if let (Some(turns), Some(news)) = (n("turns"), n("news")) {
                let moved: u64 = ["opens", "moves", "closes"].into_iter().filter_map(n).sum();
                said.extend([
                    format!("turning points: {turns}"),
                    format!("new to the reader: {news}"),
                    format!("questions moved: {moved}"),
                ]);
            }
            if counts.contains_key("unplaced") {
                said.push("not counted: its pages are not known".into());
            }
            if counts.contains_key("nothing_recorded") {
                said.push("nothing recorded in it yet".into());
            }
            if let Some(used) = n("used_elsewhere") {
                said.push(match used {
                    0 => "no outside nodes or kept assertions affected".into(),
                    used => format!("used elsewhere: {used}"),
                });
            }
            if let Some(Value::Array(steps)) = counts.get("steps") {
                for step in steps {
                    said.push(format!(
                        "{} ({} earlier)",
                        step["name"].as_str().unwrap_or_default(),
                        step["before"]
                    ));
                }
            }
            if !said.is_empty() {
                out += &format!("{indent}  - *{}*\n", said.join(" · "));
            }
            out += &self.sources(r, &format!("{indent}  "));
            queue.extend(
                telling
                    .layout
                    .children(id)
                    .iter()
                    .rev()
                    .map(|c| (*c, depth + 1)),
            );
        }
        out
    }

    fn name(&self, id: &str) -> String {
        match self.snap.get(id) {
            Some(r) => match &r.body {
                Body::Edge(e) => format!(
                    "“{} {} {}”",
                    self.node_name(&e.src),
                    spaced(&word(&e.rel)),
                    join_names(&e.dst, |d| self.node_name(d))
                ),
                Body::Delivery(d) => format!("“{}”", one_line(&d.summary)),
                Body::Saying(s) => {
                    if !s.words.is_empty() {
                        format!("“{}”", one_line(&s.words))
                    } else if let (Some(t), Some(h)) = (&s.target, s.how) {
                        format!(
                            "“{} {} {}”",
                            self.node_name(&s.speaker),
                            spaced(&word(&h)),
                            self.node_name(t)
                        )
                    } else {
                        self.node_name(&s.speaker)
                    }
                }
                Body::Play(p) => format!(
                    "“{}” plays {} in {}",
                    self.node_name(&p.what),
                    p.name,
                    self.node_name(&p.scheme)
                ),
                _ => self.node_name(id),
            },
            None => format!("`{id}`"),
        }
    }

    /// Never follows an edge, since edges can point at one another.
    fn node_name(&self, id: &str) -> String {
        match self.snap.get(id).and_then(Record::label) {
            Some(label) => one_line(label),
            None => format!("`{id}`"),
        }
    }

    /// What a field says, with names for record IDs.
    fn value(&self, key: &str, value: &Value) -> String {
        match value {
            Value::String(id) if is_id_field(key) => self.name(id),
            Value::String(s) if s.contains(char::is_whitespace) => one_line(s),
            Value::String(s) => spaced(s),
            Value::Bool(b) => if *b { "yes" } else { "no" }.into(),
            Value::Array(items) => {
                let items: Vec<_> = items.iter().map(|v| self.value(key, v)).collect();
                items.join("; ")
            }
            Value::Object(fields) if is_id_field(key) => {
                let fields: Vec<_> = fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", self.name(k), self.value(key, v)))
                    .collect();
                fields.join("; ")
            }
            Value::Object(fields) => {
                let fields: Vec<_> = fields
                    .iter()
                    .map(|(key, v)| format!("{}: {}", spaced(key), self.value(key, v)))
                    .collect();
                fields.join("; ")
            }
            other => other.to_string(),
        }
    }

    fn node(&self, r: &Record) -> String {
        let title = match &r.body {
            Body::Expectation(x) if x.text.is_none() => self.name(&x.target),
            _ => one_line(r.label().unwrap_or_default()),
        };
        let mut out = format!("\n### {title}\n\n`{}`", r.id);
        let mut marks = Vec::new();
        if matches!(r.body, Body::Object(_) | Body::Constraint(_)) {
            marks.push(match r.kind() {
                "Constraint" => "rule".to_string(),
                kind => kind.to_lowercase(),
            });
        }
        marks.extend(r.marks());
        if !marks.is_empty() {
            out += &format!(" · {}", marks.join(" · "));
        }
        out += "\n";
        let rows = self.rows(r, &[r.label_field(), "description"]);
        let description = r.description().trim();
        if !description.is_empty() {
            out += &format!("\n{description}\n");
        }
        out += &self.sources(r, "");
        if !rows.is_empty() {
            out += &format!("\n{rows}");
        }
        out
    }

    /// What else a node says, then the edges that start from it.
    fn rows(&self, r: &Record, said: &[&str]) -> String {
        let mut rows = String::new();
        for (key, value) in r.tail(said) {
            let name = capitalized(&field_name(&key));
            rows += &format!("- **{name}:** {}\n", self.value(&key, &value));
        }
        for (r, e) in self.snap.edges().filter(|(_, e)| e.src == r.id) {
            rows += &self.item(
                r,
                &format!(
                    "{} {}",
                    spaced(&word(&e.rel)),
                    join_names(&e.dst, |d| self.name(d))
                ),
                &["src", "rel", "dst"],
            );
        }
        rows
    }

    /// An assertion as a bullet: `claim`, then what else the record says, then its passages.
    fn item(&self, r: &Record, claim: &str, said: &[&str]) -> String {
        let mut notes: Vec<_> = r.marks();
        for (key, value) in r.tail(said) {
            let value = self.value(&key, &value);
            notes.push(match key.as_str() {
                "props" => value,
                key => format!("{}: {value}", field_name(key)),
            });
        }
        let mut out = format!("- {}", one_line(claim));
        if !notes.is_empty() {
            out += &format!(" ({})", notes.join("; "));
        }
        out + "\n" + &self.sources(r, "  ")
    }

    fn knowledge(&self) -> String {
        let mut by_holder: BTreeMap<(String, &str), String> = BTreeMap::new();
        for (r, d) in self.snap.deliveries() {
            let claim = format!(
                "learns ({}): {}",
                spaced(&word(&d.channel)),
                one_line(&d.summary)
            );
            let who = (self.name(&d.recipient_id), d.recipient_id.as_str());
            *by_holder.entry(who).or_default() +=
                &self.item(r, &claim, &["recipient_id", "channel", "summary"]);
        }
        for (r, b) in self.snap.beliefs() {
            let state = match b.epistemic_state {
                Epistemic::KnowsTrue => "knows",
                Epistemic::Certain => "is certain",
                Epistemic::Disbelieves => "disbelieves",
                Epistemic::BelievesFalse => "wrongly disbelieves",
                Epistemic::Suspects => "suspects",
                Epistemic::Unaware => "does not know",
                Epistemic::Uncertain => "is unsure of",
                Epistemic::Misremembers => "misremembers",
            };
            let claim = format!("{state}: {}", self.name(&b.target));
            let who = (self.name(&b.holder), b.holder.as_str());
            *by_holder.entry(who).or_default() +=
                &self.item(r, &claim, &["holder", "target", "epistemic_state"]);
        }
        let mut out: String = by_holder
            .into_iter()
            .map(|((name, _), rows)| format!("\n### {name}\n\n{rows}"))
            .collect();
        let mut readers: Vec<_> = self.snap.reader_assertions().collect();
        readers.sort_by_key(|(r, x)| (x.revealed_at_page.is_none(), x.revealed_at_page, &r.id));
        if !readers.is_empty() {
            out += "\n### The reader\n\n";
        }
        for (r, x) in readers {
            let verb = if x.exposure == Exposure::Withheld {
                "is not shown"
            } else {
                "learns"
            };
            let when = match x.revealed_at_page {
                Some(page) => format!(" on page {page}"),
                None => String::new(),
            };
            let claim = format!("{verb}{when}: {}", self.name(&x.target));
            out += &self.item(r, &claim, &["target", "revealed_at_page"]);
        }
        out
    }

    fn sayings(&self) -> String {
        let mut items: Vec<_> = self.snap.sayings().collect();
        items.sort_by_key(|(r, _)| {
            let at = Floors::of(r, &self.snap.records);
            (
                at.page.is_none(),
                at.page,
                at.story.is_none(),
                at.story,
                &r.id,
            )
        });
        let rows: String = items
            .into_iter()
            .map(|(r, s)| {
                let mut claim = match (&s.target, s.how) {
                    (Some(t), Some(h)) => format!(
                        "{} {} {}",
                        self.name(&s.speaker),
                        spaced(&word(&h)),
                        self.name(t)
                    ),
                    _ => self.name(&s.speaker),
                };
                if !s.words.is_empty() {
                    claim += &format!(": “{}”", one_line(&s.words));
                }
                self.item(r, &claim, &["speaker", "target", "how", "words"])
            })
            .collect();
        if rows.is_empty() {
            rows
        } else {
            format!("\n{rows}")
        }
    }

    fn plays(&self) -> String {
        let rows: String = self
            .snap
            .plays()
            .map(|(r, p)| {
                self.item(
                    r,
                    &format!(
                        "“{}” plays {} in {}",
                        self.name(&p.what),
                        p.name,
                        self.name(&p.scheme)
                    ),
                    &["what", "name", "scheme"],
                )
            })
            .collect();
        if rows.is_empty() {
            rows
        } else {
            format!("\n{rows}")
        }
    }

    fn signals(&self) -> String {
        let rows: String = self
            .snap
            .signals()
            .map(|(r, s)| {
                let mut claim = format!("{}: {}", s.concept, s.value);
                if let Some(target) = &s.target {
                    claim += &format!(", for {}", self.name(target));
                }
                self.item(r, &claim, &["concept", "target", "value"])
            })
            .collect();
        if rows.is_empty() {
            rows
        } else {
            format!("\n{rows}")
        }
    }

    /// Edges that start from no node on the page.
    fn loose_edges(&self) -> String {
        let rows: String = self
            .snap
            .edges()
            .filter(|(_, e)| self.snap.node(&e.src).is_none())
            .map(|(r, e)| {
                let claim = format!(
                    "{} {} {}",
                    self.name(&e.src),
                    spaced(&word(&e.rel)),
                    join_names(&e.dst, |d| self.name(d))
                );
                self.item(r, &claim, &["src", "rel", "dst"])
            })
            .collect();
        if rows.is_empty() {
            rows
        } else {
            format!("\n{rows}")
        }
    }

    /// Each passage a record was found in, as a block quote with a link to its document.
    fn sources(&self, r: &Record, indent: &str) -> String {
        let mut out = String::new();
        let implicit = self.passages.get(&r.id).filter(|_| r.spans.is_empty());
        let sources = r
            .spans
            .iter()
            .map(|s| (s.doc_id.as_str(), s.quote.as_deref(), Some(s)))
            .chain(implicit.map(|p| (p.file.as_str(), Some(p.quote.as_str()), None)));
        for (file, quote, span) in sources {
            let Some(quote) = quote else {
                continue;
            };
            let mut lines: Vec<_> = quote.trim().lines().map(str::to_string).collect();
            if let Some(doc) = self.texts.get(file) {
                if let Some(span) = span {
                    match resolve_span(doc, span) {
                        SpanResolution::Unique(hit) => {
                            lines = Self::passage(&doc.visible, hit.visible_range)
                        }
                        SpanResolution::Missing => lines
                            .extend([String::new(), "*(not in the document as it stands)*".into()]),
                        SpanResolution::Ambiguous { .. } => lines.extend([
                            String::new(),
                            "*(more than one match in the document)*".into(),
                        ]),
                    }
                } else if let Some(p) = doc
                    .paragraphs
                    .iter()
                    .find(|p| Some(p.line) == implicit.map(|i| i.line) && p.text == quote)
                {
                    lines = Self::passage(&doc.visible, p.visible_range.clone());
                }
            }
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.push(format!("— {}", link_to(self.link_prefix, file)));
            out += "\n";
            for line in lines {
                out += format!("{indent}> {}", line.trim_end()).trim_end();
                out += "\n";
            }
        }
        out
    }

    /// The passage with the nearest line of text on each side of it, resolved via the single span resolver.
    fn passage(text: &str, at: std::ops::Range<usize>) -> Vec<String> {
        let start = text[..at.start].rfind('\n').map_or(0, |i| i + 1);
        let end = text[at.end..].find('\n').map_or(text.len(), |i| at.end + i);
        let shown = |line: &&str| !line.trim().is_empty();
        let mut lines = Vec::new();
        if let Some(before) = text[..start].lines().rev().find(shown) {
            lines.extend([clipped_start(before.trim()), String::new()]);
        }
        let (before, after) = (&text[start..at.start], &text[at.end..end]);
        let passage = emphasized(&text[at], before, after);
        let whole = format!(
            "{}{passage}{}",
            clipped_start(before.trim_start()),
            clipped_end(after.trim_end())
        );
        lines.extend(whole.lines().map(|l| l.trim().to_string()));
        if let Some(after) = text[end..].lines().find(shown) {
            lines.extend([String::new(), clipped_end(after.trim())]);
        }
        lines
    }
}

/// Bold, unless the asterisks would show or the passage is a line or more by itself.
fn emphasized(quote: &str, before: &str, after: &str) -> String {
    let alone = before.trim().is_empty() && after.trim().is_empty();
    let edge = |inner: Option<char>, outer: Option<char>| {
        inner.is_some_and(|c| !c.is_whitespace())
            && (outer.is_none_or(|c| !c.is_alphanumeric())
                || inner.is_some_and(char::is_alphanumeric))
    };
    let clean = edge(quote.chars().next(), before.chars().next_back())
        && edge(quote.chars().next_back(), after.chars().next())
        && !quote.contains(['\n', '*', '_', '`']);
    if alone || !clean {
        quote.into()
    } else {
        format!("**{quote}**")
    }
}

fn clipped_start(text: &str) -> String {
    match text.char_indices().rev().nth(CONTEXT) {
        Some((i, c)) => format!("…{}", text[i + c.len_utf8()..].trim_start()),
        None => text.into(),
    }
}

fn clipped_end(text: &str) -> String {
    match text.char_indices().nth(CONTEXT) {
        Some((i, _)) => format!("{}…", text[..i].trim_end()),
        None => text.into(),
    }
}

fn link_to(prefix: &str, doc: &str) -> String {
    let label = doc.replace('[', "\\[").replace(']', "\\]");
    let target = format!("{prefix}{doc}");
    if target.contains(|c: char| c.is_whitespace() || "()<>".contains(c)) {
        let target = target.replace('<', "%3C").replace('>', "%3E");
        format!("[{label}](<{}>)", one_line(&target))
    } else {
        format!("[{label}]({target})")
    }
}
