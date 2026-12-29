"""Check confirmed travel-time and resource rules against the recorded story with Z3.

What the story records (dates, causal order, amounts) goes in untracked and is checked first.
Each rule is then tracked as one conjunction, so a conflict core names whole rules: tracking a
rule's clauses one by one can blame an unrelated rule for a rule that contradicts itself.
"""

from __future__ import annotations

from collections import defaultdict
from collections.abc import Callable, Collection, Iterable, Mapping
from dataclasses import dataclass
from typing import Any, Literal

try:
    import z3
except ModuleNotFoundError as exc:
    if exc.name == "z3":
        raise ImportError(
            "iceberg formal arithmetic checks require the optional [formal] extra: "
            "install with `pip install 'meridian-iceberg[formal]'`"
        ) from exc
    raise

from ..schema import Constraint, Event, Object, Place, Snapshot
from .asp_compiler import exempt_ids

# Relations that order two events in story time, as (relation, whether `src` comes first).
_ORDERS = {"caused_by": False, "enables": True}


@dataclass(frozen=True)
class ArithmeticProblem:
    base: tuple[z3.BoolRef, ...]
    rules: dict[str, tuple[z3.BoolRef, ...]]

    def text(self) -> str:
        """The whole problem as text, for the manifest digest."""
        named = [f"{rid}: {clause.sexpr()}" for rid, clauses in self.rules.items() for clause in clauses]
        return "\n".join([*(b.sexpr() for b in self.base), *self.rules, *named])


@dataclass(frozen=True)
class ArithmeticAnswer:
    outcome: Literal["sat", "unsat", "base_unsat", "timeout", "out_of_memory"]
    # Rules that conflict, none of which can be left out. Empty unless `outcome` is "unsat".
    core: tuple[str, ...] = ()


def _time(event_id: str) -> z3.ArithRef:
    return z3.Int(f"time {event_id}")


def _left(object_id: str) -> z3.ArithRef:
    return z3.Int(f"left {object_id}")


def _events(snapshot: Snapshot) -> dict[str, Event]:
    return {n.id: n for n in snapshot.nodes.values() if isinstance(n, Event)}


def _places_within(snapshot: Snapshot, place_id: str) -> set[str]:
    children: dict[str | None, list[str]] = defaultdict(list)
    for n in snapshot.nodes.values():
        if isinstance(n, Place):
            children[n.parent_place_id].append(n.id)
    out, todo = {place_id}, [place_id]
    while todo:
        fresh = set(children[todo.pop()]) - out
        out |= fresh
        todo.extend(fresh)
    return out


def timeline_closure(snapshot: Snapshot, scope: Collection[str]) -> set[str]:
    """The events a scope needs: those in its places, and those tied in time to an event it holds."""
    places = {n.id for n in snapshot.nodes.values() if isinstance(n, Place) and n.id in scope}
    within = set().union(*(_places_within(snapshot, p) for p in places))
    events = _events(snapshot)
    out = within | {e.id for e in events.values() if e.location_id in within}
    for e in snapshot.edges.values():
        if e.props.get("anachrony") is True:
            continue
        if (e.rel in _ORDERS or e.rel == "simultaneous_with") and {e.src, e.dst} <= events.keys():
            if e.src in scope or e.dst in scope:
                out |= {e.src, e.dst}
    return out


def compile_arithmetic(
    snapshot: Snapshot, node_ids: Collection[str], rules: Iterable[Constraint]
) -> ArithmeticProblem:
    """The recorded story of the nodes in scope, and each active rule's clauses over it."""
    events = {eid: e for eid, e in sorted(_events(snapshot).items()) if eid in node_ids}
    base = [_time(eid) == e.t_story for eid, e in events.items() if e.t_story is not None]
    for _, e in sorted(snapshot.edges.items()):
        if e.props.get("anachrony") is True:
            continue
        if e.src in events and e.dst in events:
            if e.rel in _ORDERS:
                first, then = (e.src, e.dst) if _ORDERS[e.rel] else (e.dst, e.src)
                base.append(_time(first) < _time(then))
            elif e.rel == "simultaneous_with":
                base.append(_time(e.src) == _time(e.dst))
    base += [
        _left(oid) == n.quantity
        for oid, n in sorted(snapshot.nodes.items())
        if oid in node_ids and isinstance(n, Object) and n.quantity is not None
    ]
    out = {}
    for c in sorted(rules, key=lambda c: c.id):
        spec = c.formal_spec
        encode = _ENCODERS[spec.template_id]  # type: ignore[union-attr]
        out[c.id] = tuple(encode(c, spec.slot_bindings, snapshot, events))  # type: ignore[union-attr]
    return ArithmeticProblem(tuple(base), out)


def _travel_time_bound(
    c: Constraint, slots: Mapping[str, Any], snapshot: Snapshot, events: Mapping[str, Event]
) -> list[z3.BoolRef]:
    """Anyone who takes part in an event at each end needs the travel time between the two."""
    side_a, side_b = (_places_within(snapshot, slots[s]) for s in ("side_a", "side_b"))
    exempt = set(exempt_ids(c.id, snapshot))

    def travelers(e: Event) -> set[str]:
        if e.staging_mode in ("dream", "frame"):
            return set()
        there = {*e.actors, *e.participants} - {*e.posthumous_actors} - exempt
        return there & {slots["traveler"]} if "traveler" in slots else there

    # When one place contains the other, being in the inner one is not a second stop.
    at_a = [e for e in events.values() if e.location_id in side_a - side_b]
    at_b = [e for e in events.values() if e.location_id in side_b - side_a]
    return [
        z3.Or(_time(b.id) - _time(a.id) >= slots["min_time"], _time(a.id) - _time(b.id) >= slots["min_time"])
        for a in at_a
        for b in at_b
        if travelers(a) & travelers(b)
    ]


def _resource_conservation(
    c: Constraint, slots: Mapping[str, Any], snapshot: Snapshot, events: Mapping[str, Event]
) -> list[z3.BoolRef]:
    left = _left(slots["resource"])
    return [left == slots["start"] - slots["spent"], left >= 0]


_ENCODERS: dict[str, Callable[..., list[z3.BoolRef]]] = {
    "arith.travel_time_bound": _travel_time_bound,
    "arith.resource_conservation": _resource_conservation,
}


def solve(problem: ArithmeticProblem, *, timeout_s: float, memory_mb: int) -> ArithmeticAnswer:
    """Whether every rule can hold at once and, if not, a smallest-by-removal set that cannot."""
    solver = z3.Solver()
    solver.set("timeout", max(1, int(timeout_s * 1000)))
    solver.set("max_memory", memory_mb)
    solver.set("core.minimize", True)

    def check() -> str:
        found = solver.check()
        if found != z3.unknown:
            return str(found)
        return "out_of_memory" if "memory" in solver.reason_unknown() else "timeout"

    solver.add(*problem.base)
    outcome = check()
    if outcome != "sat":
        return ArithmeticAnswer("base_unsat" if outcome == "unsat" else outcome)  # type: ignore[arg-type]
    for rule_id, clauses in problem.rules.items():
        solver.assert_and_track(z3.And(*clauses), z3.Bool(rule_id))
    outcome = check()
    core = tuple(sorted(p.decl().name() for p in solver.unsat_core())) if outcome == "unsat" else ()
    return ArithmeticAnswer(outcome, core)  # type: ignore[arg-type]
