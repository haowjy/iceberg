"""Strict Pydantic v2 core data models for Iceberg v0.7 (8 node kinds, ABI v5)."""

from __future__ import annotations

from collections.abc import Callable
from typing import Annotated, Any, Literal

from pydantic import BaseModel, ConfigDict, Field, ValidationInfo, field_validator, model_validator

from .ids import validate_any_id, validate_assertion_id, validate_node_id

STRICT_CONFIG = ConfigDict(strict=True, frozen=True, extra="forbid", allow_inf_nan=False)

ViewKind = Literal["W", "B", "D", "H", "R"]
CanonStatus = Literal["committed", "tentative", "hypothetical", "shelved", "rejected"]
# Why an ID is no longer part of any active graph.
HistoricalStatus = Literal["rejected", "shelved", "superseded"]
ContentRating = Literal["general", "teen", "mature", "explicit"]
Provenance = Literal["author_stated", "text_explicit", "model_inferred", "reader_assumed", "from_memory"]
VarianceKind = Literal["canonical", "perspectival"]
NodeKind = Literal["Char", "Place", "Object", "Event", "Thread", "Fact", "Group", "Constraint"]
Lifecycle = Literal["alive", "dead", "incapacitated", "absent", "unborn"]
ObjectCondition = Literal["intact", "damaged", "consumed", "lost"]
EventRole = Literal["turning_point", "texture"]
FactRole = Literal[
    "background",
    "clue",
    "red_herring",
    "secret",
    "alibi",
    "anomaly",
    "claim",
    "evidence",
    "hot_note",
    "tombstone",
]
# Who may know of a record: the characters recorded as knowing it, everyone, or only those told.
Visibility = Literal["local", "common", "secret"]
Mutability = Literal["invariant", "evolving", "conditional"]
StagingMode = Literal["diegetic", "flashback", "dream", "montage", "frame"]
CommitmentTier = Literal["promised", "ambient", "dropped"]
TrackKind = Literal["external", "internal", "relational", "thematic", "ritual"]
TruthMode = Literal["settled", "open_slot", "unknowable_by_design", "superposed"]
Attestation = Literal["attested", "disputed", "archival_silence", "invented", "deliberately_bent"]
TurnType = Literal["conflict", "juxtaposition", "revelation", "decision"]
ThreadStatus = Literal["planted", "open", "advanced", "resolved", "blocked", "refuted", "parked"]
AffectType = Literal["suspense", "curiosity", "surprise", "promise", "yearning", "anticipation", "comfort"]
ThreadMode = Literal["linear", "recurring", "ritual"]
EdgeRel = Literal[
    "located_at",
    "contains",
    "connected_to",
    "sightline_to",
    "sound_bleeds_to",
    "holds",
    "caused_by",
    "hinders",
    "enables",
    "foreshadows",
    "payoff_for",
    "depends_on",
    "simultaneous_with",
    "relates_to",
    "about",
    "disposed_by",
    "implies",
    "refutes",
    "bound_by",
    "violates",
    "member_of",
    "controls",
    "shaped_by",
    "rationalizes",
]
DoorState = Literal["open", "closed", "locked"]
DeliveryChannel = Literal[
    "visual_action",
    "audible_speech",
    "private_speech",
    "sensory_clue",
    "initial_fact",
    "system_notice",
]
EpistemicState = Literal[
    "knows_true",
    "believes_false",
    "suspects",
    "unaware",
    "uncertain",
    "misremembers",
]
AcquisitionKind = Literal["observed", "told_by", "inferred", "assumed", "lied_to", "initial"]
BeliefModality = Literal["factual", "lens"]
ExposureKind = Literal["withheld", "buried", "prominent", "flagged"]
ReliabilityKind = Literal["reliable", "misreport", "underreport", "ambiguous"]
Severity = Literal["error", "warning"]

PROVENANCE_RANK: dict[str, int] = {
    "author_stated": 5,
    "text_explicit": 4,
    "model_inferred": 3,
    "reader_assumed": 2,
    "from_memory": 1,
}
CONTENT_RATING_RANK: dict[str, int] = {"general": 0, "teen": 1, "mature": 2, "explicit": 3}
# Provenances that can promote a `from_memory` record to canon.
GROUNDED_PROVENANCE: frozenset[str] = frozenset({"author_stated", "text_explicit"})

VALID_DOOR_STATES: frozenset[str] = frozenset({"open", "closed", "locked"})

OPEN_THREAD_STATUSES: frozenset[str] = frozenset({"planted", "open", "advanced", "blocked"})
REOPENABLE_THREAD_STATUSES: frozenset[str] = frozenset({"blocked", "refuted"})


def _opt_node_id(v: str | None) -> str | None:
    return None if v is None else validate_node_id(v)


class _StrictModel(BaseModel):
    model_config = STRICT_CONFIG


class SourceSpan(_StrictModel):
    """Dual-anchored source text span supporting flat-file code-point offsets and Flow LoroText blocks."""

    doc_id: str = Field(min_length=1)
    block_id: str | None = None
    start: int | None = None
    end: int | None = None
    cursor_start: str | None = None
    cursor_end: str | None = None
    quote: str | None = None
    sha256: str | None = None
    uri: str | None = None

    @model_validator(mode="after")
    def _check_anchor_pairs(self) -> SourceSpan:
        if (self.start is None) != (self.end is None):
            raise ValueError("SourceSpan start and end must both be set or both be None")
        if self.start is not None and self.end is not None and not (0 <= self.start < self.end):
            raise ValueError(f"SourceSpan requires 0 <= start < end, got ({self.start}, {self.end})")
        if (self.cursor_start is None) != (self.cursor_end is None):
            raise ValueError("SourceSpan cursor_start and cursor_end must both be set or both be None")
        if self.cursor_start is not None and self.cursor_end is not None:
            if not self.cursor_start or not self.cursor_end:
                raise ValueError("SourceSpan cursor_start and cursor_end must be non-empty when set")
        return self


class CommitContext(_StrictModel):
    """Caller-supplied trust boundary for mutations; never embedded in model-emitted batches."""

    branch_id: str = Field(default="main", min_length=1)
    max_provenance: Provenance = "model_inferred"
    allow_trust_override: bool = False
    allow_formal_spec_write: bool = False
    allow_anachrony_exemption: bool = False
    expected_frontier: str | None = None
    now_iso: str | None = None


class QueryContext(_StrictModel):
    """Unified snapshot, temporal, and view filter for all reads, slices, and traversals."""

    branch_id: str = Field(default="main", min_length=1)
    as_of_frontier: str | None = None
    as_of_story: int | None = None
    as_of_page: int | None = None
    include_tentative: bool = False
    include_hypothetical: bool = False
    include_superseded: bool = False
    include_rejected: bool = False
    include_shelved: bool = False
    include_undated_reveals: bool = False
    max_content_rating: ContentRating | None = Field(
        default=None,
        description="Records rated above this keep their structure and lose their prose.",
    )


class _RecordBase(_StrictModel):
    frame_id: str | None = None
    canon_status: CanonStatus = "committed"
    disposition_reason: str = Field(
        default="", description="Why this record was shelved, rejected or superseded."
    )
    scaffolding: bool = Field(
        default=False, description="A temporary structure to be dismantled before the final draft."
    )
    content_rating: ContentRating = "general"
    provenance: Provenance = "model_inferred"
    variance: VarianceKind = "canonical"
    attestation: Attestation | None = None
    valid_from_story: int | None = None
    valid_until_story: int | None = None
    valid_from_page: int | None = None
    valid_until_page: int | None = None
    supersedes: str | None = None
    spans: tuple[SourceSpan, ...] = ()
    meta: dict[str, Any] = Field(default_factory=dict)

    @property
    def view(self) -> ViewKind:
        if self.canon_status == "hypothetical":
            return "H"
        if isinstance(self, (DeliveryRecord, BeliefAssertion)):
            return "B"
        if isinstance(self, ReaderAssertion):
            return "R"
        if isinstance(self, (Thread, SignalAssertion)):
            return "D"
        return "W"

    @field_validator("frame_id")
    @classmethod
    def _check_frame(cls, v: str | None) -> str | None:
        return _opt_node_id(v)

    @model_validator(mode="after")
    def _check_from_memory(self) -> _RecordBase:
        if self.provenance == "from_memory" and self.canon_status == "committed":
            raise ValueError(
                "from_memory records are unverified and cannot be committed; "
                "use canon_status tentative, hypothetical, shelved or rejected"
            )
        return self


class _NodeBase(_RecordBase):
    id: str
    description: str = ""
    tags: tuple[str, ...] = ()

    @field_validator("id")
    @classmethod
    def _check_id(cls, v: str) -> str:
        return validate_node_id(v)

    @field_validator("supersedes")
    @classmethod
    def _check_supersedes(cls, v: str | None) -> str | None:
        return _opt_node_id(v)


class Char(_NodeBase):
    kind: Literal["Char"] = "Char"
    name: str = Field(min_length=1)
    public_name: str = Field(
        default="", description="What character and reader views call them, in place of `name` and `aliases`."
    )
    aliases: tuple[str, ...] = ()
    lang: str = "en"
    lifecycle: Lifecycle = "alive"
    skills_and_limits: tuple[str, ...] = ()
    wants: tuple[str, ...] = ()
    boundaries: tuple[str, ...] = ()
    voice_notes: tuple[str, ...] = ()
    motive: str = ""
    wound: str = ""
    social_role: str = Field(default="", description="Author only; `public_role` is what others see.")
    public_role: str = ""
    blind_spots: tuple[str, ...] = ()
    external_id: str | None = None


class Place(_NodeBase):
    kind: Literal["Place"] = "Place"
    name: str = Field(min_length=1)
    aliases: tuple[str, ...] = ()
    lang: str = "en"
    parent_place_id: str | None = None
    external_id: str | None = None

    @field_validator("parent_place_id")
    @classmethod
    def _check_parent_place(cls, v: str | None) -> str | None:
        return _opt_node_id(v)


class Object(_NodeBase):
    kind: Literal["Object"] = "Object"
    name: str = Field(min_length=1)
    aliases: tuple[str, ...] = ()
    lang: str = "en"
    unique: bool = False
    concealed: bool = False
    condition: ObjectCondition = "intact"
    quantity: int | None = None
    external_id: str | None = None


class Event(_NodeBase):
    kind: Literal["Event"] = "Event"
    summary: str = Field(min_length=1)
    t_story: int | None = None
    t_page: int | None = None
    location_id: str | None = None
    role: EventRole = "turning_point"
    track: TrackKind | None = None
    turn_type: TurnType | None = None
    actors: tuple[str, ...] = ()
    participants: tuple[str, ...] = ()
    observers: tuple[str, ...] = ()
    kills: tuple[str, ...] = ()
    posthumous_actors: tuple[str, ...] = ()
    mentions: tuple[str, ...] = Field(
        default=(),
        description="Node IDs discussed or remembered here without being present.",
    )
    staging_pos: int | None = Field(
        default=None, description="Position on the staging axis, apart from t_story and t_page."
    )
    staging_mode: StagingMode = Field(
        default="diegetic",
        description="In a dream nobody acts, dies or witnesses; record a delivery to whoever dreamed it. "
        "In a frame nobody acts or dies.",
    )
    referenced_event_id: str | None = None
    temporal_rel: str | None = None
    duration_mode: str | None = None
    external_id: str | None = None

    @field_validator("location_id", "referenced_event_id")
    @classmethod
    def _check_opt_node_ref(cls, v: str | None) -> str | None:
        return _opt_node_id(v)

    @field_validator("actors", "participants", "observers", "kills", "posthumous_actors", "mentions")
    @classmethod
    def _check_node_ref_tuple(cls, v: tuple[str, ...]) -> tuple[str, ...]:
        return tuple(validate_node_id(x) for x in v)


class ThreadStakes(_StrictModel):
    at_risk: tuple[str, ...] = Field(
        default=(),
        description="Existing node or assertion IDs at risk (e.g. ['c:hero', '^rel1']), NOT prose descriptions.",
    )
    for_char: tuple[str, ...] = Field(
        default=(),
        description="Existing Char node IDs whose stakes these are (e.g. ['c:hero']).",
    )
    cost_if_fail: str = Field(default="", description="Plain-text consequence if the thread fails.")
    gain_if_succeed: str = Field(default="", description="Plain-text reward or outcome if the thread succeeds.")

    @field_validator("at_risk")
    @classmethod
    def _check_risk(cls, v: tuple[str, ...]) -> tuple[str, ...]:
        return tuple(validate_any_id(x) for x in v)

    @field_validator("for_char")
    @classmethod
    def _check_chars(cls, v: tuple[str, ...]) -> tuple[str, ...]:
        return tuple(validate_node_id(x) for x in v)


class Thread(_NodeBase):
    kind: Literal["Thread"] = "Thread"
    summary: str = Field(min_length=1)
    status: ThreadStatus = "open"
    affect_type: AffectType | None = None
    mode: ThreadMode = "linear"
    truth_mode: TruthMode = "settled"
    track: TrackKind | None = None
    parent_id: str | None = None
    setup_event_id: str | None = None
    payoff_event_id: str | None = None
    deadline: int | None = None
    projected_outcome: str = ""
    visible_sign: str = ""
    visibility: Visibility = "local"
    closed_by: tuple[str, ...] = ()
    closure_note: str = ""
    stakes: ThreadStakes | None = None
    commitment: CommitmentTier = Field(
        default="ambient",
        description="promised: owed a payoff; ambient: loose detail; dropped: on the page as pure flavor.",
    )
    target_payoff_page: int | None = None
    last_touched_page: int | None = None
    needs_plant_before_page: int | None = Field(
        default=None, description="A payoff found late needs its setup planted before this page."
    )

    @field_validator("parent_id", "setup_event_id", "payoff_event_id")
    @classmethod
    def _check_node_ref(cls, v: str | None) -> str | None:
        return _opt_node_id(v)

    @field_validator("closed_by")
    @classmethod
    def _check_closed_by(cls, v: tuple[str, ...]) -> tuple[str, ...]:
        return tuple(validate_node_id(x) for x in v)


class Fact(_NodeBase):
    kind: Literal["Fact"] = "Fact"
    text: str = Field(min_length=1)
    visibility: Visibility = "local"
    truth_mode: TruthMode = "settled"
    observable_sign: str = ""
    role: FactRole | None = None
    mutability: Mutability = "evolving"
    decay_after_story: int | None = Field(
        default=None,
        ge=0,
        description="Story time after valid_from_story at which an evolving fact is due for a check.",
    )


class Group(_NodeBase):
    kind: Literal["Group"] = "Group"
    name: str = Field(min_length=1)
    aliases: tuple[str, ...] = ()
    lang: str = "en"
    group_kind: str = ""
    public_face: str = ""
    impulse: str = ""
    leader_id: str | None = None
    home_place_id: str | None = None
    dissolved: bool = False

    @field_validator("leader_id", "home_place_id")
    @classmethod
    def _check_node_ref(cls, v: str | None) -> str | None:
        return _opt_node_id(v)


class FormalRuleSpec(_StrictModel):
    """Author-confirmed formalization of a Constraint.

    Read from Line-DSL files, but never emitted by `render_record`, the extractor schema or the Rust payload.
    """

    template_id: str = Field(min_length=1)
    template_version: str = Field(min_length=1)
    slot_bindings: dict[str, str | int | list[str]]
    confirmed_dep_hashes: dict[str, str]
    confirmed_rule_sha256: str
    plain_english_gloss: str
    state: Literal["proposed", "active", "suspended"]
    proposed_by: Literal["author", "llm_extractor"]
    confirmed_at_frontier: str | None = None

    @model_validator(mode="after")
    def _check_confirmed(self) -> FormalRuleSpec:
        if self.state == "active" and self.confirmed_at_frontier is None:
            raise ValueError("An active formal_spec requires confirmed_at_frontier")
        return self


class Constraint(_NodeBase):
    kind: Literal["Constraint"] = "Constraint"
    name: str = Field(min_length=1)
    layer: Literal["diegetic", "norm", "contract"] = "diegetic"
    rigor: Literal["hard", "soft", "opaque"] = "hard"
    statement: str = Field(min_length=1)
    cost_or_consequence: str = ""
    enforced_by: str | None = None
    observable_sign: str = ""
    exception_or_dissent: str = ""
    forbids_tags: tuple[str, ...] = ()
    locked_hashes: dict[str, str] = Field(default_factory=dict)
    formal_spec: FormalRuleSpec | None = None

    @field_validator("enforced_by")
    @classmethod
    def _check_enforcer(cls, v: str | None) -> str | None:
        return _opt_node_id(v)


Node = Annotated[
    Char | Place | Object | Event | Thread | Fact | Group | Constraint,
    Field(discriminator="kind"),
]
NODE_TYPES = (Char, Place, Object, Event, Thread, Fact, Group, Constraint)


class _AssertionBase(_RecordBase):
    id: str = Field(
        pattern=r"^\^.+",
        description="Assertion or delivery ID; MUST start with '^' (e.g. '^e1', '^d1', '^b1', '^r1', '^s1').",
    )

    @field_validator("id")
    @classmethod
    def _check_id(cls, v: str) -> str:
        return validate_assertion_id(v)

    @field_validator("supersedes")
    @classmethod
    def _check_supersedes(cls, v: str | None) -> str | None:
        return None if v is None else validate_assertion_id(v)


def _one_of(*values: str) -> tuple[Callable[[Any], bool], str]:
    return (lambda v: isinstance(v, str) and v in values), f"one of {sorted(values)}"


_BOOL: tuple[Callable[[Any], bool], str] = (lambda v: isinstance(v, bool)), "a bool"
_STR: tuple[Callable[[Any], bool], str] = (lambda v: isinstance(v, str)), "a string"
_NODE_ID: tuple[Callable[[Any], bool], str] = (lambda v: isinstance(v, str)), "a node ID"
_SCALE: tuple[Callable[[Any], bool], str] = (
    lambda v: type(v) is int and -2 <= v <= 2
), "an integer in [-2, 2]"

# Known props per relation; a key not listed here is accepted unchecked.
_EDGE_PROPS: dict[str, dict[str, tuple[Callable[[Any], bool], str]]] = {
    "connected_to": {
        "door": _one_of(*VALID_DOOR_STATES),
        "travel_time": ((lambda v: type(v) is int and v >= 0), "an integer >= 0"),
        "distance_band": _one_of("adjacent", "local", "regional", "distant"),
    },
    "caused_by": {"anachrony": _BOOL},
    "enables": {"anachrony": _BOOL},
    "depends_on": {"anachrony": _BOOL},
    "foreshadows": {"anachrony": _BOOL},
    "payoff_for": {"anachrony": _BOOL},
    "simultaneous_with": {"anachrony": _BOOL},
    "hinders": {"severity": _one_of("partial", "full")},
    "relates_to": {
        **dict.fromkeys(("trust", "power", "warmth", "intimacy", "friction"), _SCALE),
        "public": _BOOL,
        "status_label": _STR,
        "frame": _STR,
    },
    "bound_by": {"exempt": _BOOL},
    "violates": {
        "detected": _BOOL,
        "cost_paid": _BOOL,
        "public": _BOOL,
        "waiver_ref": _NODE_ID,
        "waiver_scope": _STR,
        "cost_note": _STR,
    },
    "member_of": {"role": _STR, "covert": _BOOL},
    "controls": {"exclusive": _BOOL},
    "disposed_by": {"decision": _one_of("adopt", "reject"), "reason": _STR},
}


# Free text among the known props; everything else known is an enum, a number, a flag or an ID.
EDGE_PROSE_PROPS: frozenset[str] = frozenset(
    key for props in _EDGE_PROPS.values() for key, spec in props.items() if spec is _STR
)


def known_edge_props(rel: str) -> frozenset[str]:
    """The props a view may pass on. `anachrony` exempts an edge of any relation."""
    return frozenset(_EDGE_PROPS.get(rel, ())) | {"anachrony"}


class EdgeAssertion(_AssertionBase):
    src: str
    rel: EdgeRel
    dst: str
    props: dict[str, Any] = Field(default_factory=dict)

    @field_validator("src", "dst")
    @classmethod
    def _check_endpoint(cls, v: str) -> str:
        return validate_any_id(v)

    @field_validator("props")
    @classmethod
    def _normalize_waiver(cls, v: dict[str, Any], info: ValidationInfo) -> dict[str, Any]:
        if info.data.get("rel") == "violates" and isinstance(v.get("waiver_ref"), str):
            return {**v, "waiver_ref": validate_node_id(v["waiver_ref"])}
        return v

    @model_validator(mode="after")
    def _check_props(self) -> EdgeAssertion:
        for key, (accepts, expected) in _EDGE_PROPS.get(self.rel, {}).items():
            if key in self.props and not accepts(self.props[key]):
                raise ValueError(f"{self.rel}.{key} must be {expected}, got {self.props[key]!r}")
        return self


class DeliveryRecord(_AssertionBase):
    recipient_id: str
    event_id: str | None = None
    fact_id: str | None = None
    channel: DeliveryChannel
    summary: str = Field(min_length=1)
    speech: str | None = None
    t_story: int | None = None
    seq: int = 0
    addressed_to: tuple[str, ...] = ()

    @field_validator("recipient_id")
    @classmethod
    def _check_recipient(cls, v: str) -> str:
        return validate_node_id(v)

    @field_validator("event_id", "fact_id")
    @classmethod
    def _check_opt_node(cls, v: str | None) -> str | None:
        return _opt_node_id(v)

    @field_validator("addressed_to")
    @classmethod
    def _check_addressed(cls, v: tuple[str, ...]) -> tuple[str, ...]:
        return tuple(validate_node_id(x) for x in v)


class BeliefAssertion(_AssertionBase):
    holder: str
    target: str
    epistemic_state: EpistemicState
    value: str | bool | int | float | None = None
    acquisition: AcquisitionKind
    modality: BeliefModality = "factual"
    origin_event_id: str | None = Field(
        default=None,
        description="Archival origin event only; does not authorize POV visibility.",
    )
    source_event: str | None = Field(
        default=None,
        description="Event that authorizes R6 observation and POV visibility.",
    )
    delivery_id: str | None = None

    @field_validator("holder")
    @classmethod
    def _check_holder(cls, v: str) -> str:
        return validate_node_id(v)

    @field_validator("target")
    @classmethod
    def _check_target(cls, v: str) -> str:
        return validate_any_id(v)

    @field_validator("source_event", "origin_event_id")
    @classmethod
    def _check_source_event(cls, v: str | None) -> str | None:
        return _opt_node_id(v)

    @field_validator("delivery_id")
    @classmethod
    def _check_delivery(cls, v: str | None) -> str | None:
        return None if v is None else validate_assertion_id(v)


class ReaderAssertion(_AssertionBase):
    target: str
    revealed_at_page: int | None = None
    reliability: ReliabilityKind = "reliable"
    exposure: ExposureKind = "prominent"
    framing: str = ""
    omitted_by_narrator: bool = False
    narrator_id: str | None = None

    @field_validator("narrator_id")
    @classmethod
    def _check_narrator(cls, v: str | None) -> str | None:
        return _opt_node_id(v)

    @field_validator("target")
    @classmethod
    def _check_target(cls, v: str) -> str:
        return validate_any_id(v)


class SignalAssertion(_AssertionBase):
    concept: str = Field(min_length=1)
    target: str | None = None
    t_page: int | None = None
    t_story: int | None = None
    value: float
    phase: float | None = Field(default=None, ge=0.0, lt=1.0)
    phase_label: str = ""
    cycle: int | None = Field(default=None, ge=0)
    note: str = ""
    secret: bool = False

    @field_validator("target")
    @classmethod
    def _check_target(cls, v: str | None) -> str | None:
        return None if v is None else validate_any_id(v)


Record = Node | EdgeAssertion | DeliveryRecord | BeliefAssertion | ReaderAssertion | SignalAssertion


class Diagnostic(_StrictModel):
    rule_id: str = Field(min_length=1)
    code: str = Field(min_length=1, description="Permanent slug for this way of breaking the rule.")
    severity: Severity
    subject_id: str
    op_index: int | None = None
    field: str | None = None
    actual_kind: str | None = None
    expected_kinds: tuple[str, ...] = ()
    witness_ids: tuple[str, ...] = ()
    message: str
    advice: str | None = Field(
        default=None, description="One imperative clause naming the records and fields to change."
    )


class SourceLocation(_StrictModel):
    file: str
    line: int


class ReviewedAtDirective(SourceLocation):
    """`@reviewed-at`: the paragraphs and records a chapter's notes were last checked against."""

    page: int | None = None
    records: str | None = None
    paragraphs: tuple[tuple[str, str], ...] = ()


class AllowDirective(SourceLocation):
    """`@allow`: accepts one warning on `target` until it or a record in `refs` changes."""

    code: str
    target: str
    refs: tuple[str, ...] = ()
    hash: str
    by: Literal["author", "agent"]
    reason: str


class ParseDiagnostic(SourceLocation):
    rule_id: str
    code: str
    message: str
    advice: str


class DSLParseResult(_StrictModel):
    """Line-DSL files read as one knowledge base. `maps` is not yet checked against the models."""

    maps: dict[str, dict[str, str]]
    locations: dict[str, SourceLocation]
    stamps: tuple[ReviewedAtDirective, ...] = ()
    allows: tuple[AllowDirective, ...] = ()
    errors: tuple[ParseDiagnostic, ...] = ()


class AllowedDiagnostic(_StrictModel):
    diagnostic: Diagnostic
    allow: AllowDirective


class AllowResult(_StrictModel):
    active: tuple[Diagnostic, ...] = ()
    suppressed: tuple[AllowedDiagnostic, ...] = ()
    refused: tuple[AllowedDiagnostic, ...] = ()


class ValidationResult(_StrictModel):
    abi_version: int = 5
    diagnostics: tuple[Diagnostic, ...] = ()

    @property
    def ok(self) -> bool:
        return not any(d.severity == "error" for d in self.diagnostics)

    @property
    def errors(self) -> tuple[Diagnostic, ...]:
        return tuple(d for d in self.diagnostics if d.severity == "error")

    @property
    def warnings(self) -> tuple[Diagnostic, ...]:
        return tuple(d for d in self.diagnostics if d.severity == "warning")


class TransactionValidationResult(_StrictModel):
    ok: bool
    new_errors: tuple[Diagnostic, ...] = ()
    pre_existing_errors: tuple[Diagnostic, ...] = ()
    warnings: tuple[Diagnostic, ...] = ()
    all_diagnostics: tuple[Diagnostic, ...] = ()


class MergeConflict(_StrictModel):
    kind: Literal["key_conflict", "lineage_conflict"]
    map_name: str
    record_id: str
    target_json: str | None = None
    branch_json: str | None = None
    base_json: str | None = None
    witness_ids: tuple[str, ...] = ()
    message: str


class MergePlanResult(_StrictModel):
    ok: bool
    merged_maps: dict[str, dict[str, str]]
    conflicts: tuple[MergeConflict, ...] = ()
    validation: TransactionValidationResult


class Snapshot(_StrictModel):
    """Materialized point-in-time read projection of an Iceberg branch."""

    branch_id: str
    frontier: str = ""
    nodes: dict[str, Node] = Field(default_factory=dict)
    edges: dict[str, EdgeAssertion] = Field(default_factory=dict)
    deliveries: dict[str, DeliveryRecord] = Field(default_factory=dict)
    beliefs: dict[str, BeliefAssertion] = Field(default_factory=dict)
    reader_assertions: dict[str, ReaderAssertion] = Field(default_factory=dict)
    signals: dict[str, SignalAssertion] = Field(default_factory=dict)

    @property
    def records(self) -> dict[str, Record]:
        return {
            **self.nodes,
            **self.edges,
            **self.deliveries,
            **self.beliefs,
            **self.reader_assertions,
            **self.signals,
        }


class ValidationSnapshot(Snapshot):
    """Validator input: active and historical records, plus why each inactive ID left canon.

    `historical_status` also covers IDs whose records are absent from the maps, so
    `closed_by` references resolve the same way at commit time and after a reload.
    """

    historical_status: dict[str, HistoricalStatus] = Field(default_factory=dict)
