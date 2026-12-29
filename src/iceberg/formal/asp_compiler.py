"""Compile a scenario, its action schemas and its confirmed rules to a bounded ASP program.

This only writes text; `runner.py` starts the solver. `executor.py` gives the same schemas the
same meaning. A state variable is a tuple term such as `("door","p:a","p:b")`, every ID is a
quoted string, and step `T` turns the state at `T-1` into the state at `T`.
"""

from __future__ import annotations

from collections.abc import Collection, Iterable, Mapping, Sequence
from dataclasses import dataclass, field
from itertools import combinations
from math import comb
from typing import Any

from ..schema import Constraint, EdgeAssertion, Event, Snapshot, Thread
from .schema import (
    BOOL_VALUES,
    CHANNEL_PRECEDENCE,
    RULE_TEMPLATES,
    ActionParam,
    ActionSchema,
    AndPred,
    AtomPred,
    AttrRef,
    DomainPack,
    EmitSidecarTag,
    EqPred,
    FluentKey,
    ForAllInParam,
    ForEachEffect,
    InSetPred,
    Lit,
    MemberOfParam,
    MoveRelEffect,
    NotPred,
    OrPred,
    ScenarioSpec,
    Term,
    effect_write,
    parse_key,
)

COMPILER_VERSION = "2"
MAX_SET_CHOICES = 1024


class CompileBoundExceeded(ValueError):
    """The scenario is too large to ground within the declared bounds."""


@dataclass(frozen=True)
class Obligation:
    """One confirmed rule: what derives `violated(id, T)`, and what shows the rule was in play."""

    constraint_id: str
    rules: tuple[str, ...]
    exercised: tuple[str, ...]
    watched: tuple[FluentKey, ...] = ()


def quote(value: str) -> str:
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def tup(items: Iterable[str]) -> str:
    """A tuple term. The trailing comma keeps a one-element tuple a tuple."""
    parts = list(items)
    return f"({parts[0]},)" if len(parts) == 1 else f"({','.join(parts)})"


def key_term(key: FluentKey) -> str:
    return tup(quote(k) for k in key)


# ---------------------------------------------------------------------------
# World dynamics
# ---------------------------------------------------------------------------


@dataclass
class _Rules:
    """Translates expressions to rule bodies over the state at time `S`.

    A scope maps each variable to the domain it ranges over. Every body starts by binding its
    variables to those domains, so negated parts are always safe.
    """

    pack: DomainPack
    lines: list[str] = field(default_factory=list)
    domains: dict[str, tuple[str, ...]] = field(default_factory=dict)
    count: int = 0

    def fresh(self, prefix: str) -> str:
        self.count += 1
        return f"{prefix}{self.count}"

    def emit(self, head: str, body: Sequence[str]) -> None:
        self.lines.append(f"{head} :- {', '.join(body)}." if body else f"{head}.")

    @staticmethod
    def var(name: str) -> str:
        return f"V_{name}"

    def term(self, term: Term) -> str:
        return quote(term.value) if isinstance(term, Lit) else self.var(term)

    def bind(self, scope: Mapping[str, str]) -> list[str]:
        return [f"dom({quote(d)},{self.var(v)})" for v, d in scope.items()]

    def key(self, name: str, args: Sequence[str]) -> tuple[str, list[str]]:
        """The key term for a fluent, plus the literals that put a symmetric pair in order."""
        args = list(args)
        extra: list[str] = []
        if self.pack.fluent(name).symmetric:  # type: ignore[union-attr]
            a, b = self.fresh("P"), self.fresh("P")
            extra = [f"canon({args[-2]},{args[-1]},{a},{b})"]
            args[-2:] = [a, b]
        return tup([quote(name), *args]), extra

    def _attr(self, ref: AttrRef) -> tuple[str, list[str]]:
        return self.key(ref.attr, [self.term(a) for a in ref.args])

    def body(self, e: Any, scope: Mapping[str, str]) -> list[str]:
        """Literals that hold exactly when `e` does, given bound scope variables and `S`."""
        if isinstance(e, AndPred):
            return [lit for p in e.parts for lit in self.body(p, scope)]
        if isinstance(e, NotPred):
            return [f"not {self._named([e.body], scope)}"]
        if isinstance(e, OrPred):
            return [self._named(e.parts, scope)]
        if isinstance(e, AtomPred):
            args = [self.term(a) for a in e.args]
            if self.pack.derived_pred(e.pred) is not None:
                return [f"derived({tup([quote(e.pred), *args])},S)"]
            value = quote("true")
            if self.pack.fluent(e.pred).value != "bool":  # type: ignore[union-attr]
                value = args.pop()
            key, extra = self.key(e.pred, args)
            return [*extra, f"holds({key},{value},S)"]
        if isinstance(e, EqPred):
            if isinstance(e.left, AttrRef):
                key, extra = self._attr(e.left)
                decl = self.pack.fluent(e.left.attr)
                if decl is not None and decl.value == "bool":
                    if isinstance(e.right, Lit):
                        lit = f'holds({key},"true",S)' if e.right.value == "true" else f'not holds({key},"true",S)'
                        return [*extra, lit]
                    head = self._head(scope)
                    v = self.term(e.right)
                    self.emit(head, ["time(S)", *self.bind(scope), *extra, f'{v} == "true"', f'holds({key},"true",S)'])
                    self.emit(head, ["time(S)", *self.bind(scope), *extra, f'{v} == "false"', f'not holds({key},"true",S)'])
                    return [head]
                return [*extra, f"holds({key},{self.term(e.right)},S)"]
            return [f"{self.term(e.left)} == {self.term(e.right)}"]
        if isinstance(e, InSetPred):
            head = self._head(scope)
            key, extra = self._attr(e.attr)
            decl = self.pack.fluent(e.attr.attr)
            is_bool = decl is not None and decl.value == "bool"
            emitted = False
            for v in e.values:
                if v is None:
                    if is_bool:
                        continue
                    lit = f"not has_value({key},S)"
                elif is_bool and v == "false":
                    lit = f'not holds({key},"true",S)'
                else:
                    lit = f"holds({key},{quote(v)},S)"
                self.emit(head, ["time(S)", *self.bind(scope), *extra, lit])
                emitted = True
            if not emitted:
                self.emit(head, ["time(S)", *self.bind(scope), "1 == 0"])
            return [head]
        if isinstance(e, MemberOfParam):
            return [f"in_set({self.var(e.param)},{self.term(e.var)})"]
        if isinstance(e, ForAllInParam):
            kind = scope[e.param].split("|")[0]
            inner = {**scope, e.var: kind}
            holds = self._named([e.body], inner)
            broken = self._head(scope)
            self.emit(broken, ["time(S)", *self.bind(inner), f"in_set({self.var(e.param)},{self.var(e.var)})",
                               f"not {holds}"])
            return [f"not {broken}"]
        raise TypeError(f"Unsupported predicate {type(e).__name__}")

    def _head(self, scope: Mapping[str, str]) -> str:
        return f"{self.fresh('x')}({','.join([*map(self.var, scope), 'S'])})"

    def _named(self, alternatives: Sequence[Any], scope: Mapping[str, str]) -> str:
        """One atom that holds when any alternative does."""
        head = self._head(scope)
        for alt in alternatives:
            self.emit(head, ["time(S)", *self.bind(scope), *self.body(alt, scope)])
        return head

    def param_domain(self, p: ActionParam, universe: Mapping[str, tuple[str, ...]]) -> str:
        if p.kind == "Enum":
            name = "Enum|" + "|".join(p.enum_values)
            self.domains[name] = p.enum_values
            return name
        if p.cardinality == "scalar":
            return p.kind
        name = f"{p.kind}|{p.min_set_size}|{p.max_set_size}"
        if name not in self.domains:
            members = sorted(universe.get(p.kind, ()))
            sizes = range(p.min_set_size, min(p.max_set_size, len(members)) + 1)
            if sum(comb(len(members), n) for n in sizes) > MAX_SET_CHOICES:
                raise CompileBoundExceeded(f"{p.name} has more than {MAX_SET_CHOICES} possible values")
            self.domains[name] = ()
            for chosen in (c for n in sizes for c in combinations(members, n)):
                term = tup(map(quote, chosen)) if chosen else "()"
                self.lines.append(f"dom({quote(name)},{term}).")
                self.lines.extend(f"in_set({term},{quote(m)})." for m in chosen)
        return name



_FRAME = """\
step(1..horizon).
time(0..horizon).
holds(K,V,0) :- init(K,V).
holds(K,V,T) :- assign(K,V,T), V != none.
holds(K,V,T) :- step(T), holds(K,V,T-1), not changed(K,T).
changed(K,T) :- assign(K,_,T).
assign(K,V,T) :- do(A,T), effect(A,K,V,T).
has_value(K,T) :- holds(K,_,T).
fluent_key(K) :- has_value(K,_).
:- time(T), fluent_key(K), 2 { holds(K,V,T) }.
:- time(T), total_fluent_key(K), not has_value(K,T).
terminated(T) :- step(T), first_hit(T-1).
terminated(T) :- step(T), terminated(T-1).
#defined init/2. #defined effect/4. #defined legal/2. #defined first_hit/1.
#defined total_fluent_key/1. #defined does/2. #defined event_tag/3. #defined derived/2. #defined canon/4.
#show do/2."""

_AT_MOST_ONE_ACTION = "{ do(A,T) : legal(A,T) } 1 :- step(T), not terminated(T)."
_EXACTLY_ONE_ACTION = """\
has_legal(T) :- legal(_,T).
terminated(T) :- step(T), not has_legal(T).
1 { do(A,T) : legal(A,T) } 1 :- step(T), not terminated(T)."""

_FIRST_HIT = """\
hit_before(T) :- step(T), hit(T0), step(T0), T0 < T.
first_hit(T) :- step(T), hit(T), not hit_before(T).
:- not first_hit(_).
#minimize { T : first_hit(T) }."""


def compile_dynamics(scenario: ScenarioSpec, pack: DomainPack, *, include_visibility: bool = False) -> str:
    """Everything a legal trace must obey, with no question asked of it.

    `scenario` must have its domains and start state filled in. Visibility rules change no
    state, so a check leaves them out; the executor works out who saw a witness step.
    """
    rules = _Rules(pack)
    out = [f"#const horizon={scenario.horizon}.", _FRAME,
           _AT_MOST_ONE_ACTION if scenario.allow_stutter_noop else _EXACTLY_ONE_ACTION]
    rules.domains["Bool"] = BOOL_VALUES
    rules.domains.update(scenario.domains)

    for text, value in scenario.initial_fluents:
        rules.emit(f"init({key_term(parse_key(text))},{quote(value)})", [])
    for decl in pack.fluents:
        if decl.total:
            args = [f"A{i}" for i in range(len(decl.args))]
            doms = [f"dom({quote(k)},{a})" for k, a in zip(decl.args, args, strict=True)]
            key, extra = rules.key(decl.name, args)
            rules.emit(f"total_fluent_key({key})", [*doms, *extra])
    symmetric_kinds = {k for f in pack.fluents if f.symmetric for k in f.args[-2:]}
    ids = sorted({x for k in symmetric_kinds for x in scenario.domains.get(k, ())})
    for a in ids:
        for b in ids:
            rules.emit(f"canon({quote(a)},{quote(b)},{quote(min(a, b))},{quote(max(a, b))})", [])
    for d in pack.derived:
        scope = dict((*d.params, *d.exists))
        head = tup([quote(d.name), *(rules.var(n) for n, _ in d.params)])
        rules.emit(f"derived({head},S)", ["time(S)", *rules.bind(scope), *rules.body(d.body, scope)])
    for schema_id in scenario.allowed_action_schemas:
        _compile_action(rules, pack.action(schema_id), scenario.domains, include_visibility)
    if include_visibility:
        rules.lines += [
            f"outranks({quote(hi)},{quote(lo)})."
            for i, hi in enumerate(CHANNEL_PRECEDENCE)
            for lo in CHANNEL_PRECEDENCE[i + 1 :]
        ]
        rules.lines.append(_DELIVERY)
    out += [f"dom({quote(d)},{quote(v)})." for d, values in rules.domains.items() for v in values]
    return "\n".join([*out, *rules.lines])


_DELIVERY = """\
perceives(C,"visual_action",T) :- does(C,T), not matched(C,T).
perceives(C,Ch,T) :- match(C,Ch,T), not outranked(C,Ch,T).
matched(C,T) :- match(C,_,T).
outranked(C,Lo,T) :- match(C,Lo,T), match(C,Hi,T), outranks(Hi,Lo).
#defined match/3."""


def action_term(schema: ActionSchema, args: Iterable[str]) -> str:
    return f"act({quote(schema.schema_id)},{tup(args)})"


def _compile_action(
    rules: _Rules, schema: ActionSchema, universe: Mapping[str, tuple[str, ...]], include_visibility: bool
) -> None:
    scope = {p.name: rules.param_domain(p, universe) for p in schema.params}
    act = action_term(schema, map(rules.var, scope))
    rules.emit(
        f"legal({act},T)",
        ["step(T)", "S=T-1", *rules.bind(scope), *(lit for p in schema.preconditions for lit in rules.body(p, scope))],
    )
    if schema.has_actor:
        rules.emit(f"does({rules.var('actor')},T)", [f"do({act},T)"])
    for eff in schema.effects:
        _compile_effect(rules, act, eff, scope, [])
    if include_visibility:
        for rule in schema.visibility_rules:
            seen = {**scope, rule.recipient_var: "Char"}
            rules.emit(
                f"match({rules.var(rule.recipient_var)},{quote(rule.channel)},T)",
                [f"do({act},T)", "S=T", *rules.bind({rule.recipient_var: "Char"}), *rules.body(rule.guard, seen)],
            )


def _compile_effect(rules: _Rules, act: str, eff: Any, scope: dict[str, str], guards: list[str]) -> None:
    if isinstance(eff, ForEachEffect):
        inner = {**scope, eff.var: eff.kind}
        guards = [*guards, *rules.bind({eff.var: eff.kind}), *rules.body(eff.guard, inner)]
        _compile_effect(rules, act, eff.effect, inner, guards)
        return
    if isinstance(eff, EmitSidecarTag):
        args = tup(map(rules.term, eff.args)) if eff.args else "()"
        rules.emit(f"event_tag({quote(eff.tag)},{args},T)", [f"do({act},T)", "S=T-1", *guards])
        return
    name, args, value = effect_write(eff)
    decl = rules.pack.fluent(name)
    key, extra = rules.key(name, [rules.term(a) for a in args])
    if isinstance(eff, MoveRelEffect) and eff.old_dst is not None:
        extra = [*extra, f"holds({key},{rules.term(eff.old_dst)},S)"]
    if decl is not None and decl.value == "bool" and value is not None:
        if isinstance(value, Lit):
            new = '"true"' if value.value == "true" else "none"
            rules.emit(f"effect({act},{key},{new},T)", [f"legal({act},T)", "S=T-1", *guards, *extra])
        else:
            v = rules.term(value)
            rules.emit(f'effect({act},{key},"true",T)', [f"legal({act},T)", "S=T-1", *guards, *extra, f'{v} == "true"'])
            rules.emit(f"effect({act},{key},none,T)", [f"legal({act},T)", "S=T-1", *guards, *extra, f'{v} == "false"'])
        return
    new = "none" if value is None else rules.term(value)
    rules.emit(f"effect({act},{key},{new},T)", [f"legal({act},T)", "S=T-1", *guards, *extra])


# ---------------------------------------------------------------------------
# Confirmed rules
# ---------------------------------------------------------------------------


def compile_obligation(constraint: Constraint, snapshot: Snapshot, horizon: int) -> Obligation:
    """The named rules for one confirmed `Constraint.formal_spec`."""
    spec = constraint.formal_spec
    if spec is None:
        raise ValueError(f"{constraint.id} has no formal_spec")
    template = RULE_TEMPLATES[spec.template_id]
    encode = {
        "core4.locked_door": _locked_door,
        "story.chekhov_closure": _chekhov_closure,
        "mystery.deduction": _deduction,
    }[template.template_id]
    return encode(constraint, spec.slot_bindings, snapshot, horizon)


def _locked_door(c: Constraint, slots: Mapping[str, Any], snapshot: Snapshot, horizon: int) -> Obligation:
    """A lock stays owed until someone entitled to the door moves it off `locked`, and relocking owes it again.

    Entitlement is holding a key at `T-1`, or being exempt from the rule. It never depends on
    which action was used, so a new way to open the door is still caught.
    """
    cid = quote(c.id)
    a, b = sorted((slots["side_a"], slots["side_b"]))
    door = key_term(("door", a, b))
    has_key = f'derived(("has_key",X,{quote(a)},{quote(b)}),T-1)'
    moved = f'step(T), does(X,T), assign({door},V,T), V != "locked"'
    rules = [
        f'obligation({cid},{quote(c.formal_spec.confirmed_rule_sha256)}).',  # type: ignore[union-attr]
        f'locked_obligation({cid},0) :- holds({door},"locked",0).',
        f'locked_obligation({cid},T) :- step(T), holds({door},"locked",T), not holds({door},"locked",T-1).',
        f"locked_obligation({cid},T) :- step(T), locked_obligation({cid},T-1), not authorized_unlock({cid},T).",
        f"authorized_unlock({cid},T) :- {moved}, {has_key}.",
        f'violated({cid},T) :- step(T), locked_obligation({cid},T), holds({door},"open",T).',
    ]
    rules += [
        f"authorized_unlock({cid},T) :- {moved}, X == {quote(who)}." for who in exempt_ids(c, snapshot)
    ]
    return Obligation(
        constraint_id=c.id,
        rules=tuple(rules),
        exercised=(f"exercised :- effect(_,{door},_,_).",),
        watched=(("door", a, b),),
    )


def exemptions(c: Constraint, snapshot: Snapshot) -> list[EdgeAssertion]:
    """The edges that excuse someone from `c`, by the same test as F1 in `iceberg-core`: committed,
    and stated by the author when `c` is a contract."""
    return [
        e
        for e in snapshot.edges.values()
        if e.rel == "bound_by"
        and e.dst == c.id
        and e.props.get("exempt") is True
        and e.canon_status == "committed"
        and (c.layer != "contract" or e.provenance == "author_stated")
    ]


def exempt_ids(c: Constraint, snapshot: Snapshot) -> list[str]:
    return sorted({e.src for e in exemptions(c, snapshot)})


def closure_threads(slots: Mapping[str, Any], snapshot: Snapshot) -> list[Thread]:
    """The linear, settled threads a closure rule covers: the bound one, or all of them. A thread
    the author dropped owes nothing."""
    named = slots.get("thread")
    return [
        n
        for n in snapshot.nodes.values()
        if isinstance(n, Thread)
        and n.mode == "linear"
        and n.truth_mode == "settled"
        and n.commitment != "dropped"
        and named in (None, n.id)
    ]


def thread_deadline(slots: Mapping[str, Any], thread: Thread) -> int | None:
    """The rule's own deadline wins over the thread's."""
    return slots.get("deadline", thread.deadline)


def _chekhov_closure(c: Constraint, slots: Mapping[str, Any], snapshot: Snapshot, horizon: int) -> Obligation:
    """Steps are story-time units, so a thread's dated setup and payoff events land on their own step.

    Actions can plant and pay off too, by emitting the `plant` and `payoff` tags.
    """
    cid = quote(c.id)
    rules = [f"obligation({cid},{quote(c.formal_spec.confirmed_rule_sha256)})."]  # type: ignore[union-attr]
    for th in closure_threads(slots, snapshot):
        t = quote(th.id)
        deadline = thread_deadline(slots, th)
        window = horizon if deadline is None else deadline
        for tag, ref in (("plant", th.setup_event_id), ("payoff", th.payoff_event_id)):
            event = snapshot.nodes.get(ref) if ref else None
            if isinstance(event, Event) and event.t_story is not None and 0 <= event.t_story <= horizon:
                rules.append(f'event_tag("{tag}",({t},),{event.t_story}).')
        plant, payoff = f'event_tag("plant",({t},),T0)', f'event_tag("payoff",({t},),T1)'
        rules += [
            f"planted({cid},{t},T0) :- {plant}, T0 < {window}.",
            f"resolved({cid},{t},T0) :- planted({cid},{t},T0), {payoff}, T0 < T1, T1 <= {window}.",
            f"violated({cid},{window}) :- planted({cid},{t},T0), not resolved({cid},{t},T0).",
        ]
        if deadline is not None:
            rules.append(f"violated({cid},T0) :- {plant}, T0 >= {deadline}.")
    rules.append("#defined planted/3.")
    return Obligation(
        constraint_id=c.id,
        rules=tuple(rules),
        exercised=(f"exercised :- planted({cid},_,_).",),
    )


def _deduction(c: Constraint, slots: Mapping[str, Any], snapshot: Snapshot, horizon: int) -> Obligation:
    """Clears its suspects once every clue it rests on is a `clue/1` fact."""
    cid = quote(c.id)
    known = ", ".join(f"clue({quote(f)})" for f in slots["clues"])
    return Obligation(
        constraint_id=c.id,
        rules=(
            f"obligation({cid},{quote(c.formal_spec.confirmed_rule_sha256)}).",  # type: ignore[union-attr]
            *(f"cleared({cid},{quote(who)}) :- {known}." for who in slots["cleared"]),
        ),
        exercised=(f"exercised :- cleared({cid},_).",),
    )


# ---------------------------------------------------------------------------
# Whodunit
# ---------------------------------------------------------------------------


def culprit_base(suspects: Iterable[str]) -> str:
    """Exactly one suspect did it. Answers are counted per culprit, whatever else differs."""
    return "\n".join(
        [
            *(f"suspect({quote(s)})." for s in suspects),
            "1 { culprit(C) : suspect(C) } 1.",
            ":- culprit(C), cleared(_,C).",
            "#project culprit/1.",
            "#show culprit/1.",
            "#defined suspect/1. #defined cleared/2. #defined clue/1.",
        ]
    )


def with_clues(world: str, clues: Iterable[str]) -> str:
    return "\n".join([world, *(f"clue({quote(c)})." for c in clues)])


def confirmed_ids(snapshot: Snapshot, page: int, *, include_undated_reveals: bool = False) -> set[str]:
    """What the reader has been told straight by `page`: not withheld, misreported or skipped over."""
    return {
        r.target
        for r in snapshot.reader_assertions.values()
        if r.exposure != "withheld"
        and (
            (r.revealed_at_page is not None and r.revealed_at_page <= page)
            or (include_undated_reveals and r.revealed_at_page is None)
        )
        and r.reliability == "reliable"
        and not r.omitted_by_narrator
    }


def confirmed_clues(
    rules: Iterable[Constraint], snapshot: Snapshot, page: int, *, include_undated_reveals: bool = False
) -> list[str]:
    """The settled facts these deductions rest on that the reader can rely on."""
    told = confirmed_ids(snapshot, page, include_undated_reveals=include_undated_reveals)
    used = {f for c in rules for f in c.formal_spec.slot_bindings["clues"]}  # type: ignore[union-attr]
    return sorted(f for f in used & told if snapshot.nodes[f].truth_mode == "settled")  # type: ignore[union-attr]


def telling_facts(rules: Iterable[Constraint], snapshot: Snapshot, pair: Collection[str]) -> set[str]:
    """Visible facts tied to exactly one of `pair`, by an `about` edge or by a deduction that clears one."""
    tied: dict[str, set[str]] = {who: set() for who in pair}
    for e in snapshot.edges.values():
        if e.rel == "about" and e.dst in tied:
            tied[e.dst].add(e.src)
    for c in rules:
        slots = c.formal_spec.slot_bindings  # type: ignore[union-attr]
        for who in tied.keys() & set(slots["cleared"]):
            tied[who].update(slots["clues"])
    a, b = tied.values()
    return a ^ b


# ---------------------------------------------------------------------------
# Questions
# ---------------------------------------------------------------------------


def with_obligations(dynamics: str, obligations: Iterable[Obligation]) -> str:
    return "\n".join([dynamics, "#defined violated/2.", *(r for o in obligations for r in o.rules)])


def missing_obligations(program: str, obligations: Iterable[Obligation]) -> list[str]:
    """Rules whose text is not all in the program that will actually be solved."""
    lines = set(program.split("\n"))
    return [o.constraint_id for o in obligations if not set(o.rules) <= lines]


def exploit_query(target: Obligation) -> str:
    """Find the shortest trace that breaks the rule; play stops at the first break."""
    return f"hit(T) :- violated({quote(target.constraint_id)},T).\n{_FIRST_HIT}"


def goal_query(goal: tuple[FluentKey, str], pack: DomainPack | None = None) -> str:
    """Find the shortest trace that reaches the goal; play stops there."""
    decl = pack.fluent(goal[0][0]) if pack is not None else None
    if decl is not None and decl.value == "bool" and goal[1] == "false":
        return f'hit(T) :- step(T), not holds({key_term(goal[0])},"true",T).\n{_FIRST_HIT}'
    return f"hit(T) :- step(T), holds({key_term(goal[0])},{quote(goal[1])},T).\n{_FIRST_HIT}"


def closure_query(target: Obligation) -> str:
    """Find a break with the fewest actions. Play never stops early, so a later payoff still counts."""
    return f":- not violated({quote(target.constraint_id)},_).\n#minimize {{ 1,T : do(_,T) }}."


def exercise_query(target: Obligation) -> str:
    """Can anything the rule is about happen at all?"""
    return "\n".join([*target.exercised, "#defined exercised/0.", ":- not exercised."])
