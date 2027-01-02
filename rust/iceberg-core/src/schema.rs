use super::*;
use serde_json::Value;

/// Who may see a record: characters and readers (`Story`), the author's craft and telling (`Telling`),
/// or the author's private planning and editorial notes (`Editorial`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    Story,
    Telling,
    Editorial,
}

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
    pub fn name(self) -> &'static str {
        match self {
            Provenance::FromMemory => "from_memory",
            Provenance::ReaderAssumed => "reader_assumed",
            Provenance::ModelInferred => "model_inferred",
            Provenance::TextExplicit => "text_explicit",
            Provenance::AuthorStated => "author_stated",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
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

/// Who may know a fact, rule, thread or want, from the most guarded to the most open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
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
    pub sayings: Strings,
    pub plays: Strings,
}

impl RawKbMaps {
    pub fn map(&self, name: &str) -> &Strings {
        match name {
            "nodes" => &self.nodes,
            "edges" => &self.edges,
            "deliveries" => &self.deliveries,
            "beliefs" => &self.beliefs,
            "reader" => &self.reader,
            "signals" => &self.signals,
            "sayings" => &self.sayings,
            "plays" => &self.plays,
            _ => unreachable!(),
        }
    }
    pub fn map_mut(&mut self, name: &str) -> &mut Strings {
        match name {
            "nodes" => &mut self.nodes,
            "edges" => &mut self.edges,
            "deliveries" => &mut self.deliveries,
            "beliefs" => &mut self.beliefs,
            "reader" => &mut self.reader,
            "signals" => &mut self.signals,
            "sayings" => &mut self.sayings,
            "plays" => &mut self.plays,
            _ => unreachable!(),
        }
    }
    pub fn maps(&self) -> [(&'static str, &Strings); 8] {
        [
            ("nodes", &self.nodes),
            ("edges", &self.edges),
            ("deliveries", &self.deliveries),
            ("beliefs", &self.beliefs),
            ("reader", &self.reader),
            ("signals", &self.signals),
            ("sayings", &self.sayings),
            ("plays", &self.plays),
        ]
    }
}

/// Where a record was found, by document and quote.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSpan {
    pub doc_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Stakes {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub at_risk: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub for_char: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Lang(pub String);

impl Default for Lang {
    fn default() -> Self {
        Self("en".into())
    }
}

/// One record. Its fields, and those of each body, are in the order that a brief lists them.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Record {
    pub frame_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub true_in_story: Option<bool>,
    #[serde(default)]
    pub canon_status: Status,
    #[serde(default)]
    pub disposition_reason: String,
    #[serde(default)]
    pub scaffolding: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    #[serde(default)]
    pub content_rating: ContentRating,
    #[serde(default)]
    pub provenance: Provenance,
    pub attestation: Option<Attestation>,
    pub valid_from_story: Option<i64>,
    pub valid_until_story: Option<i64>,
    pub valid_from_page: Option<i64>,
    pub valid_until_page: Option<i64>,
    pub supersedes: Option<String>,
    #[serde(default)]
    pub spans: Vec<SourceSpan>,
    #[serde(default)]
    pub meta: BTreeMap<String, Value>,
    pub id: String,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentRating {
    #[default]
    General,
    Teen,
    Mature,
    Explicit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attestation {
    Attested,
    Disputed,
    ArchivalSilence,
    Invented,
    DeliberatelyBent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Truth {
    #[default]
    Settled,
    OpenSlot,
    UnknowableByDesign,
    Superposed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Track {
    External,
    Internal,
    Relational,
    Thematic,
    Ritual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    #[default]
    Alive,
    Dead,
    Incapacitated,
    Absent,
    Unborn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Condition {
    #[default]
    Intact,
    Damaged,
    Consumed,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventRole {
    #[default]
    TurningPoint,
    Texture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactRole {
    Background,
    Clue,
    RedHerring,
    Secret,
    Alibi,
    Anomaly,
    Claim,
    Evidence,
    Tombstone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mutability {
    Invariant,
    #[default]
    Evolving,
    Conditional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Commitment {
    Promised,
    #[default]
    Ambient,
    Dropped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Turn {
    Conflict,
    Juxtaposition,
    Revelation,
    Decision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadStatus {
    Planted,
    #[default]
    Open,
    Advanced,
    Resolved,
    Blocked,
    Refuted,
    Parked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Affect {
    Promise,
    Yearning,
    Anticipation,
    Comfort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Linear,
    Recurring,
    Ritual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    #[default]
    Diegetic,
    Norm,
    Contract,
    Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Rigor {
    #[default]
    Hard,
    Soft,
    Opaque,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reliability {
    #[default]
    Reliable,
    Misreport,
    Underreport,
    Ambiguous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Exposure {
    Withheld,
    Buried,
    #[default]
    Prominent,
    Flagged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    VisualAction,
    SensoryClue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Person {
    First,
    Second,
    Third,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tense {
    Past,
    Present,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceKnows {
    Everything,
    Own,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SayingHow {
    Names,
    Asserts,
    Denies,
    Asks,
    Promises,
    Hides,
    Likens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LikeningForm {
    Simile,
    Metaphor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Angle {
    Unknowing,
    Refusing,
    Sense,
    Place,
    Parts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Epistemic {
    KnowsTrue,
    BelievesFalse,
    Suspects,
    Unaware,
    Uncertain,
    Misremembers,
    // Output only. A character can report confidence without the author's verdict.
    #[serde(skip_deserializing)]
    Certain,
    #[serde(skip_deserializing)]
    Disbelieves,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Acquisition {
    Observed,
    ToldBy,
    Inferred,
    Assumed,
    LiedTo,
    Initial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Modality {
    #[default]
    Factual,
    Lens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rel {
    LocatedAt,
    Contains,
    ConnectedTo,
    SightlineTo,
    SoundBleedsTo,
    CausedBy,
    Foreshadows,
    PayoffFor,
    DependsOn,
    RelatesTo,
    About,
    BoundBy,
    MemberOf,
    Rationalizes,
    Enables,
    Holds,
    Controls,
    Hinders,
    Advances,
    Grants,
    Costs,
    Ends,
    Opposes,
    Needs,
    Violates,
    Refutes,
    CountsAgainst,
    Implies,
    Evokes,
}

/// What a known prop of an edge may hold.
#[derive(PartialEq)]
pub(crate) enum Prop {
    Flag,
    Text,
    NodeId,
    Count,
    Scale,
    OneOf(&'static [&'static str]),
}

impl Prop {
    /// `None` for a prop that nothing defines: it is accepted unchecked, and no restricted view shows it.
    pub fn of(rel: Rel, key: &str) -> Option<Self> {
        use Rel::*;
        Some(match (rel, key) {
            (_, "anachrony" | "public")
            | (BoundBy, "exempt")
            | (Violates, "detected" | "cost_paid")
            | (Controls, "exclusive")
            | (MemberOf, "covert")
            | (Evokes, "real") => Prop::Flag,
            (ConnectedTo, "door") => Prop::OneOf(&["open", "closed", "locked"]),
            (ConnectedTo, "distance_band") => {
                Prop::OneOf(&["adjacent", "local", "regional", "distant"])
            }
            (ConnectedTo, "travel_time") => Prop::Count,
            (Hinders, "severity") => Prop::OneOf(&["partial", "full"]),
            (RelatesTo, "trust" | "power" | "warmth" | "intimacy" | "friction") => Prop::Scale,
            (RelatesTo, "status_label" | "frame")
            | (MemberOf, "role")
            | (Violates, "waiver_scope" | "cost_note")
            | (
                Evokes | DependsOn | CausedBy | Enables | Foreshadows | PayoffFor | CountsAgainst
                | BoundBy | Violates,
                "ground",
            )
            | (Costs, "price") => Prop::Text,
            (Violates, "waiver_ref") => Prop::NodeId,
            _ => return None,
        })
    }
    fn accepts(&self, v: &Value) -> bool {
        match self {
            Prop::Flag => v.is_boolean(),
            Prop::Text => v.is_string(),
            Prop::NodeId => v.as_str().is_some_and(|s| valid_id(s, false)),
            Prop::Count => v.is_u64(),
            Prop::Scale => matches!(v.as_i64(), Some(-2..=2)),
            Prop::OneOf(words) => v.as_str().is_some_and(|s| words.contains(&s)),
        }
    }
}

/// One destination ID on an edge, or two or more required together. Always non-empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Targets(Vec<String>);

impl Targets {
    pub fn one(id: String) -> Self {
        Self(vec![id])
    }
    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
    pub fn is_joint(&self) -> bool {
        self.0.len() > 1
    }
    pub fn first(&self) -> &str {
        &self.0[0]
    }
    pub fn single(&self) -> Option<&str> {
        (self.0.len() == 1).then(|| self.0[0].as_str())
    }
    pub fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|d| d == id)
    }
    pub fn join(&self, sep: &str) -> String {
        self.0.join(sep)
    }
    pub(crate) fn as_set(&self) -> BTreeSet<&str> {
        self.iter().collect()
    }
}

impl AsRef<str> for Targets {
    fn as_ref(&self) -> &str {
        self.first()
    }
}

impl Serialize for Targets {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0.as_slice() {
            [one] => s.serialize_str(one),
            many => many.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Targets {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            One(String),
            Many(Vec<String>),
        }
        match Raw::deserialize(d)? {
            Raw::One(one) => Ok(Self::one(one)),
            Raw::Many(many) if many.len() >= 2 => Ok(Self(many)),
            Raw::Many(_) => Err(serde::de::Error::custom(
                "joint dst requires at least two IDs",
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub src: String,
    pub rel: Rel,
    pub dst: Targets,
    #[serde(default)]
    pub props: BTreeMap<String, Value>,
}

impl Edge {
    pub(crate) fn annotated(&self) -> bool {
        self.rel == Rel::CountsAgainst
            || self.dst.is_joint()
            || (Prop::of(self.rel, "ground").is_some() && self.props.contains_key("ground"))
    }

    pub fn waiver(&self) -> Option<&str> {
        (self.rel == Rel::Violates)
            .then(|| self.props.get("waiver_ref")?.as_str())
            .flatten()
    }
    pub fn flag(&self, key: &str) -> bool {
        self.props.get(key).and_then(Value::as_bool) == Some(true)
    }
    fn check(&self) -> Result<(), String> {
        if self.dst.is_joint() {
            if !matches!(self.rel, Rel::DependsOn | Rel::CausedBy) {
                return Err(format!(
                    "Joint dst is only allowed on depends_on and caused_by, not {:?}",
                    self.rel
                ));
            }
            let mut seen = HashSet::new();
            for d in self.dst.iter() {
                if !valid_id(d, d.starts_with('^')) || !seen.insert(d) {
                    return Err(format!("Invalid or duplicate dst: {d}"));
                }
            }
        }
        match self
            .props
            .iter()
            .find(|(key, v)| Prop::of(self.rel, key).is_some_and(|p| !p.accepts(v)))
        {
            Some((key, v)) => Err(format!("Invalid props.{key}: {v}")),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub recipient_id: String,
    pub event_id: Option<String>,
    pub fact_id: Option<String>,
    pub channel: Channel,
    pub summary: String,
    pub t_story: Option<i64>,
    #[serde(default)]
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Belief {
    pub holder: String,
    pub target: String,
    pub epistemic_state: Epistemic,
    #[serde(default)]
    pub value: Value,
    pub acquisition: Acquisition,
    #[serde(default)]
    pub modality: Modality,
    pub source_event: Option<String>,
    pub delivery_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Char {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub public_name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub lang: Lang,
    #[serde(default)]
    pub lifecycle: Lifecycle,
    #[serde(default)]
    pub skills_and_limits: Vec<String>,
    #[serde(default)]
    pub boundaries: Vec<String>,
    #[serde(default)]
    pub motive: String,
    #[serde(default)]
    pub wound: String,
    #[serde(default)]
    pub public_role: String,
    #[serde(default)]
    pub blind_spots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub lang: Lang,
    pub parent_place_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Object {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub lang: Lang,
    #[serde(default)]
    pub unique: bool,
    #[serde(default)]
    pub concealed: bool,
    #[serde(default)]
    pub condition: Condition,
    pub quantity: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub summary: String,
    pub t_story: Option<i64>,
    pub t_page: Option<i64>,
    pub location_id: Option<String>,
    #[serde(default)]
    pub role: EventRole,
    pub track: Option<Track>,
    pub turn_type: Option<Turn>,
    #[serde(default)]
    pub actors: Vec<String>,
    #[serde(default)]
    pub participants: Vec<String>,
    #[serde(default)]
    pub observers: Vec<String>,
    #[serde(default)]
    pub kills: Vec<String>,
    #[serde(default)]
    pub posthumous_actors: Vec<String>,
    #[serde(default)]
    pub mentions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub teller: Option<String>,
    pub staging_pos: Option<i64>,
    /// How old people are here, in years.
    #[serde(default)]
    pub ages: BTreeMap<String, u32>,
}

impl Event {
    /// Everyone present. `mentions` are only talked about, so they witness nothing.
    pub fn present_chars(&self) -> impl Iterator<Item = &str> {
        [
            &self.actors,
            &self.participants,
            &self.observers,
            &self.kills,
            &self.posthumous_actors,
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .chain(self.teller.as_deref())
    }

    /// Characters who directly witness an event.
    pub(crate) fn witnesses_char(&self, holder: &str) -> bool {
        self.actors
            .iter()
            .chain(&self.participants)
            .chain(&self.observers)
            .any(|c| c == holder)
            || self.teller.as_deref() == Some(holder)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub summary: String,
    #[serde(default)]
    pub status: ThreadStatus,
    pub affect_type: Option<Affect>,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub truth_mode: Truth,
    pub track: Option<Track>,
    pub parent_id: Option<String>,
    pub setup_event_id: Option<String>,
    pub payoff_event_id: Option<String>,
    #[serde(default)]
    pub visible_sign: String,
    #[serde(default)]
    pub visibility: Visibility,
    #[serde(default)]
    pub closed_by: Vec<String>,
    pub stakes: Option<Stakes>,
    #[serde(default)]
    pub commitment: Commitment,
    pub target_payoff_page: Option<i64>,
    pub last_touched_page: Option<i64>,
    pub needs_plant_before_page: Option<i64>,
}

impl Thread {
    pub fn is_open(&self) -> bool {
        use ThreadStatus::*;
        matches!(self.status, Planted | Open | Advanced | Blocked)
    }
    pub fn closers(&self) -> impl Iterator<Item = &String> {
        self.payoff_event_id.iter().chain(&self.closed_by)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub text: String,
    #[serde(default)]
    pub visibility: Visibility,
    #[serde(default)]
    pub truth_mode: Truth,
    #[serde(default)]
    pub observable_sign: String,
    pub role: Option<FactRole>,
    #[serde(default)]
    pub mutability: Mutability,
    pub decay_after_story: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub lang: Lang,
    #[serde(default)]
    pub group_kind: String,
    #[serde(default)]
    pub public_face: String,
    pub leader_id: Option<String>,
    pub home_place_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Constraint {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    #[serde(default)]
    pub layer: Layer,
    #[serde(default)]
    pub rigor: Rigor,
    pub statement: String,
    #[serde(default)]
    pub visibility: Visibility,
    #[serde(default)]
    pub cost_or_consequence: String,
    pub enforced_by: Option<String>,
    #[serde(default)]
    pub observable_sign: String,
    #[serde(default)]
    pub exception_or_dissent: String,
    #[serde(default)]
    pub forbids_tags: Vec<String>,
    /// How many steps of story time make a year.
    pub year: Option<std::num::NonZeroU32>,
}

/// Psychic distance of a `Part`: always `1..=5`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct Distance(u8);

impl Distance {
    pub fn get(self) -> u8 {
        self.0
    }
}

impl<'de> Deserialize<'de> for Distance {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = u8::deserialize(d)?;
        if (1..=5).contains(&value) {
            Ok(Self(value))
        } else {
            Err(serde::de::Error::custom(
                "Invalid part distance (must be 1..=5)",
            ))
        }
    }
}

/// Genette's duration: how a stretch of the telling paces its story time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pace {
    Scene,
    Summary,
    Pause,
    Ellipsis,
}

/// A stretch of the telling: a volume, a chapter, a beat, a section of a paper. Parts nest to any depth.
///
/// It starts at `from_page` and runs until the next one starts, so what it holds is never written down twice.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub summary: String,
    #[serde(default)]
    pub level: String,
    pub parent_id: Option<String>,
    pub from_page: Option<i64>,
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub change: String,
    #[serde(default)]
    pub after: String,
    pub voice: Option<String>,
    pub seen_by: Option<String>,
    pub distance: Option<Distance>,
    pub pace: Option<Pace>,
    pub dominant: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Clock {
    #[default]
    Page,
    Story,
    None,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub means: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scheme {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub clock: Clock,
}

impl Scheme {
    fn check(&self) -> Result<(), String> {
        let mut roles = HashSet::new();
        let mut steps = HashSet::new();
        let blank = |s: &str| s.trim().is_empty() || s.contains(['\r', '\n']);
        for role in &self.roles {
            if blank(role) || !roles.insert(role) {
                return Err(format!("Empty or repeated role {role:?}"));
            }
        }
        for step in &self.steps {
            if blank(&step.name) || !steps.insert(&step.name) {
                return Err(format!("Empty or repeated step {:?}", step.name));
            }
            if let Some(role) = &step.by {
                if !roles.contains(role) {
                    return Err(format!(
                        "Add {role:?} to roles or change by on {}",
                        step.name
                    ));
                }
            }
            if step.means.as_deref().is_some_and(blank) {
                return Err("Give means in one line".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Play {
    pub what: String,
    pub scheme: String,
    pub name: String,
    #[serde(rename = "in")]
    pub storyline: Option<String>,
    #[serde(default)]
    pub implied: bool,
    #[serde(default)]
    pub reversed: bool,
}

/// Who is speaking or narrating, and how they talk. Author only.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    pub char_id: Option<String>,
    pub person: Option<Person>,
    pub tense: Option<Tense>,
    pub knows: Option<VoiceKnows>,
    pub to: Option<String>,
    #[serde(default)]
    pub traits: Vec<String>,
}

impl Voice {
    /// Default is `own` with a `char_id` and `everything` without.
    pub fn effective_knows(&self) -> VoiceKnows {
        self.knows.unwrap_or(if self.char_id.is_some() {
            VoiceKnows::Own
        } else {
            VoiceKnows::Everything
        })
    }
}

/// A recurring image or figure. `parent_id` nests smaller images inside larger ones. Author only.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub name: String,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProblemStatus {
    #[default]
    Open,
    Fixed,
    Accepted,
}

/// A story problem noticed by the author or a reader. Author only.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub text: String,
    #[serde(default)]
    pub on: Vec<String>,
    #[serde(default)]
    pub because_of: Vec<String>,
    #[serde(default)]
    pub tried: Vec<String>,
    #[serde(default)]
    pub status: ProblemStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Aim {
    #[default]
    Get,
    Keep,
    Escape,
}

/// A character or group can want something without the reader ever waiting for it.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Want {
    pub owner: String,
    #[serde(rename = "for")]
    pub for_who: Option<String>,
    pub from: Option<String>,
    #[serde(default)]
    pub aim: Aim,
    pub text: String,
    #[serde(default)]
    pub visibility: Visibility,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Want {
    pub(crate) fn known_to(&self, who: &str) -> bool {
        self.visibility == Visibility::Common
            || self.visibility == Visibility::Local && self.owner == who
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Confirmed,
    Overturned,
}

/// What the reader expects. Omit `text` when `target` is a Fact or Event they expect as stated.
/// Omit `outcome` when the book never settles it.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    pub target: String,
    pub text: Option<String>,
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub because_of: Vec<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ParallelMatch {
    Same,
    Opposite,
    Changed,
}

/// Top-level sides as a list, or a map from each parent side ID to its piece inside `in`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    untagged,
    expecting = "sides must be a list of IDs, or a map from each side of `in` to its piece"
)]
pub enum Sides {
    Top(Vec<String>),
    BySide(BTreeMap<String, String>),
}

impl Default for Sides {
    fn default() -> Self {
        Self::Top(Vec::new())
    }
}

impl Sides {
    pub(crate) fn pieces(&self) -> impl Iterator<Item = &str> {
        let (top, map) = match self {
            Self::Top(v) => (Some(v.iter()), None),
            Self::BySide(m) => (None, Some(m.values())),
        };
        top.into_iter()
            .flatten()
            .chain(map.into_iter().flatten())
            .map(String::as_str)
    }

    pub(crate) fn by_side(&self) -> Option<&BTreeMap<String, String>> {
        match self {
            Self::BySide(m) => Some(m),
            Self::Top(_) => None,
        }
    }

    /// Distinct piece IDs in side order.
    pub(crate) fn distinct_pieces(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        self.pieces().filter(|&id| seen.insert(id)).collect()
    }
}

/// A comparison of two or more records, or one correspondence inside a larger comparison. Author only.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Parallel {
    pub sides: Sides,
    #[serde(rename = "in")]
    pub parent: Option<String>,
    #[serde(rename = "match")]
    pub kind: Option<ParallelMatch>,
    #[serde(default)]
    pub ground: String,
    #[serde(default)]
    pub through: Vec<String>,
    pub measure: Option<String>,
    #[serde(default)]
    pub unspoken: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Parallel {
    pub(crate) fn pieces(&self) -> impl Iterator<Item = &str> {
        self.sides.pieces()
    }

    pub(crate) fn refs(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.parent
            .as_deref()
            .map(|id| ("in", id))
            .into_iter()
            .chain(self.measure.as_deref().map(|id| ("measure", id)))
            .chain(self.through.iter().map(|id| ("through", id.as_str())))
    }

    fn check(&self) -> Result<(), String> {
        let ok = |id: &str| valid_id(id, id.starts_with('^'));
        match (&self.parent, &self.sides) {
            (None, Sides::Top(list)) => {
                let mut seen = HashSet::new();
                for id in list {
                    if !ok(id) || !seen.insert(id.as_str()) {
                        return Err(format!("Invalid or duplicate side: {id}"));
                    }
                }
                if seen.len() < 2 {
                    return Err("A parallel needs at least two distinct sides".into());
                }
            }
            (Some(_), Sides::BySide(map)) if map.is_empty() => {
                return Err("A parallel row needs at least one piece".into());
            }
            (Some(_), Sides::BySide(map)) => {
                if let Some((k, v)) = map.iter().find(|(k, v)| !ok(k) || !ok(v)) {
                    return Err(format!("Invalid side entry: {k}={v}"));
                }
            }
            (None, Sides::BySide(_)) => {
                return Err("Mapped sides require 'in' naming the parent parallel".into());
            }
            (Some(_), Sides::Top(_)) => {
                return Err("Inside 'in', map each parent side to its piece in 'sides'".into());
            }
        }
        if let Some((field, id)) = self.refs().find(|(_, id)| !ok(id)) {
            return Err(format!("Invalid {field}: {id}"));
        }
        Ok(())
    }
}

impl Fact {
    pub(crate) fn is_canon(&self) -> bool {
        use FactRole::*;
        !matches!(
            self.role,
            Some(Claim | Alibi | RedHerring | Evidence | Tombstone)
        )
    }
}

impl Saying {
    /// What the line openly speaks of. Nobody who hears an evasion is told what it avoids.
    pub(crate) fn open_target(&self) -> Option<&String> {
        self.target
            .as_ref()
            .filter(|_| self.how != Some(SayingHow::Hides))
    }

    /// An explicit addressee need not be on the scene. Nobody hears narration.
    pub(crate) fn heard_by<'a>(&self, who: &str, get: impl Fn(&str) -> Option<&'a Record>) -> bool {
        if !matches!(get(&self.speaker).map(|r| &r.body), Some(Body::Char(_))) {
            return false;
        }
        let addressed = self.to.iter().any(|id| id == who);
        let Some(scene) = &self.event_id else {
            return addressed;
        };
        matches!(get(scene).map(|r| &r.body), Some(Body::Event(e))
            if addressed || (!self.private && e.witnesses_char(who)))
    }

    /// An assertion at the telling can disclose one item from that tale.
    /// Questions and denials give the listener the words alone.
    pub(crate) fn tells_from<'a>(
        &self,
        target: &Record,
        get: impl Fn(&str) -> Option<&'a Record>,
    ) -> bool {
        self.how == Some(SayingHow::Asserts)
            && !self.words.trim().is_empty()
            && self.target.as_ref() == Some(&target.id)
            && self.event_id.as_ref().is_some_and(|id| {
                target.frame_id.as_ref() == Some(id)
                    && matches!(get(id).map(|r| &r.body), Some(Body::Event(e)) if e.teller.is_some())
            })
    }

    pub(crate) fn authorizes<'a>(
        &self,
        line: &'a Record,
        belief: &Record,
        b: &Belief,
        get: impl Fn(&str) -> Option<&'a Record>,
    ) -> bool {
        if self.open_target().is_none()
            || self.words.trim().is_empty()
            || self.speaker == b.holder
            || !self.heard_by(&b.holder, &get)
        {
            return false;
        }
        let event_frame = self
            .event_id
            .as_deref()
            .and_then(&get)
            .and_then(|e| e.frame_id.as_ref());
        if get(&b.target).is_some_and(|target| {
            target.frame_id != belief.frame_id && !self.tells_from(target, &get)
        }) {
            return false;
        }
        let spoken = Floors::from_lookup(line, &get).story;
        if line.frame_id.as_ref().or(event_frame) != belief.frame_id.as_ref()
            || event_frame.is_some_and(|frame| Some(frame) != belief.frame_id.as_ref())
            || matches!((spoken, belief.valid_from_story), (Some(t), Some(k)) if t > k)
        {
            return false;
        }
        let same_event =
            self.event_id.is_none() || b.source_event.is_none() || self.event_id == b.source_event;
        (b.acquisition != Acquisition::Observed || same_event)
            && (self.open_target() == Some(&b.target)
                || (self.event_id.as_ref() == Some(&b.target)
                    && matches!(get(&b.target).map(|t| &t.body), Some(Body::Event(_)))))
    }
}

/// A voice or character puts something into words, or hides it.
/// `target` and `how` are always required on input; a restricted view drops both when the target is hidden.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Saying {
    pub speaker: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<SayingHow>,
    #[serde(default)]
    pub words: String,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub private: bool,
    pub event_id: Option<String>,
    pub t_page: Option<i64>,
    pub t_story: Option<i64>,
    #[serde(rename = "as")]
    pub liken_as: Option<String>,
    pub form: Option<LikeningForm>,
    #[serde(default)]
    pub ground: String,
    pub colored_by: Option<String>,
    pub angle: Option<Angle>,
    pub recognized_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reader {
    pub target: String,
    pub revealed_at_page: Option<i64>,
    #[serde(default)]
    pub reliability: Reliability,
    #[serde(default)]
    pub exposure: Exposure,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    pub concept: String,
    pub target: Option<String>,
    pub t_page: Option<i64>,
    pub t_story: Option<i64>,
    pub value: f64,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub secret: bool,
}

// Only nodes store their kind. An assertion's map supplies it on read.
#[derive(Serialize)]
struct Node<'a, T> {
    kind: &'static str,
    #[serde(flatten)]
    fields: &'a T,
}

macro_rules! record_kinds {
    (story: $($public:ident),*;
     author: $($private:ident => $audience:ident),*;
     assertions: $($assertion:ident => $map:literal),*;) => {
        pub const PUBLIC_NODE_KINDS: &[&str] = &[$(stringify!($public)),*];
        pub const NODE_KINDS: &[&str] = &[$(stringify!($public),)* $(stringify!($private)),*];
        pub const ASSERTION_KINDS: &[&str] = &[$(stringify!($assertion)),*];

        #[derive(Debug, Clone, PartialEq, Deserialize)]
        #[serde(tag = "kind")]
        pub enum Body {
            $($public($public),)*
            $($private($private),)*
            $($assertion($assertion),)*
        }

        impl Serialize for Body {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                match self {
                    $(Self::$public(fields) => Node { kind: stringify!($public), fields }.serialize(s),)*
                    $(Self::$private(fields) => Node { kind: stringify!($private), fields }.serialize(s),)*
                    $(Self::$assertion(x) => x.serialize(s),)*
                }
            }
        }

        fn assertion_kind(map: &str) -> Option<&'static str> {
            match map {
                "nodes" => None,
                $($map => Some(stringify!($assertion)),)*
                _ => unreachable!(),
            }
        }

        impl Record {
            pub fn kind(&self) -> &'static str {
                match self.body {
                    $(Body::$public(_) => stringify!($public),)*
                    $(Body::$private(_) => stringify!($private),)*
                    $(Body::$assertion(_) => stringify!($assertion),)*
                }
            }

            pub fn map(&self) -> &'static str {
                match self.body {
                    $(Body::$assertion(_) => $map,)*
                    _ => "nodes",
                }
            }

            fn default_audience(&self) -> Audience {
                match self.body {
                    $(Body::$private(_) => Audience::$audience,)*
                    _ => Audience::Story,
                }
            }

            pub fn tags(&self) -> &[String] {
                match &self.body {
                    $(Body::$public(x) => &x.tags,)*
                    $(Body::$private(x) => &x.tags,)*
                    _ => &[],
                }
            }

            pub fn description(&self) -> &str {
                match &self.body {
                    $(Body::$public(x) => &x.description,)*
                    $(Body::$private(x) => &x.description,)*
                    _ => "",
                }
            }
        }
    };
}

// Node order is the order in rendered text.
record_kinds! {
    story: Char, Place, Object, Event, Thread, Fact, Group, Constraint, Want;
    author: Part => Telling, Voice => Telling, Image => Telling,
        Problem => Editorial, Scheme => Editorial, Parallel => Editorial,
        Expectation => Editorial;
    assertions: Edge => "edges", Delivery => "deliveries", Belief => "beliefs",
        Reader => "reader", Signal => "signals", Saying => "sayings", Play => "plays";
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

// The DSL normalizes IDs before deserialization. Derive the field names it needs
// from the same typed references that passage lookup follows.
macro_rules! record_refs {
    ($r:ident { $($common:literal => $field:expr),* }
     $($pattern:pat => { $($( [$prefix:literal] )? $name:literal => $ids:expr),* $(,)? }),* $(,)?) => {
        pub(crate) fn is_id_field(name: &str) -> bool {
            ["id", $($common,)* $($($name,)*)*].contains(&name)
        }

        impl Record {
            pub(crate) fn visit_refs<'a>(&'a self, mut visit: impl FnMut(&'static str, &'a str)) {
                let $r = self;
                $(if let Some(id) = $field { visit($common, id); })*
                match &self.body {
                    $($pattern => {
                        $(for id in $ids {
                            visit(concat!($($prefix,)? $name), id);
                        })*
                    })*
                }
            }
        }
    }
}

record_refs! {
    r { "frame_id" => &r.frame_id, "supersedes" => &r.supersedes }
    Body::Char(_) | Body::Object(_) | Body::Fact(_) | Body::Scheme(_) => {},
    Body::Place(p) => {"parent_place_id" => &p.parent_place_id},
    Body::Event(e) => {
        "location_id" => &e.location_id, "actors" => &e.actors,
        "participants" => &e.participants, "observers" => &e.observers,
        "kills" => &e.kills, "posthumous_actors" => &e.posthumous_actors,
        "mentions" => &e.mentions, "teller" => &e.teller, "ages" => e.ages.keys(),
    },
    Body::Thread(t) => {
        "parent_id" => &t.parent_id, "setup_event_id" => &t.setup_event_id,
        "payoff_event_id" => &t.payoff_event_id, "closed_by" => &t.closed_by,
        ["stakes."] "at_risk" => t.stakes.iter().flat_map(|s| &s.at_risk),
        ["stakes."] "for_char" => t.stakes.iter().flat_map(|s| &s.for_char),
    },
    Body::Group(g) => {"leader_id" => &g.leader_id, "home_place_id" => &g.home_place_id},
    Body::Constraint(c) => {"enforced_by" => &c.enforced_by},
    Body::Part(p) => {
        "parent_id" => &p.parent_id, "voice" => &p.voice,
        "seen_by" => &p.seen_by, "dominant" => &p.dominant,
    },
    Body::Voice(v) => {"char_id" => &v.char_id, "to" => &v.to},
    Body::Image(i) => {"parent_id" => &i.parent_id},
    Body::Problem(p) => {"on" => &p.on, "because_of" => &p.because_of},
    Body::Parallel(p) => {
        "sides" => p.pieces(), "sides" => p.sides.by_side().into_iter().flat_map(|m| m.keys()),
        "in" => &p.parent, "measure" => &p.measure, "through" => &p.through,
    },
    Body::Want(w) => {"owner" => [&w.owner], "for" => &w.for_who, "from" => &w.from},
    Body::Expectation(x) => {"target" => [&x.target], "because_of" => &x.because_of},
    Body::Play(p) => {"what" => [&p.what], "scheme" => [&p.scheme], "in" => &p.storyline},
    Body::Edge(e) => {
        "src" => [&e.src], "dst" => e.dst.iter(),
        ["props."] "waiver_ref" => e.props.get("waiver_ref").and_then(Value::as_str).into_iter(),
    },
    Body::Delivery(d) => {
        "recipient_id" => [&d.recipient_id], "event_id" => &d.event_id, "fact_id" => &d.fact_id,
    },
    Body::Belief(b) => {
        "holder" => [&b.holder], "target" => [&b.target],
        "source_event" => &b.source_event, "delivery_id" => &b.delivery_id,
    },
    Body::Reader(x) => {"target" => [&x.target]},
    Body::Signal(s) => {"target" => &s.target},
    Body::Saying(s) => {
        "speaker" => [&s.speaker], "target" => &s.target, "to" => &s.to,
        "event_id" => &s.event_id, "as" => &s.liken_as, "colored_by" => &s.colored_by,
    },
}

impl Record {
    pub fn is_node(&self) -> bool {
        self.map() == "nodes"
    }
    /// A node's name, text or summary. An expectation without `text` borrows its target's ID.
    pub fn label(&self) -> Option<&str> {
        Some(match &self.body {
            Body::Char(x) => &x.name,
            Body::Place(x) => &x.name,
            Body::Object(x) => &x.name,
            Body::Group(x) => &x.name,
            Body::Constraint(x) => &x.name,
            Body::Voice(x) => &x.name,
            Body::Image(x) => &x.name,
            Body::Event(x) => &x.summary,
            Body::Thread(x) => &x.summary,
            Body::Part(x) => &x.summary,
            Body::Fact(x) => &x.text,
            Body::Problem(x) => &x.text,
            Body::Scheme(x) => &x.name,
            Body::Parallel(x) => {
                if x.ground.is_empty() {
                    &self.id
                } else {
                    &x.ground
                }
            }
            Body::Want(x) => &x.text,
            Body::Expectation(x) => x.text.as_deref().unwrap_or(&x.target),
            _ => return None,
        })
    }
    pub fn aliases(&self) -> &[String] {
        match &self.body {
            Body::Char(x) => &x.aliases,
            Body::Place(x) => &x.aliases,
            Body::Object(x) => &x.aliases,
            Body::Group(x) => &x.aliases,
            _ => &[],
        }
    }
    pub fn event_page(&self) -> Option<i64> {
        match &self.body {
            Body::Event(e) => e.t_page,
            _ => None,
        }
    }
    /// Who may see this record. Every view, filter and validation rule derives privacy from here.
    pub fn audience(&self) -> Audience {
        match &self.body {
            Body::Play(_) => Audience::Editorial,
            Body::Edge(e)
                if matches!(
                    e.rel,
                    Rel::Rationalizes
                        | Rel::Needs
                        | Rel::Advances
                        | Rel::Grants
                        | Rel::Costs
                        | Rel::Ends
                        | Rel::Opposes
                ) || e.annotated() =>
            {
                Audience::Editorial
            }
            Body::Constraint(c) if c.layer == Layer::Style => Audience::Editorial,
            Body::Saying(s) if s.target.as_deref().is_some_and(|id| id.starts_with('^')) => {
                Audience::Editorial
            }
            Body::Edge(Edge {
                rel: Rel::Evokes, ..
            }) => Audience::Telling,
            Body::Saying(s) if s.how == Some(SayingHow::Hides) && s.words.trim().is_empty() => {
                Audience::Telling
            }
            _ => self.default_audience(),
        }
    }

    pub fn is_story(&self) -> bool {
        self.audience() == Audience::Story
    }

    pub fn is_editorial(&self) -> bool {
        self.audience() == Audience::Editorial
    }

    pub fn is_author_only(&self) -> bool {
        !self.is_story()
    }

    pub fn visibility(&self) -> Option<Visibility> {
        match self.body {
            Body::Fact(Fact { visibility, .. })
            | Body::Constraint(Constraint { visibility, .. })
            | Body::Thread(Thread { visibility, .. })
            | Body::Want(Want { visibility, .. }) => Some(visibility),
            _ => None,
        }
    }
    pub fn invariant(&self) -> bool {
        self.canon_status == Status::Committed
            && matches!(
                self.body,
                Body::Fact(Fact {
                    mutability: Mutability::Invariant,
                    ..
                })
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
            && !raw["kind"]
                .as_str()
                .is_some_and(|kind| NODE_KINDS.contains(&kind))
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
        let kind = assertion_kind(map);
        if let Some(k) = kind {
            if fields.insert("kind".into(), Value::from(k)).is_some() {
                return Err("Unexpected kind on assertion".into());
            }
        }
        let r = Record::deserialize(&value).map_err(|err| {
            // Serde drops field paths inside flattened, tagged bodies.
            // Reproduce the type error with just that field on bad input.
            let message = err.to_string();
            if message.starts_with("missing field") {
                return message;
            }
            let mut probe = serde_json::json!({"kind": value["kind"], "id": id});
            for (key, v) in value.as_object().unwrap() {
                if key == "kind" || key == "id" {
                    continue;
                }
                probe[key] = v.clone();
                if matches!(Record::deserialize(&probe), Err(other) if other.to_string() == message)
                {
                    return format!("{key}: {message}");
                }
                probe.as_object_mut().unwrap().remove(key);
            }
            message
        })?;
        if id != r.id
            || !valid_id(id, kind.is_some())
            || r.supersedes
                .as_ref()
                .is_some_and(|s| s.starts_with('^') != kind.is_some())
        {
            return Err(format!("Invalid {map} key or mismatched id: {}", r.id));
        }
        if r.true_in_story.is_some() && r.frame_id.is_none() {
            return Err("true_in_story requires a framed record (frame_id)".into());
        }
        let label = match &r.body {
            Body::Constraint(c) if c.statement.is_empty() => return Err("Empty statement".into()),
            Body::Edge(e) => {
                e.check()?;
                id
            }
            Body::Belief(b) if b.value.is_array() || b.value.is_object() => {
                return Err("Expected scalar belief value".into())
            }
            Body::Delivery(d) => &d.summary,
            Body::Signal(s) => &s.concept,
            Body::Scheme(s) => {
                s.check()?;
                &s.name
            }
            Body::Parallel(p) => {
                p.check()?;
                id
            }
            Body::Play(p) => &p.name,
            Body::Part(p) => &p.summary,
            Body::Saying(s) => {
                let (Some(target), Some(how)) = (&s.target, s.how) else {
                    return Err("Saying requires 'target' and 'how'".into());
                };
                if target.is_empty() {
                    return Err("Saying requires non-empty 'target'".into());
                }
                if how == SayingHow::Likens && s.liken_as.is_none() {
                    return Err("likens requires 'as'".into());
                }
                if how != SayingHow::Likens
                    && (s.liken_as.is_some() || s.form.is_some() || !s.ground.is_empty())
                {
                    return Err("as, form and ground are only for how='likens'".into());
                }
                id
            }
            _ if kind.is_none() => r.label().ok_or("Expected node kind")?,
            _ => id,
        };
        if label.is_empty() {
            return Err("Empty record label".into());
        }
        Ok(r)
    }
}
