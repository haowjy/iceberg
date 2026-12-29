"""Run one `ActionSchema` on a `SimState`. Pure Python: importing this never loads a solver.

`asp_compiler.py` gives the same schemas the same meaning; change the two together.
"""

from __future__ import annotations

from collections.abc import Collection, Mapping
from dataclasses import dataclass
from itertools import product
from typing import Any

from .schema import (
    BOOL_VALUES,
    CHANNEL_PRECEDENCE,
    ActionParam,
    ActionSchema,
    AndPred,
    AtomPred,
    AttrRef,
    Channel,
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
    SimState,
    Term,
    effect_write,
)

Env = dict[str, str | tuple[str, ...]]


class ActionRejected(ValueError):
    """The action is not legal here. The state it was tried on is untouched.

    `param` names a param whose value is out of bounds. Otherwise `failed` is the narrowest
    false precondition and `env` the bindings it was false under.
    """

    def __init__(self, schema_id: str, *, param: str | None = None, failed: Any = None, env: Env | None = None):
        self.schema_id, self.param, self.failed, self.env = schema_id, param, failed, env or {}
        detail = f"param {param!r} is out of bounds" if param else f"{failed!r} is false for {self.env}"
        super().__init__(f"{schema_id} rejected: {detail}")


@dataclass(frozen=True)
class StateDelta:
    key: FluentKey
    old: str | None
    new: str | None


@dataclass(frozen=True)
class ExecutionResult:
    state: SimState
    deltas: tuple[StateDelta, ...]
    delivered_channels: dict[str, Channel]


def execute(
    state: SimState,
    schema: ActionSchema,
    bindings: Mapping[str, str | bool | Collection[str]],
    pack: DomainPack,
) -> ExecutionResult:
    """Check every param and precondition, then apply the effects at once and work out who perceives them."""
    env = _bind(state, schema, bindings)
    before = _Eval(state, pack)
    for pre in schema.preconditions:
        failure = before.first_failure(pre, env)
        if failure is not None:
            raise ActionRejected(schema.schema_id, failed=failure[0], env=failure[1])

    writes: dict[FluentKey, str | None] = {}
    tags: list[tuple[str, tuple[str, ...]]] = []
    for eff in schema.effects:
        before.apply(eff, env, writes, tags)
    after = state.advance(writes, tags)
    deltas = tuple(
        StateDelta(k, state.fluents.get(k), v) for k, v in writes.items() if state.fluents.get(k) != v
    )
    return ExecutionResult(after, deltas, _deliveries(_Eval(after, pack), schema, env))


def _deliveries(after: _Eval, schema: ActionSchema, env: Env) -> dict[str, Channel]:
    out: dict[str, Channel] = {}
    for char in after.state.domains.get("Char", ()):
        matched = {r.channel for r in schema.visibility_rules if after.holds(r.guard, {**env, r.recipient_var: char})}
        if matched:
            out[char] = min(matched, key=CHANNEL_PRECEDENCE.index)
        elif schema.has_actor and char == env["actor"]:
            out[char] = "visual_action"
    return out


def _bind(state: SimState, schema: ActionSchema, bindings: Mapping[str, Any]) -> Env:
    env: Env = {}
    for p in schema.params:
        value = bindings.get(p.name)
        allowed = _domain(state, p)
        if p.cardinality == "bounded_set":
            members = tuple(dict.fromkeys(value or ()))
            if not p.min_set_size <= len(members) <= p.max_set_size or not set(members) <= set(allowed):
                raise ActionRejected(schema.schema_id, param=p.name)
            env[p.name] = members
            continue
        if isinstance(value, bool):
            value = "true" if value else "false"
        if value not in allowed:
            raise ActionRejected(schema.schema_id, param=p.name)
        env[p.name] = value
    return env


def _domain(state: SimState, param: ActionParam) -> tuple[str, ...]:
    if param.kind == "Bool":
        return BOOL_VALUES
    return param.enum_values if param.kind == "Enum" else state.domains.get(param.kind, ())


@dataclass(frozen=True)
class _Eval:
    state: SimState
    pack: DomainPack

    def term(self, term: Term, env: Env) -> str:
        return term.value if isinstance(term, Lit) else env[term]  # type: ignore[return-value]

    def value(self, ref: AttrRef, env: Env) -> str | None:
        args = tuple(self.term(a, env) for a in ref.args)
        return self.pack.fluent_value(self.state.fluents, self.pack.fluent(ref.attr).key(args))  # type: ignore[union-attr]

    def holds(self, e: Any, env: Env) -> bool:
        if isinstance(e, AtomPred):
            return self._atom(e, env)
        if isinstance(e, EqPred):
            left = self.value(e.left, env) if isinstance(e.left, AttrRef) else self.term(e.left, env)
            return left == self.term(e.right, env)
        if isinstance(e, InSetPred):
            return self.value(e.attr, env) in e.values
        if isinstance(e, MemberOfParam):
            return self.term(e.var, env) in env[e.param]
        if isinstance(e, ForAllInParam):
            return all(self.holds(e.body, {**env, e.var: m}) for m in env[e.param])
        if isinstance(e, NotPred):
            return not self.holds(e.body, env)
        return (all if isinstance(e, AndPred) else any)(self.holds(p, env) for p in e.parts)

    def _atom(self, e: AtomPred, env: Env) -> bool:
        args = tuple(self.term(a, env) for a in e.args)
        derived = self.pack.derived_pred(e.pred)
        if derived is not None:
            inner: Env = dict(zip((name for name, _ in derived.params), args, strict=True))
            names = [name for name, _ in derived.exists]
            choices = product(*(self.state.domains.get(kind, ()) for _, kind in derived.exists))
            return any(self.holds(derived.body, {**inner, **dict(zip(names, c, strict=True))}) for c in choices)
        decl = self.pack.fluent(e.pred)
        if decl.value == "bool":  # type: ignore[union-attr]
            return self.state.fluents.get(decl.key(args)) == "true"  # type: ignore[union-attr]
        return self.state.fluents.get(decl.key(args[:-1])) == args[-1]  # type: ignore[union-attr]

    def first_failure(self, e: Any, env: Env) -> tuple[Any, Env] | None:
        """The narrowest part of `e` that is false, with the bindings that make it so."""
        if isinstance(e, AndPred):
            return next((f for p in e.parts if (f := self.first_failure(p, env))), None)
        if isinstance(e, ForAllInParam):
            return next((f for m in env[e.param] if (f := self.first_failure(e.body, {**env, e.var: m}))), None)
        return None if self.holds(e, env) else (e, env)

    def apply(self, eff: Any, env: Env, writes: dict[FluentKey, str | None], tags: list) -> None:
        if isinstance(eff, ForEachEffect):
            for x in self.state.domains.get(eff.kind, ()):
                inner = {**env, eff.var: x}
                if self.holds(eff.guard, inner):
                    self.apply(eff.effect, inner, writes, tags)
            return
        if isinstance(eff, EmitSidecarTag):
            tags.append((eff.tag, tuple(self.term(a, env) for a in eff.args)))
            return
        name, args, value = effect_write(eff)
        decl = self.pack.fluent(name)
        key = decl.key(tuple(self.term(a, env) for a in args))  # type: ignore[union-attr]
        old = getattr(eff, "old_dst", None) if isinstance(eff, MoveRelEffect) else None
        if old is not None and self.state.fluents.get(key) != self.term(old, env):
            return
        new = None if value is None else self.term(value, env)
        if new == "false" and key not in self.state.fluents and decl.value == "bool":  # type: ignore[union-attr]
            new = None  # An unset boolean is already false.
        if writes.setdefault(key, new) != new:
            raise ValueError(f"Conflicting effects on {key}")
