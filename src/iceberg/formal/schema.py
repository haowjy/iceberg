"""Typed contract for formal checks: the action language, domain packs, scenarios and results.

One `ActionSchema` drives both the runtime (`executor.py`) and the solver (`asp_compiler.py`).
A domain pack declares every fluent, derived predicate and action it uses, and is checked when
it is built, so neither backend has to handle an unknown name. Nothing here imports a solver.
"""

from __future__ import annotations

import re
from collections.abc import Mapping
from dataclasses import dataclass, field, replace
from typing import Annotated, Any, Literal

from pydantic import Field, field_validator, model_validator

from ..projection_types import GroundedSpanDTO, ProjectionKey
from ..schema import _StrictModel

NodeParamKind = Literal["Char", "Place", "Object", "Group", "Fact", "Thread"]
ParamKind = Literal["Char", "Place", "Object", "Group", "Fact", "Thread", "Enum", "Bool"]
Channel = Literal["private_speech", "visual_action", "audible_speech", "sensory_clue"]
CheckKind = Literal[
    "exploit_hunt", "reachability", "culprit_uniqueness", "chekhov_closure", "arithmetic_consistency"
]
# Highest first: a recipient matched by several rules gets only the first of these.
CHANNEL_PRECEDENCE: tuple[Channel, ...] = ("private_speech", "visual_action", "audible_speech", "sensory_clue")
BOOL_VALUES = ("true", "false")
MAX_NODES_PER_SCOPE = 40

_NAME_RE = re.compile(r"[a-z][a-z0-9_]*")
_KEY_RE = re.compile(r"([a-z][a-z0-9_]*)\(([^()]*)\)")

FluentKey = tuple[str, ...]


def canon_pair(p1: str, p2: str) -> tuple[str, str]:
    return (p1, p2) if p1 <= p2 else (p2, p1)


def format_key(key: FluentKey) -> str:
    return f"{key[0]}({','.join(key[1:])})"


def parse_key(text: str) -> FluentKey:
    match = _KEY_RE.fullmatch(text)
    if match is None:
        raise ValueError(f"Invalid fluent key {text!r}; expected name(arg,...)")
    return (match[1], *(match[2].split(",") if match[2] else ()))


# ---------------------------------------------------------------------------
# Action language
# ---------------------------------------------------------------------------


class Lit(_StrictModel):
    """A constant. A bare string in the same position names a variable."""

    value: str


Term = str | Lit


class AttrRef(_StrictModel):
    """The value of a non-boolean fluent, e.g. the state of `door(origin, dest)`."""

    attr: str
    args: tuple[Term, ...]


class ActionParam(_StrictModel):
    name: str
    kind: ParamKind
    cardinality: Literal["scalar", "bounded_set"] = "scalar"
    min_set_size: int = Field(default=1, ge=0)
    max_set_size: int = Field(default=8, ge=1)
    enum_values: tuple[str, ...] = ()

    @model_validator(mode="after")
    def _check_shape(self) -> ActionParam:
        if (self.kind == "Enum") != bool(self.enum_values):
            raise ValueError(f"enum_values is required iff kind is Enum ({self.name})")
        if self.min_set_size > self.max_set_size:
            raise ValueError(f"min_set_size exceeds max_set_size ({self.name})")
        return self


class AtomPred(_StrictModel):
    """A true boolean fluent, a derived predicate, or `rel(subject, value)` for a valued fluent."""

    op: Literal["atom"] = "atom"
    pred: str
    args: tuple[Term, ...]


class EqPred(_StrictModel):
    op: Literal["eq"] = "eq"
    left: AttrRef | Term
    right: Term


class InSetPred(_StrictModel):
    """The attribute is one of `values`; `None` stands for "has no value"."""

    op: Literal["in_set"] = "in_set"
    attr: AttrRef
    values: tuple[str | None, ...] = Field(min_length=1)


class MemberOfParam(_StrictModel):
    op: Literal["member_of"] = "member_of"
    var: Term
    param: str


class ForAllInParam(_StrictModel):
    op: Literal["for_all"] = "for_all"
    var: str
    param: str
    body: PredExpr


class NotPred(_StrictModel):
    op: Literal["not"] = "not"
    body: PredExpr


class AndPred(_StrictModel):
    op: Literal["and"] = "and"
    parts: tuple[PredExpr, ...] = Field(min_length=1)


class OrPred(_StrictModel):
    op: Literal["or"] = "or"
    parts: tuple[PredExpr, ...] = Field(min_length=1)


PredExpr = Annotated[
    AtomPred | EqPred | InSetPred | MemberOfParam | ForAllInParam | NotPred | AndPred | OrPred,
    Field(discriminator="op"),
]


class SetCanonicalEdgeAttr(_StrictModel):
    """Write an attribute both endpoints share, stored once under `canon_pair(p1, p2)`."""

    op: Literal["set_edge_attr"] = "set_edge_attr"
    attr: str
    p1: Term
    p2: Term
    value: Term


class MoveRelEffect(_StrictModel):
    """Point `rel(src)` at `new_dst`; with `old_dst` set, only if it points there now."""

    op: Literal["move_rel"] = "move_rel"
    rel: str
    src: Term
    old_dst: Term | None = None
    new_dst: Term


class SetNodeAttrEffect(_StrictModel):
    op: Literal["set_node_attr"] = "set_node_attr"
    attr: str
    node: Term
    value: Term


class SetMembershipEffect(_StrictModel):
    """Add or remove `member` in the set-valued fluent `rel(owner)`."""

    op: Literal["set_membership"] = "set_membership"
    rel: str
    owner: Term
    member: Term
    present: bool = True


class SetCustomFluent(_StrictModel):
    """Set a fluent of any arity; `value=None` clears it."""

    op: Literal["set_custom"] = "set_custom"
    fluent: str
    args: tuple[Term, ...]
    value: Term | None


class EmitSidecarTag(_StrictModel):
    """Record that this step carries `tag(args)`, for rules that watch the timeline."""

    op: Literal["emit_tag"] = "emit_tag"
    tag: str
    args: tuple[Term, ...] = ()


class ForEachEffect(_StrictModel):
    op: Literal["for_each"] = "for_each"
    var: str
    kind: NodeParamKind
    guard: PredExpr
    effect: EffectOp


EffectOp = Annotated[
    SetCanonicalEdgeAttr
    | MoveRelEffect
    | SetNodeAttrEffect
    | SetMembershipEffect
    | SetCustomFluent
    | ForEachEffect
    | EmitSidecarTag,
    Field(discriminator="op"),
]


class ObservationRule(_StrictModel):
    """Who perceives an action, judged on the state it leaves behind."""

    channel: Channel
    recipient_var: str = "recipient"
    guard: PredExpr


class ActionSchema(_StrictModel):
    """One verb. Preconditions and effect guards read the state before it, visibility the state after.

    A param named `actor` is the character performing it, who always perceives it.
    """

    schema_id: str
    domain_pack: str
    params: tuple[ActionParam, ...]
    preconditions: tuple[PredExpr, ...]
    effects: tuple[EffectOp, ...] = ()
    visibility_rules: tuple[ObservationRule, ...] = ()
    plain_english_template: str

    @property
    def has_actor(self) -> bool:
        return any(p.name == "actor" for p in self.params)


for _model in (ForAllInParam, NotPred, AndPred, OrPred, ForEachEffect, ObservationRule, ActionSchema):
    _model.model_rebuild()


def effect_write(effect: Any) -> tuple[str, tuple[Term, ...], Term | None]:
    """Reduce any state-writing effect to `(fluent, args, value)`."""
    if isinstance(effect, SetCanonicalEdgeAttr):
        return effect.attr, (effect.p1, effect.p2), effect.value
    if isinstance(effect, MoveRelEffect):
        return effect.rel, (effect.src,), effect.new_dst
    if isinstance(effect, SetNodeAttrEffect):
        return effect.attr, (effect.node,), effect.value
    if isinstance(effect, SetMembershipEffect):
        return effect.rel, (effect.owner, effect.member), Lit(value="true" if effect.present else "false")
    if isinstance(effect, SetCustomFluent):
        return effect.fluent, effect.args, effect.value
    raise TypeError(f"{type(effect).__name__} writes no fluent")


# ---------------------------------------------------------------------------
# Domain packs
# ---------------------------------------------------------------------------


class FluentDecl(_StrictModel):
    """One state variable per argument tuple.

    `value` is "bool", a node kind, or a tuple of allowed constants. A boolean fluent that was
    never set is false; any other has no value. `symmetric` sorts the last two arguments.
    """

    name: str
    args: tuple[NodeParamKind, ...]
    value: Literal["bool"] | NodeParamKind | tuple[str, ...] = "bool"
    symmetric: bool = False
    total: bool = False

    def key(self, args: tuple[str, ...]) -> FluentKey:
        if self.symmetric:
            args = (*args[:-2], *canon_pair(*args[-2:]))
        return (self.name, *args)


class DerivedPred(_StrictModel):
    """A named condition; it holds when some choice of `exists` makes `body` true."""

    name: str
    params: tuple[tuple[str, NodeParamKind], ...]
    exists: tuple[tuple[str, NodeParamKind], ...] = ()
    body: PredExpr


class DomainPack(_StrictModel):
    pack_id: str
    version: str
    fluents: tuple[FluentDecl, ...]
    derived: tuple[DerivedPred, ...] = ()
    actions: tuple[ActionSchema, ...]

    def action(self, schema_id: str) -> ActionSchema:
        for a in self.actions:
            if a.schema_id == schema_id:
                return a
        raise KeyError(f"Domain pack {self.pack_id!r} has no action {schema_id!r}")

    def fluent(self, name: str) -> FluentDecl | None:
        return next((f for f in self.fluents if f.name == name), None)

    def derived_pred(self, name: str) -> DerivedPred | None:
        return next((d for d in self.derived if d.name == name), None)

    def fluent_value(self, fluents: Mapping[FluentKey, str], key: FluentKey) -> str | None:
        """Current value of `key` in `fluents`: an unset boolean fluent defaults to `'false'`."""
        val = fluents.get(key)
        if val is None and (decl := self.fluent(key[0])) is not None and decl.value == "bool":
            return "false"
        return val

    @model_validator(mode="after")
    def _check_closed(self) -> DomainPack:
        """Reject any name, arity or constant the pack does not declare."""
        names = [f.name for f in self.fluents] + [d.name for d in self.derived]
        ids = [a.schema_id for a in self.actions]
        if len(set(names)) != len(names) or len(set(ids)) != len(ids):
            raise ValueError(f"Duplicate name in domain pack {self.pack_id!r}")
        checker = _PackChecker({f.name: f for f in self.fluents})
        for d in self.derived:
            # Registering each one after its check also rules out recursion.
            checker.expr(d.body, dict((*d.params, *d.exists)), {})
            checker.derived[d.name] = len(d.params)
        for a in self.actions:
            if a.domain_pack != self.pack_id:
                raise ValueError(f"{a.schema_id} belongs to pack {a.domain_pack!r}, not {self.pack_id!r}")
            scalars = {p.name: p.kind for p in a.params if p.cardinality == "scalar"}
            sets = {p.name: p.kind for p in a.params if p.cardinality == "bounded_set"}
            for pre in a.preconditions:
                checker.expr(pre, scalars, sets)
            for eff in a.effects:
                checker.effect(eff, scalars, sets)
            for rule in a.visibility_rules:
                checker.expr(rule.guard, {**scalars, rule.recipient_var: "Char"}, sets)
        for name in [*names, *(p.name for a in self.actions for p in a.params)]:
            if _NAME_RE.fullmatch(name) is None:
                raise ValueError(f"Invalid name {name!r} in domain pack {self.pack_id!r}")
        return self


@dataclass
class _PackChecker:
    fluents: dict[str, FluentDecl]
    derived: dict[str, int] = field(default_factory=dict)

    def term(self, term: Term, scope: dict[str, str]) -> None:
        if isinstance(term, str) and term not in scope:
            raise ValueError(f"Unbound variable {term!r}; wrap a constant in Lit")

    def ref(self, name: str, args: tuple[Term, ...], scope: dict[str, str], arity: int | None = None) -> FluentDecl:
        decl = self.fluents.get(name)
        if decl is None:
            raise ValueError(f"Undeclared fluent {name!r}")
        if len(args) != (len(decl.args) if arity is None else arity):
            raise ValueError(f"Wrong number of arguments for {name!r}")
        for a in args:
            self.term(a, scope)
        return decl

    def constant(self, decl: FluentDecl, value: Term | None) -> None:
        allowed = BOOL_VALUES if decl.value == "bool" else decl.value
        if isinstance(value, Lit) and isinstance(allowed, tuple) and value.value not in allowed:
            raise ValueError(f"{decl.name} cannot be {value.value!r}")

    def expr(self, e: Any, scope: dict[str, str], sets: dict[str, str]) -> None:
        if isinstance(e, AtomPred):
            if e.pred in self.derived:
                if len(e.args) != self.derived[e.pred]:
                    raise ValueError(f"Wrong number of arguments for {e.pred!r}")
                for a in e.args:
                    self.term(a, scope)
            else:
                decl = self.fluents.get(e.pred)
                self.ref(e.pred, e.args, scope, decl and len(decl.args) + (decl.value != "bool"))
        elif isinstance(e, EqPred):
            self.term(e.right, scope)
            if isinstance(e.left, AttrRef):
                self.constant(self.ref(e.left.attr, e.left.args, scope), e.right)
            else:
                self.term(e.left, scope)
        elif isinstance(e, InSetPred):
            decl = self.ref(e.attr.attr, e.attr.args, scope)
            for v in e.values:
                self.constant(decl, None if v is None else Lit(value=v))
        elif isinstance(e, (MemberOfParam, ForAllInParam)):
            if e.param not in sets:
                raise ValueError(f"{e.param!r} is not a bounded_set param")
            if isinstance(e, MemberOfParam):
                self.term(e.var, scope)
            else:
                self.expr(e.body, {**scope, e.var: sets[e.param]}, sets)
        elif isinstance(e, NotPred):
            self.expr(e.body, scope, sets)
        else:
            for part in e.parts:
                self.expr(part, scope, sets)

    def effect(self, eff: Any, scope: dict[str, str], sets: dict[str, str]) -> None:
        if isinstance(eff, ForEachEffect):
            inner = {**scope, eff.var: eff.kind}
            self.expr(eff.guard, inner, sets)
            self.effect(eff.effect, inner, sets)
        elif isinstance(eff, EmitSidecarTag):
            for a in eff.args:
                self.term(a, scope)
        else:
            name, args, value = effect_write(eff)
            decl = self.ref(name, args, scope)
            self.constant(decl, value)
            for t in (value, getattr(eff, "old_dst", None)):
                if t is not None:
                    self.term(t, scope)
            if isinstance(eff, SetCanonicalEdgeAttr) and not decl.symmetric:
                raise ValueError(f"{name!r} is not a symmetric edge attribute")


@dataclass(frozen=True)
class SimState:
    """Finite-domain world state: who exists, every fluent's value, and the tags emitted so far."""

    domains: dict[str, tuple[str, ...]]
    fluents: dict[FluentKey, str] = field(default_factory=dict)
    tags: tuple[tuple[int, str, tuple[str, ...]], ...] = ()
    step: int = 0

    def advance(self, writes: dict[FluentKey, str | None], tags: list[tuple[str, tuple[str, ...]]]) -> SimState:
        fluents = {**self.fluents, **{k: v for k, v in writes.items() if v is not None}}
        for k, v in writes.items():
            if v is None:
                fluents.pop(k, None)
        step = self.step + 1
        return replace(self, fluents=fluents, step=step, tags=(*self.tags, *((step, t, a) for t, a in tags)))

    def members(self, rel: str, owner: str) -> set[str]:
        """The members of a set-valued fluent such as `known_to(item)`."""
        return {k[2] for k, v in self.fluents.items() if k[:2] == (rel, owner) and v == "true"}


# ---------------------------------------------------------------------------
# Core 4 room pack
# ---------------------------------------------------------------------------


def _atom(pred: str, *args: Term) -> AtomPred:
    return AtomPred(pred=pred, args=args)


def _and(*parts: Any) -> AndPred:
    return AndPred(parts=parts)


def _or(*parts: Any) -> OrPred:
    return OrPred(parts=parts)


def _flag(param: str) -> EqPred:
    return EqPred(left=param, right=Lit(value="true"))


def _core4_room() -> DomainPack:
    pack = "core4_room"

    def door(a: str, b: str) -> AttrRef:
        return AttrRef(attr="door", args=(a, b))

    def shut(a: str, b: str) -> InSetPred:
        return InSetPred(attr=door(a, b), values=("closed", "locked"))

    def scalar(name: str, kind: ParamKind, **kw: Any) -> ActionParam:
        return ActionParam(name=name, kind=kind, **kw)

    actor, origin, dest = scalar("actor", "Char"), scalar("origin", "Place"), scalar("dest", "Place")
    speech, audible = scalar("speech_nonblank", "Bool"), scalar("has_audible_summary", "Bool")
    here = (_atom("present", "actor"), _atom("located_at", "actor", "origin"))
    adjacent = _atom("connected_to", "origin", "dest")
    seen_from_both = _or(_atom("sees", "recipient", "origin"), _atom("sees", "recipient", "dest"))
    heard_from_both = _or(_atom("hears", "recipient", "origin"), _atom("hears", "recipient", "dest"))
    door_noticed = (
        ObservationRule(channel="visual_action", guard=seen_from_both),
        ObservationRule(channel="sensory_clue", guard=heard_from_both),
    )

    def toggle(schema_id: str, lock_guard: Any) -> ActionSchema:
        return ActionSchema(
            schema_id=schema_id,
            domain_pack=pack,
            params=(actor, origin, dest, scalar("desired", "Enum", enum_values=("open", "closed"))),
            preconditions=(*here, adjacent, NotPred(body=InSetPred(attr=door("origin", "dest"), values=(None,))),
                           lock_guard),
            effects=(SetCanonicalEdgeAttr(attr="door", p1="origin", p2="dest", value="desired"),),
            visibility_rules=door_noticed,
            plain_english_template="{actor} sets the door between {origin} and {dest} to {desired}.",
        )

    locked = EqPred(left=door("origin", "dest"), right=Lit(value="locked"))
    return DomainPack(
        pack_id=pack,
        version="1",
        fluents=(
            FluentDecl(name="present", args=("Char",)),
            FluentDecl(name="located_at", args=("Char",), value="Place"),
            FluentDecl(name="connected_to", args=("Place", "Place")),
            FluentDecl(name="sightline_to", args=("Place", "Place")),
            FluentDecl(name="sound_bleeds_to", args=("Place", "Place")),
            FluentDecl(name="door", args=("Place", "Place"), value=("open", "closed", "locked"), symmetric=True),
            FluentDecl(name="item_at", args=("Object",), value="Place"),
            FluentDecl(name="held_by", args=("Object",), value="Char"),
            FluentDecl(name="concealed", args=("Object",)),
            # Knowing an object exists. Beliefs about a secret Fact are R6's business, not this.
            FluentDecl(name="known_to", args=("Object", "Char")),
            FluentDecl(name="unlocks", args=("Object", "Place", "Place"), symmetric=True),
        ),
        derived=(
            DerivedPred(
                name="can_see",
                params=(("witness_loc", "Place"), ("scene_loc", "Place")),
                body=_or(
                    EqPred(left="witness_loc", right="scene_loc"),
                    _and(_atom("sightline_to", "witness_loc", "scene_loc"),
                         NotPred(body=shut("witness_loc", "scene_loc"))),
                ),
            ),
            DerivedPred(
                name="can_hear_clear",
                params=(("scene_loc", "Place"), ("listener_loc", "Place")),
                body=_or(
                    EqPred(left="scene_loc", right="listener_loc"),
                    _and(_atom("sound_bleeds_to", "scene_loc", "listener_loc"),
                         InSetPred(attr=door("scene_loc", "listener_loc"), values=(None, "open"))),
                ),
            ),
            DerivedPred(
                name="can_hear_muffled",
                params=(("scene_loc", "Place"), ("listener_loc", "Place")),
                body=_and(_atom("sound_bleeds_to", "scene_loc", "listener_loc"), shut("scene_loc", "listener_loc")),
            ),
            *(
                DerivedPred(
                    name=name,
                    params=(("who", "Char"), ("scene", "Place")),
                    exists=(("loc", "Place"),),
                    body=_and(_atom("present", "who"), _atom("located_at", "who", "loc"), perceives),
                )
                for name, perceives in (
                    ("sees", _atom("can_see", "loc", "scene")),
                    ("hears", _atom("can_hear_clear", "scene", "loc")),
                    ("hears_muffled", _atom("can_hear_muffled", "scene", "loc")),
                )
            ),
            DerivedPred(
                name="has_key",
                params=(("who", "Char"), ("side_a", "Place"), ("side_b", "Place")),
                exists=(("key", "Object"),),
                body=_and(_atom("held_by", "key", "who"), _atom("unlocks", "key", "side_a", "side_b")),
            ),
        ),
        actions=(
            ActionSchema(
                schema_id="core4.speak",
                domain_pack=pack,
                params=(actor, origin, speech, scalar("muffled_bleed_enabled", "Bool")),
                preconditions=(*here, _flag("speech_nonblank")),
                visibility_rules=(
                    ObservationRule(channel="audible_speech", guard=_atom("hears", "recipient", "origin")),
                    ObservationRule(
                        channel="sensory_clue",
                        guard=_and(_flag("muffled_bleed_enabled"), _atom("hears_muffled", "recipient", "origin")),
                    ),
                ),
                plain_english_template="{actor} speaks in {origin}.",
            ),
            ActionSchema(
                schema_id="core4.whisper",
                domain_pack=pack,
                params=(actor, origin, scalar("targets", "Char", cardinality="bounded_set"), speech),
                preconditions=(
                    *here,
                    _flag("speech_nonblank"),
                    ForAllInParam(var="target", param="targets",
                                  body=_and(_atom("present", "target"), _atom("located_at", "target", "origin"))),
                ),
                visibility_rules=(
                    ObservationRule(
                        channel="private_speech",
                        guard=_or(EqPred(left="recipient", right="actor"),
                                  MemberOfParam(var="recipient", param="targets")),
                    ),
                    ObservationRule(channel="visual_action", guard=_atom("sees", "recipient", "origin")),
                ),
                plain_english_template="{actor} whispers to {targets} in {origin}.",
            ),
            ActionSchema(
                schema_id="core4.move",
                domain_pack=pack,
                params=(actor, origin, dest, audible),
                preconditions=(*here, adjacent, NotPred(body=shut("origin", "dest"))),
                effects=(
                    MoveRelEffect(rel="located_at", src="actor", old_dst="origin", new_dst="dest"),
                    ForEachEffect(var="item", kind="Object", guard=_atom("held_by", "item", "actor"),
                                  effect=MoveRelEffect(rel="item_at", src="item", new_dst="dest")),
                ),
                visibility_rules=(
                    ObservationRule(channel="visual_action", guard=seen_from_both),
                    ObservationRule(channel="sensory_clue", guard=_and(_flag("has_audible_summary"), heard_from_both)),
                ),
                plain_english_template="{actor} moves from {origin} to {dest}.",
            ),
            toggle("core4.door_toggle", NotPred(body=locked)),
            # The rule Core 4 shipped with: it stops locked -> open but lets locked -> closed
            # through. Kept so the exploit hunt has a known failing control.
            toggle("core4.door_toggle_buggy",
                   NotPred(body=_and(locked, EqPred(left="desired", right=Lit(value="open"))))),
            ActionSchema(
                schema_id="core4.unlock_door",
                domain_pack=pack,
                params=(actor, origin, dest),
                preconditions=(*here, adjacent, locked, _atom("has_key", "actor", "origin", "dest")),
                effects=(SetCanonicalEdgeAttr(attr="door", p1="origin", p2="dest", value=Lit(value="closed")),),
                visibility_rules=door_noticed,
                plain_english_template="{actor} unlocks the door between {origin} and {dest}.",
            ),
            ActionSchema(
                schema_id="core4.reveal",
                domain_pack=pack,
                params=(actor, origin, scalar("item", "Object"), audible),
                preconditions=(
                    *here,
                    _or(
                        _atom("held_by", "item", "actor"),
                        _and(InSetPred(attr=AttrRef(attr="held_by", args=("item",)), values=(None,)),
                             _atom("item_at", "item", "origin"),
                             NotPred(body=_atom("concealed", "item"))),
                    ),
                ),
                effects=(
                    SetNodeAttrEffect(attr="concealed", node="item", value=Lit(value="false")),
                    ForEachEffect(var="witness", kind="Char", guard=_atom("sees", "witness", "origin"),
                                  effect=SetMembershipEffect(rel="known_to", owner="item", member="witness")),
                ),
                visibility_rules=(
                    ObservationRule(channel="visual_action", guard=_atom("sees", "recipient", "origin")),
                    ObservationRule(channel="sensory_clue",
                                    guard=_and(_flag("has_audible_summary"), _atom("hears", "recipient", "origin"))),
                ),
                plain_english_template="{actor} reveals {item} in {origin}.",
            ),
        ),
    )


CORE4_ROOM = _core4_room()


# ---------------------------------------------------------------------------
# Rule templates
# ---------------------------------------------------------------------------


class RuleSlot(_StrictModel):
    name: str
    kind: Literal["Char", "Place", "Object", "Event", "Thread", "Fact", "int"]
    required: bool = True
    # Binds a list of distinct IDs instead of one.
    many: bool = False


class RuleTemplate(_StrictModel):
    """A formal rule an author can confirm. `asp_compiler` or `z3_sidecar` holds its encoding.

    Raise `version` whenever the encoding, or the meaning of a pack name it uses, changes:
    confirmed rules then read as stale until the author confirms them again.
    """

    template_id: str
    version: str
    check_kind: CheckKind
    slots: tuple[RuleSlot, ...]
    gloss: str


RULE_TEMPLATES: dict[str, RuleTemplate] = {
    t.template_id: t
    for t in (
        RuleTemplate(
            template_id="core4.locked_door",
            version="1",
            check_kind="exploit_hunt",
            slots=(RuleSlot(name="side_a", kind="Place"), RuleSlot(name="side_b", kind="Place")),
            gloss="Once locked, the door between {side_a} and {side_b} opens only after someone "
            "holding its key unlocks it.",
        ),
        RuleTemplate(
            template_id="story.chekhov_closure",
            version="1",
            check_kind="chekhov_closure",
            slots=(
                RuleSlot(name="thread", kind="Thread", required=False),
                RuleSlot(name="deadline", kind="int", required=False),
            ),
            gloss="What {thread} plants pays off by step {deadline}.",
        ),
        RuleTemplate(
            template_id="mystery.deduction",
            version="1",
            check_kind="culprit_uniqueness",
            slots=(
                RuleSlot(name="crime", kind="Event"),
                RuleSlot(name="clues", kind="Fact", many=True),
                RuleSlot(name="cleared", kind="Char", many=True),
            ),
            gloss='Knowing "{clues}" clears {cleared} of "{crime}".',
        ),
        RuleTemplate(
            template_id="arith.travel_time_bound",
            version="1",
            check_kind="arithmetic_consistency",
            slots=(
                RuleSlot(name="side_a", kind="Place"),
                RuleSlot(name="side_b", kind="Place"),
                RuleSlot(name="min_time", kind="int"),
                RuleSlot(name="traveler", kind="Char", required=False),
            ),
            gloss="Going between {side_a} and {side_b} takes {traveler} at least {min_time} units of story time.",
        ),
        RuleTemplate(
            template_id="arith.resource_conservation",
            version="1",
            check_kind="arithmetic_consistency",
            slots=(
                RuleSlot(name="resource", kind="Object"),
                RuleSlot(name="start", kind="int"),
                RuleSlot(name="spent", kind="int"),
            ),
            gloss="{resource}: {start} to begin with, {spent} spent, and the rest is what remains. "
            "Nobody spends more than there was.",
        ),
    )
}


# ---------------------------------------------------------------------------
# Scenario, manifest and result
# ---------------------------------------------------------------------------


class ScenarioSpec(_StrictModel):
    """One bounded question about one projected snapshot.

    An empty `domains` means everything in scope, and the start state comes from the snapshot;
    `initial_fluents` holds only what the question assumes instead. `goal_or_violation_id` is
    the Constraint to check or, for `reachability`, a goal such as `door(p:a,p:b)=open`.

    For `culprit_uniqueness` it is the crime's Event, and `domains["Char"]` declares the suspects.
    That kind and `arithmetic_consistency` read the story as recorded, so they take no actions
    or assumed start.
    """

    scenario_id: str
    projection: ProjectionKey
    horizon: int = Field(ge=1, le=20)
    domains: dict[str, tuple[str, ...]] = Field(default_factory=dict)
    initial_fluents: tuple[tuple[str, str], ...] = ()
    allowed_action_schemas: tuple[str, ...]
    allow_stutter_noop: bool = True
    check_kind: CheckKind
    goal_or_violation_id: str
    external_assumptions: tuple[str, ...] = ()
    grounding_rss_limit_mb: int = Field(default=512, ge=1)
    solver_timeout_s: float = Field(default=10.0, gt=0)

    @field_validator("initial_fluents")
    @classmethod
    def _check_keys(cls, v: tuple[tuple[str, str], ...]) -> tuple[tuple[str, str], ...]:
        for key, _ in v:
            parse_key(key)
        return v


class VerificationManifest(_StrictModel):
    """What one run checked, fixed before the solver starts."""

    manifest_sha256: str
    projection: ProjectionKey
    scenario_spec_sha256: str
    expected_obligation_defs: tuple[tuple[str, str], ...]
    compiled_program_sha256: str


class MatrixCellRef(_StrictModel):
    holder_id: str
    fact_id: str


class TraceStep(_StrictModel):
    step_index: int
    action_schema_id: str
    bindings: dict[str, str | list[str]]
    plain_english: str
    state_deltas: list[str]
    rule_ids_used: list[str]
    affected_node_ids: list[str]
    affected_edge_ids: list[str]
    affected_cluster_ids: list[str]
    affected_matrix_cells: list[MatrixCellRef]
    source_spans: list[GroundedSpanDTO]


class ScopeCaveat(_StrictModel):
    cluster_ids: list[str]
    merged_due_to_deps: list[str]
    horizon: int
    external_port_assumptions: list[str]
    is_conditional_scope: bool
    excludes_arithmetic: bool
    unformalized_constraint_ids: list[str] = Field(default_factory=list)
    suspended_constraint_ids: list[str] = Field(default_factory=list)
    note: str


class CulpritComparison(_StrictModel):
    """Two suspects who both fit. Facts are named by ID."""

    culprit_a_id: str
    culprit_b_id: str
    # Confirmed clues, all of which fit either suspect.
    shared_clue_ids: list[str]
    # Other facts the reader has met that concern only one of the two.
    differentiating_facts: list[str]
    witness_a_steps: list[TraceStep] = Field(default_factory=list)
    witness_b_steps: list[TraceStep] = Field(default_factory=list)


InconclusiveReason = Literal[
    "base_inconsistent",
    "not_exercised",
    "stale_or_missing_formal_spec",
    "bound_exceeded",
    "timeout",
    "manifest_error",
]


class VerificationResult(_StrictModel):
    run_id: str
    check_kind: CheckKind
    backend: Literal["clingo", "z3"]
    status: Literal["PASS", "FAIL", "AMBIGUOUS", "UNREACHABLE", "UNSAT", "INCONCLUSIVE"]
    inconclusive_reason: InconclusiveReason | None = None
    optimal_witness_proven: bool
    manifest_sha256: str
    projection: ProjectionKey
    summary_plain_english: str
    witness_steps: list[TraceStep] = Field(default_factory=list)
    culprit_diff: CulpritComparison | None = None
    redundant_clue_ids: list[str] = Field(default_factory=list)
    incomplete_clue_necessity: bool = False
    unsat_core_rule_ids: list[str] = Field(default_factory=list)
    scope_caveat: ScopeCaveat
    elapsed_ms: int

    @model_validator(mode="after")
    def _check_status(self) -> VerificationResult:
        if (self.status == "INCONCLUSIVE") != (self.inconclusive_reason is not None):
            raise ValueError("inconclusive_reason is required iff status is INCONCLUSIVE")
        if self.status in ("UNREACHABLE", "INCONCLUSIVE") and self.witness_steps:
            raise ValueError(f"{self.status} carries no witness")
        return self
