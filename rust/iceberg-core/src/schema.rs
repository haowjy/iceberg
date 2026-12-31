use super::*;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    FromMemory,
    ReaderAssumed,
    #[default]
    ModelInferred,
    TextExplicit,
    AuthorStated,
}

impl Provenance {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Provenance::FromMemory => "from_memory",
            Provenance::ReaderAssumed => "reader_assumed",
            Provenance::ModelInferred => "model_inferred",
            Provenance::TextExplicit => "text_explicit",
            Provenance::AuthorStated => "author_stated",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    #[default]
    Committed,
    Tentative,
    Hypothetical,
    Shelved,
    Rejected,
}

impl Status {
    /// Kept in the store but out of every graph: it hides, supersedes and authorizes nothing.
    pub fn retired(self) -> Option<Historical> {
        match self {
            Status::Shelved => Some(Historical::Shelved),
            Status::Rejected => Some(Historical::Rejected),
            _ => None,
        }
    }
}

/// Who may know of a Fact or Thread, from the most guarded to the most open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Visibility {
    Secret,
    #[default]
    Local,
    Common,
}

impl Visibility {
    pub fn name(self) -> &'static str {
        match self {
            Visibility::Secret => "secret",
            Visibility::Local => "local",
            Visibility::Common => "common",
        }
    }
}

#[derive(Debug, Default, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RawKbMaps {
    pub nodes: Strings,
    pub edges: Strings,
    pub deliveries: Strings,
    pub beliefs: Strings,
    pub reader: Strings,
    pub signals: Strings,
}

impl RawKbMaps {
    pub(crate) fn map_mut(&mut self, name: &str) -> &mut Strings {
        match name {
            "nodes" => &mut self.nodes,
            "edges" => &mut self.edges,
            "deliveries" => &mut self.deliveries,
            "beliefs" => &mut self.beliefs,
            "reader" => &mut self.reader,
            "signals" => &mut self.signals,
            _ => unreachable!(),
        }
    }
    pub(crate) fn maps(&self) -> [(&'static str, &Strings); 6] {
        [
            ("nodes", &self.nodes),
            ("edges", &self.edges),
            ("deliveries", &self.deliveries),
            ("beliefs", &self.beliefs),
            ("reader", &self.reader),
            ("signals", &self.signals),
        ]
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceSpan {
    pub doc_id: String,
    pub block_id: Option<String>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub cursor_start: Option<String>,
    pub cursor_end: Option<String>,
    pub quote: Option<String>,
    #[serde(rename = "sha256")]
    _sha256: Option<String>,
    #[serde(rename = "uri")]
    _uri: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Stakes {
    pub at_risk: Vec<String>,
    pub for_char: Vec<String>,
    #[serde(rename = "cost_if_fail")]
    _cost: String,
    #[serde(rename = "gain_if_succeed")]
    _gain: String,
}

#[derive(Deserialize)]
pub(crate) struct Record {
    pub id: String,
    #[serde(default)]
    pub canon_status: Status,
    #[serde(default, rename = "disposition_reason")]
    _disposition_reason: String,
    #[serde(default)]
    pub scaffolding: bool,
    #[serde(default, rename = "content_rating")]
    _content_rating: ContentRating,
    #[serde(default)]
    pub provenance: Provenance,
    pub frame_id: Option<String>,
    pub valid_from_story: Option<i64>,
    pub valid_until_story: Option<i64>,
    pub valid_from_page: Option<i64>,
    pub valid_until_page: Option<i64>,
    pub supersedes: Option<String>,
    #[serde(default)]
    pub spans: Vec<SourceSpan>,
    #[serde(default, rename = "meta")]
    _meta: BTreeMap<String, Value>,
    #[serde(rename = "attestation")]
    _attestation: Option<Attestation>,
    #[serde(default, rename = "variance")]
    _variance: Variance,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Variance {
    #[default]
    Canonical,
    Perspectival,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum ContentRating {
    #[default]
    General,
    Teen,
    Mature,
    Explicit,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Attestation {
    Attested,
    Disputed,
    ArchivalSilence,
    Invented,
    DeliberatelyBent,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Truth {
    #[default]
    Settled,
    OpenSlot,
    UnknowableByDesign,
    Superposed,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Track {
    External,
    Internal,
    Relational,
    Thematic,
    Ritual,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Lifecycle {
    #[default]
    Alive,
    Dead,
    Incapacitated,
    Absent,
    Unborn,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Condition {
    #[default]
    Intact,
    Damaged,
    Consumed,
    Lost,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EventRole {
    #[default]
    TurningPoint,
    Texture,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FactRole {
    Background,
    Clue,
    RedHerring,
    Secret,
    Alibi,
    Anomaly,
    Claim,
    Evidence,
    HotNote,
    Tombstone,
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mutability {
    Invariant,
    #[default]
    Evolving,
    Conditional,
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum StagingMode {
    #[default]
    Diegetic,
    Flashback,
    Dream,
    Montage,
    Frame,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Commitment {
    Promised,
    #[default]
    Ambient,
    Dropped,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Turn {
    Conflict,
    Juxtaposition,
    Revelation,
    Decision,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ThreadStatus {
    Planted,
    #[default]
    Open,
    Advanced,
    Resolved,
    Blocked,
    Refuted,
    Parked,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Affect {
    Suspense,
    Curiosity,
    Surprise,
    Promise,
    Yearning,
    Anticipation,
    Comfort,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    #[default]
    Linear,
    Recurring,
    Ritual,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Layer {
    #[default]
    Diegetic,
    Norm,
    Contract,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Rigor {
    #[default]
    Hard,
    Soft,
    Opaque,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Reliability {
    #[default]
    Reliable,
    Misreport,
    Underreport,
    Ambiguous,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Exposure {
    Withheld,
    Buried,
    #[default]
    Prominent,
    Flagged,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Channel {
    VisualAction,
    AudibleSpeech,
    PrivateSpeech,
    SensoryClue,
    InitialFact,
    SystemNotice,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Epistemic {
    KnowsTrue,
    BelievesFalse,
    Suspects,
    Unaware,
    Uncertain,
    Misremembers,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Acquisition {
    Observed,
    ToldBy,
    Inferred,
    Assumed,
    LiedTo,
    Initial,
}

#[derive(Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Modality {
    #[default]
    Factual,
    Lens,
}

#[derive(Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Rel {
    LocatedAt,
    Contains,
    ConnectedTo,
    SightlineTo,
    SoundBleedsTo,
    CausedBy,
    Foreshadows,
    PayoffFor,
    DependsOn,
    SimultaneousWith,
    RelatesTo,
    About,
    DisposedBy,
    BoundBy,
    MemberOf,
    ShapedBy,
    Rationalizes,
    Enables,
    Holds,
    Controls,
    Hinders,
    Violates,
    Refutes,
    Implies,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edge {
    pub src: String,
    pub dst: String,
    pub rel: Rel,
    #[serde(default)]
    pub props: BTreeMap<String, Value>,
}

impl Edge {
    pub fn waiver(&self) -> Option<&str> {
        (self.rel == Rel::Violates)
            .then(|| self.props.get("waiver_ref")?.as_str())
            .flatten()
    }
    pub fn flag(&self, key: &str) -> bool {
        self.props.get(key).and_then(Value::as_bool) == Some(true)
    }
    fn check(&self) -> Result<(), String> {
        use Rel::*;
        for (key, v) in &self.props {
            let ok = match (self.rel, key.as_str()) {
                (_, "anachrony")
                | (BoundBy, "exempt")
                | (Violates, "detected" | "cost_paid" | "public")
                | (Controls, "exclusive")
                | (MemberOf, "covert")
                | (RelatesTo, "public") => v.is_boolean(),
                (ConnectedTo, "door") => matches!(v.as_str(), Some("open" | "closed" | "locked")),
                (ConnectedTo, "distance_band") => matches!(
                    v.as_str(),
                    Some("adjacent" | "local" | "regional" | "distant")
                ),
                (ConnectedTo, "travel_time") => v.is_u64(),
                (Hinders, "severity") => matches!(v.as_str(), Some("partial" | "full")),
                (RelatesTo, "trust" | "power" | "warmth" | "intimacy" | "friction") => {
                    matches!(v.as_i64(), Some(-2..=2))
                }
                (RelatesTo, "status_label" | "frame")
                | (MemberOf, "role")
                | (DisposedBy, "reason")
                | (Violates, "waiver_scope" | "cost_note") => v.is_string(),
                (Violates, "waiver_ref") => v.as_str().is_some_and(|s| valid_id(s, false)),
                (DisposedBy, "decision") => matches!(v.as_str(), Some("adopt" | "reject")),
                _ => true,
            };
            if !ok {
                return Err(format!("Invalid props.{key}: {v}"));
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Delivery {
    pub recipient_id: String,
    pub event_id: Option<String>,
    pub fact_id: Option<String>,
    pub channel: Channel,
    pub summary: String,
    pub speech: Option<String>,
    pub t_story: Option<i64>,
    #[serde(default, rename = "seq")]
    _seq: i64,
    #[serde(default, rename = "addressed_to")]
    _addressed_to: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Belief {
    pub holder: String,
    pub target: String,
    pub epistemic_state: Epistemic,
    pub acquisition: Acquisition,
    #[serde(default)]
    pub modality: Modality,
    pub origin_event_id: Option<String>,
    pub source_event: Option<String>,
    pub delivery_id: Option<String>,
    #[serde(default)]
    pub value: Value,
}

#[derive(Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
#[allow(dead_code)] // Non-graph fields are still type checked on ingestion.
pub(crate) enum Body {
    Char {
        name: String,
        #[serde(default)]
        public_name: String,
        #[serde(default)]
        aliases: Vec<String>,
        #[serde(default)]
        lang: String,
        #[serde(default)]
        lifecycle: Lifecycle,
        #[serde(default)]
        skills_and_limits: Vec<String>,
        #[serde(default)]
        wants: Vec<String>,
        #[serde(default)]
        boundaries: Vec<String>,
        #[serde(default)]
        voice_notes: Vec<String>,
        #[serde(default)]
        motive: String,
        #[serde(default)]
        wound: String,
        #[serde(default)]
        social_role: String,
        #[serde(default)]
        public_role: String,
        #[serde(default)]
        blind_spots: Vec<String>,
        #[serde(default)]
        tags: Vec<String>,
        external_id: Option<String>,
        #[serde(default)]
        description: String,
    },
    Place {
        name: String,
        #[serde(default)]
        aliases: Vec<String>,
        #[serde(default)]
        lang: String,
        parent_place_id: Option<String>,
        #[serde(default)]
        description: String,
        #[serde(default)]
        tags: Vec<String>,
        external_id: Option<String>,
    },
    Object {
        name: String,
        #[serde(default)]
        aliases: Vec<String>,
        #[serde(default)]
        lang: String,
        #[serde(default)]
        unique: bool,
        #[serde(default)]
        concealed: bool,
        #[serde(default)]
        condition: Condition,
        quantity: Option<i64>,
        #[serde(default)]
        description: String,
        #[serde(default)]
        tags: Vec<String>,
        external_id: Option<String>,
    },
    Event {
        summary: String,
        t_story: Option<i64>,
        t_page: Option<i64>,
        location_id: Option<String>,
        #[serde(default)]
        role: EventRole,
        track: Option<Track>,
        turn_type: Option<Turn>,
        #[serde(default)]
        actors: Vec<String>,
        #[serde(default)]
        participants: Vec<String>,
        #[serde(default)]
        observers: Vec<String>,
        #[serde(default)]
        kills: Vec<String>,
        #[serde(default)]
        posthumous_actors: Vec<String>,
        #[serde(default)]
        mentions: Vec<String>,
        staging_pos: Option<i64>,
        #[serde(default)]
        staging_mode: StagingMode,
        referenced_event_id: Option<String>,
        temporal_rel: Option<String>,
        duration_mode: Option<String>,
        external_id: Option<String>,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        description: String,
    },
    Thread {
        summary: String,
        #[serde(default)]
        status: ThreadStatus,
        affect_type: Option<Affect>,
        #[serde(default)]
        mode: Mode,
        #[serde(default)]
        truth_mode: Truth,
        track: Option<Track>,
        parent_id: Option<String>,
        setup_event_id: Option<String>,
        payoff_event_id: Option<String>,
        deadline: Option<i64>,
        #[serde(default)]
        projected_outcome: String,
        #[serde(default)]
        visible_sign: String,
        #[serde(default)]
        visibility: Visibility,
        stakes: Option<Stakes>,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        description: String,
        #[serde(default)]
        closure_note: String,
        #[serde(default)]
        closed_by: Vec<String>,
        #[serde(default)]
        commitment: Commitment,
        target_payoff_page: Option<i64>,
        last_touched_page: Option<i64>,
        needs_plant_before_page: Option<i64>,
    },
    Fact {
        text: String,
        #[serde(default)]
        visibility: Visibility,
        #[serde(default)]
        truth_mode: Truth,
        #[serde(default)]
        observable_sign: String,
        role: Option<FactRole>,
        #[serde(default)]
        mutability: Mutability,
        decay_after_story: Option<u64>,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        description: String,
    },
    Group {
        name: String,
        #[serde(default)]
        aliases: Vec<String>,
        #[serde(default)]
        lang: String,
        #[serde(default)]
        group_kind: String,
        #[serde(default)]
        public_face: String,
        #[serde(default)]
        impulse: String,
        leader_id: Option<String>,
        home_place_id: Option<String>,
        #[serde(default)]
        dissolved: bool,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        description: String,
    },
    Constraint {
        name: String,
        #[serde(default)]
        layer: Layer,
        #[serde(default)]
        rigor: Rigor,
        statement: String,
        #[serde(default)]
        cost_or_consequence: String,
        enforced_by: Option<String>,
        #[serde(default)]
        observable_sign: String,
        #[serde(default)]
        exception_or_dissent: String,
        #[serde(default)]
        forbids_tags: Vec<String>,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        locked_hashes: Strings,
        formal_spec: Option<FormalSpec>,
        #[serde(default)]
        description: String,
    },
    Reader {
        target: String,
        revealed_at_page: Option<i64>,
        #[serde(default)]
        reliability: Reliability,
        #[serde(default)]
        exposure: Exposure,
        #[serde(default)]
        framing: String,
        #[serde(default)]
        omitted_by_narrator: bool,
        narrator_id: Option<String>,
    },
    Signal {
        concept: String,
        target: Option<String>,
        t_page: Option<i64>,
        t_story: Option<i64>,
        value: f64,
        phase: Option<f64>,
        #[serde(default)]
        phase_label: String,
        cycle: Option<u64>,
        #[serde(default)]
        note: String,
        #[serde(default)]
        secret: bool,
    },
    Edge(Edge),
    Delivery(Delivery),
    Belief(Belief),
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct FormalSpec {
    template_id: String,
    template_version: String,
    slot_bindings: BTreeMap<String, Value>,
    confirmed_dep_hashes: Strings,
    confirmed_rule_sha256: String,
    plain_english_gloss: String,
    state: String,
    proposed_by: String,
    confirmed_at_frontier: Option<String>,
}

fn valid_id(id: &str, assertion: bool) -> bool {
    let body = if assertion {
        let Some(body) = id.strip_prefix('^') else {
            return false;
        };
        body
    } else {
        id
    };
    !body.is_empty()
        && id.chars().count() <= 128
        && !body.starts_with(|c: char| c.is_ascii_digit() || matches!(c, ':' | '-' | '/'))
        && !body.chars().any(|c| {
            c.is_whitespace()
                || (c.is_ascii()
                    && !c.is_ascii_alphanumeric()
                    && !matches!(c, ':' | '_' | '-' | '/'))
        })
}

impl Record {
    pub fn kind(&self) -> &'static str {
        use Body::*;
        match &self.body {
            Char { .. } => "Char",
            Place { .. } => "Place",
            Object { .. } => "Object",
            Group { .. } => "Group",
            Event { .. } => "Event",
            Thread { .. } => "Thread",
            Fact { .. } => "Fact",
            Constraint { .. } => "Constraint",
            Edge(_) => "Edge",
            Delivery(_) => "Delivery",
            Belief(_) => "Belief",
            Reader { .. } => "Reader",
            Signal { .. } => "Signal",
        }
    }
    pub fn view(&self) -> &'static str {
        if self.canon_status == Status::Hypothetical {
            return "H";
        }
        match self.body {
            Body::Delivery(_) | Body::Belief(_) => "B",
            Body::Reader { .. } => "R",
            Body::Thread { .. } | Body::Signal { .. } => "D",
            _ => "W",
        }
    }
    pub fn formal(&self) -> Option<&FormalSpec> {
        if let Body::Constraint { formal_spec, .. } = &self.body {
            formal_spec.as_ref()
        } else {
            None
        }
    }
    /// Text hashes an author signed; an empty map locks nothing.
    pub fn locks(&self) -> Option<&Strings> {
        match &self.body {
            Body::Constraint { locked_hashes, .. } if !locked_hashes.is_empty() => {
                Some(locked_hashes)
            }
            _ => None,
        }
    }
    pub fn visibility(&self) -> Option<Visibility> {
        match self.body {
            Body::Fact { visibility, .. } | Body::Thread { visibility, .. } => Some(visibility),
            _ => None,
        }
    }
    pub fn invariant(&self) -> bool {
        self.canon_status == Status::Committed
            && matches!(
                self.body,
                Body::Fact {
                    mutability: Mutability::Invariant,
                    ..
                }
            )
    }
    pub fn invalid_field<'a>(map: &'a str, json: &str) -> &'a str {
        let Ok(raw) = serde_json::from_str::<Value>(json) else {
            return map;
        };
        if raw
            .get("spans")
            .is_some_and(|spans| Vec::<SourceSpan>::deserialize(spans).is_err())
        {
            return "spans";
        }
        if map == "edges" && Rel::deserialize(&raw["rel"]).is_err() {
            return "rel";
        }
        if map == "nodes"
            && !matches!(
                raw["kind"].as_str(),
                Some(
                    "Char"
                        | "Object"
                        | "Place"
                        | "Fact"
                        | "Event"
                        | "Constraint"
                        | "Thread"
                        | "Group"
                )
            )
        {
            return "kind";
        }
        if raw.get("view").is_some() {
            return "view";
        }
        map
    }
    pub fn parse(map: &str, id: &str, json: &str) -> Result<Self, String> {
        let mut value: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let fields = value.as_object_mut().ok_or("Expected a JSON object")?;
        let kind = match map {
            "nodes" => None,
            "edges" => Some("Edge"),
            "deliveries" => Some("Delivery"),
            "beliefs" => Some("Belief"),
            "reader" => Some("Reader"),
            "signals" => Some("Signal"),
            _ => unreachable!(),
        };
        if let Some(k) = kind {
            if fields.insert("kind".into(), Value::from(k)).is_some() {
                return Err("Unexpected kind on assertion".into());
            }
        }
        let r: Record = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if id != r.id
            || !valid_id(id, kind.is_some())
            || r.supersedes
                .as_ref()
                .is_some_and(|s| s.starts_with('^') != kind.is_some())
        {
            return Err(format!("Invalid {map} key or mismatched id: {}", r.id));
        }
        use Body::*;
        let label = match &r.body {
            Char { name, .. } | Group { name, .. } | Object { name, .. } | Place { name, .. } => {
                name
            }
            Constraint {
                name, statement, ..
            } => {
                if statement.is_empty() {
                    return Err("Empty statement".into());
                }
                if let Some(f) = r.formal() {
                    if f.template_id.is_empty()
                        || f.template_version.is_empty()
                        || !matches!(f.state.as_str(), "active" | "proposed" | "suspended")
                        || (f.state == "active" && f.confirmed_at_frontier.is_none())
                        || !matches!(f.proposed_by.as_str(), "author" | "llm_extractor")
                        || f.slot_bindings.values().any(|v| {
                            !(v.is_string()
                                || v.is_i64()
                                || v.as_array().is_some_and(|a| a.iter().all(Value::is_string)))
                        })
                    {
                        return Err("Invalid formal_spec".into());
                    }
                }
                name
            }
            Thread { summary, .. } | Event { summary, .. } => summary,
            Fact { text, .. } => text,
            _ if kind.is_none() => return Err("Expected node kind".into()),
            Edge(e) => {
                e.check()?;
                id
            }
            Belief(b) if b.value.is_array() || b.value.is_object() => {
                return Err("Expected scalar belief value".into())
            }
            Delivery(d) => &d.summary,
            Signal { concept, phase, .. } => {
                if phase.is_some_and(|p| !(0.0..1.0).contains(&p)) {
                    return Err("Invalid signal phase".into());
                }
                concept
            }
            _ => id,
        };
        if label.is_empty() {
            return Err("Empty record label".into());
        }
        Ok(r)
    }
}
