//! Records as Line-DSL, and as shorter lines for reading only.
use super::*;
use crate::schema::*;
use serde::de::{MapAccess, Visitor};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    /// Canonical Line-DSL, which loses nothing.
    #[default]
    Full,
    /// What each record says about the story. It never parses as Line-DSL: applying a line without its spans and
    /// provenance would erase them.
    Compact,
    NamesOnly,
}

const HEADERS: [(&str, &[&str]); 8] = [
    ("nodes", &["id", "kind", "canon_status"]),
    ("edges", &["src", "rel", "dst", "id", "canon_status"]),
    (
        "deliveries",
        &["recipient_id", "channel", "id", "canon_status"],
    ),
    (
        "beliefs",
        &["holder", "target", "epistemic_state", "id", "canon_status"],
    ),
    (
        "reader",
        &[
            "target",
            "revealed_at_page",
            "reliability",
            "id",
            "canon_status",
        ],
    ),
    (
        "signals",
        &["concept", "target", "value", "id", "canon_status"],
    ),
    (
        "sayings",
        &["speaker", "target", "how", "id", "canon_status"],
    ),
    ("plays", &["what", "scheme", "name", "id", "canon_status"]),
];

fn header(map: &str) -> &'static [&'static str] {
    HEADERS.iter().find(|(name, _)| *name == map).unwrap().1
}

/// The canonical Line-DSL line that says exactly `fields`, with no default added or left out.
///
/// `map` names the map of `RawKbMaps` the record is in, and `fields` must hold everything its header shows.
pub fn render_fields(map: &str, mut fields: Map<String, Value>) -> String {
    let args: Vec<_> = header(map)
        .iter()
        .map(|&name| match (name, fields.remove(name)) {
            ("concept" | "name", Some(Value::String(s)))
                if s.is_empty()
                    || s.contains(|c: char| c.is_whitespace() || "\",)".contains(c)) =>
            {
                Value::String(s).to_string()
            }
            ("dst", Some(Value::Array(items))) => items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" + "),
            (_, Some(Value::String(s))) => s,
            (_, None | Some(Value::Null)) => "-".into(),
            (_, Some(v)) => v.to_string(),
        })
        .collect();
    let front = match (map, args.as_slice()) {
        ("nodes", [id, kind, status]) => format!(":: {id} [{kind} {status}]"),
        ("edges", [src, rel, dst, id, status]) => format!("{src} -{rel}-> {dst} {id} [{status}]"),
        ("sayings", [speaker, target, how, id, status]) if target == "-" && how == "-" => {
            format!("says({speaker}) {id} [{status}]")
        }
        (_, [args @ .., id, status]) => {
            let call = match map {
                "deliveries" => "delivery",
                "beliefs" => "believes",
                "reader" => "reader_knows",
                "sayings" => "says",
                "plays" => "plays",
                _ => "signal",
            };
            format!("{call}({}) {id} [{status}]", args.join(", "))
        }
        _ => unreachable!(),
    };
    let mut tail = Value::Object(fields);
    tail.sort_all_objects();
    format!("{front} {tail}")
}

/// The fields of a JSON object in the order they were written.
struct InOrder(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for InOrder {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = InOrder;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<InOrder, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(InOrder(fields))
            }
        }
        d.deserialize_map(Fields)
    }
}

fn in_order(rec: &Record) -> Vec<(String, Value)> {
    let json = serde_json::to_string(rec).expect("a record is JSON");
    serde_json::from_str::<InOrder>(&json)
        .expect("a record is an object")
        .0
}

impl Record {
    /// The same kind of record saying nothing.
    fn blank(&self) -> Record {
        Record {
            id: String::new(),
            frame_id: None,
            true_in_story: None,
            canon_status: Default::default(),
            disposition_reason: String::new(),
            scaffolding: false,
            keep: false,
            content_rating: Default::default(),
            provenance: Default::default(),
            variance: Default::default(),
            attestation: None,
            valid_from_story: None,
            valid_until_story: None,
            valid_from_page: None,
            valid_until_page: None,
            supersedes: None,
            spans: Vec::new(),
            meta: Default::default(),
            body: match &self.body {
                Body::Char(_) => Body::Char(Default::default()),
                Body::Place(_) => Body::Place(Default::default()),
                Body::Object(_) => Body::Object(Default::default()),
                Body::Event(_) => Body::Event(Default::default()),
                Body::Thread(_) => Body::Thread(Default::default()),
                Body::Fact(_) => Body::Fact(Default::default()),
                Body::Group(_) => Body::Group(Default::default()),
                Body::Constraint(_) => Body::Constraint(Default::default()),
                Body::Part(_) => Body::Part(Default::default()),
                Body::Voice(_) => Body::Voice(Default::default()),
                Body::Image(_) => Body::Image(Default::default()),
                Body::Problem(_) => Body::Problem(Default::default()),
                Body::Scheme(_) => Body::Scheme(Default::default()),
                Body::Parallel(_) => Body::Parallel(Default::default()),
                Body::Want(_) => Body::Want(Default::default()),
                Body::Expectation(_) => Body::Expectation(Default::default()),
                Body::Play(_) => Body::Play(Default::default()),
                Body::Reader(_) => Body::Reader(Default::default()),
                Body::Signal(_) => Body::Signal(Default::default()),
                Body::Edge(e) => Body::Edge(Edge {
                    src: String::new(),
                    rel: e.rel,
                    dst: Targets::empty(),
                    props: Default::default(),
                }),
                Body::Delivery(d) => Body::Delivery(Delivery {
                    recipient_id: String::new(),
                    event_id: None,
                    fact_id: None,
                    channel: d.channel,
                    summary: String::new(),
                    t_story: None,
                    seq: 0,
                }),
                Body::Belief(b) => Body::Belief(Belief {
                    holder: String::new(),
                    target: String::new(),
                    epistemic_state: b.epistemic_state,
                    value: Value::Null,
                    acquisition: b.acquisition,
                    modality: Default::default(),
                    origin_event_id: None,
                    source_event: None,
                    delivery_id: None,
                }),
                Body::Saying(s) => Body::Saying(Saying {
                    speaker: String::new(),
                    target: s.target.is_some().then(String::new),
                    how: s.how,
                    words: String::new(),
                    to: Vec::new(),
                    private: false,
                    event_id: None,
                    t_page: None,
                    t_story: None,
                    liken_as: None,
                    form: None,
                    ground: String::new(),
                    colored_by: None,
                    angle: None,
                    recognized_at: None,
                }),
            },
        }
    }

    /// The fields that differ from their default, or have none, in schema order. Those in `always` are kept.
    fn said(&self, always: &[&str]) -> Vec<(String, Value)> {
        let defaults: HashMap<String, Value> = in_order(&self.blank()).into_iter().collect();
        in_order(self)
            .into_iter()
            .filter(|(name, value)| {
                defaults.get(name) != Some(value)
                    || matches!(name.as_str(), "acquisition" | "steps")
                    || always.contains(&name.as_str())
            })
            .collect()
    }

    /// What it says about the story beyond the fields in `said`: not where it came from, nor what `marks` shows.
    pub(crate) fn tail(&self, said: &[&str]) -> Vec<(String, Value)> {
        let mut fields = self.said(&[]);
        fields.retain(|(name, _)| {
            !said.contains(&name.as_str())
                && !matches!(
                    name.as_str(),
                    "id" | "kind"
                        | "canon_status"
                        | "keep"
                        | "visibility"
                        | "secret"
                        | "concealed"
                        | "spans"
                        | "meta"
                        | "provenance"
                        | "variance"
                        | "attestation"
                        | "supersedes"
                        | "content_rating"
                        | "lang"
                        | "external_id"
                )
        });
        fields
    }

    pub(crate) fn marks(&self) -> Vec<String> {
        let mut marks = Vec::new();
        if self.canon_status != Status::Committed {
            marks.push(word(&self.canon_status));
        }
        if self.keep {
            marks.push("keep".into());
        }
        if let Some(v) = self.visibility().filter(|v| *v != Visibility::Local) {
            marks.push(v.name().into());
        }
        if matches!(&self.body, Body::Signal(s) if s.secret) {
            marks.push("secret".into());
        }
        if matches!(&self.body, Body::Object(o) if o.concealed) {
            marks.push("concealed".into());
        }
        marks
    }

    /// The field that `label` reads.
    pub(crate) fn label_field(&self) -> &'static str {
        match self.body {
            Body::Fact(_) | Body::Problem(_) | Body::Want(_) => "text",
            Body::Expectation(ref x) if x.text.is_some() => "text",
            Body::Expectation(_) => "target",
            Body::Parallel(ref x) if !x.ground.is_empty() => "ground",
            Body::Event(_) | Body::Thread(_) | Body::Part(_) => "summary",
            _ => "name",
        }
    }
}

/// How an enum is written in a record.
pub(crate) fn word(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(s)) => s,
        _ => unreachable!("only for enums"),
    }
}

pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One already projected record on one line.
pub fn render_record(rec: &Record, detail: Detail) -> String {
    if detail == Detail::Full {
        let map = rec.map();
        // Provenance is always written, so a reader need not know the default.
        let always: Vec<_> = header(map).iter().copied().chain(["provenance"]).collect();
        return render_fields(map, rec.said(&always).into_iter().collect());
    }
    let marks = rec.marks();
    let label_only = [rec.label_field()];
    let (said, claim): (&[&str], String) = match &rec.body {
        Body::Edge(e) => (
            &["src", "rel", "dst"],
            format!("{} -{}-> {}", e.src, word(&e.rel), e.dst.join(" + ")),
        ),
        Body::Delivery(d) => (
            &["recipient_id", "channel"],
            format!("delivery({}, {})", d.recipient_id, word(&d.channel)),
        ),
        Body::Belief(b) => {
            let state = word(&b.epistemic_state);
            (
                &["holder", "target", "epistemic_state"],
                format!("believes({}, {}, {state})", b.holder, b.target),
            )
        }
        Body::Reader(r) => {
            let page = r.revealed_at_page.map_or("-".into(), |p| p.to_string());
            (
                &["target", "revealed_at_page"],
                format!("reader_knows({}, {page})", r.target),
            )
        }
        Body::Signal(s) => (
            &["concept", "target", "value"],
            format!(
                "signal({}, {}, {})",
                s.concept,
                s.target.as_deref().unwrap_or("-"),
                Value::from(s.value)
            ),
        ),
        Body::Play(p) => (
            &["what", "scheme", "name"],
            format!("plays({}, {}, {})", p.what, p.scheme, p.name),
        ),
        Body::Saying(s) => (
            &["speaker", "target", "how"],
            match (&s.target, s.how) {
                (Some(t), Some(h)) => format!("says({}, {}, {})", s.speaker, t, word(&h)),
                _ => format!("says({})", s.speaker),
            },
        ),
        Body::Parallel(p) => (
            &["sides"],
            match &p.sides {
                Sides::Top(ids) => ids.join(" | "),
                Sides::BySide(map) => map
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            },
        ),
        _ => (&label_only[..], one_line(rec.label().unwrap_or_default())),
    };
    let bracket: Vec<_> = rec
        .is_node()
        .then(|| rec.kind().to_string())
        .into_iter()
        .chain(marks)
        .collect();
    let mut line = rec.id.clone();
    if !bracket.is_empty() {
        line += &format!(" [{}]", bracket.join(" "));
    }
    line += &format!(" {claim}");
    if detail == Detail::Compact {
        let tail: Map<_, _> = rec.tail(said).into_iter().collect();
        if !tail.is_empty() {
            let mut tail = Value::Object(tail);
            tail.sort_all_objects();
            line += &format!(" {tail}");
        }
    }
    line
}

/// Records one per line: nodes by kind, then the rest by map, each in ID order.
pub fn render_dsl<'a>(records: impl IntoIterator<Item = &'a Record>, detail: Detail) -> String {
    let rank = |r: &Record| {
        let node = NODE_KINDS.iter().position(|k| *k == r.kind());
        let map = HEADERS.iter().position(|(name, _)| *name == r.map());
        (map, node)
    };
    let mut records: Vec<_> = records.into_iter().collect();
    records.sort_by_key(|r| (rank(r), &r.id));
    let lines: Vec<_> = records
        .into_iter()
        .map(|r| render_record(r, detail))
        .collect();
    lines.join("\n")
}
