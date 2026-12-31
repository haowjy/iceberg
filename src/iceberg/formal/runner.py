"""Run a bounded check on a projected snapshot, and say when a confirmed rule needs another look.

`verify` answers one `ScenarioSpec`. It reports PASS or UNREACHABLE only after showing that the
world can run at all, and PASS only if the checked rule was in play. clingo runs in a child
process, because grounding cannot be interrupted or capped inside this one. `z3_sidecar` is
loaded only for an arithmetic check.
"""

from __future__ import annotations

import hashlib
import importlib.util
import json
from pathlib import Path
import resource
import subprocess
import sys
import tempfile
import time
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass, field
from functools import cached_property
from typing import Any, Literal, get_args

from pydantic import BaseModel

from ..clusters.index import (
    LENSES,
    ClusterError,
    ClusterIndex,
    Lens,
    ProjectedGraph,
    index_graph,
    node_label,
    open_cluster,
    project_graph,
)
from ..ops import WriteOp, WriteOpBatch
from ..projection_types import GroundedSpanDTO, ProjectionKey
from ..schema import (
    Char,
    CommitContext,
    Constraint,
    Diagnostic,
    EdgeAssertion,
    Event,
    Fact,
    FormalRuleSpec,
    Object,
    QueryContext,
    Snapshot,
    _RecordBase,
    _StrictModel,
)
from ..store import KBStore, LoroKBStore, _branch_directory
from ..validator import validate_raw_maps
from . import asp_compiler as asp
from .executor import ExecutionResult, execute
from .schema import (
    CORE4_ROOM,
    MAX_NODES_PER_SCOPE,
    RULE_TEMPLATES,
    CheckKind,
    CulpritComparison,
    DomainPack,
    FluentKey,
    InconclusiveReason,
    MatrixCellRef,
    NodeParamKind,
    ScenarioSpec,
    ScopeCaveat,
    SimState,
    TraceStep,
    VerificationManifest,
    VerificationResult,
    format_key,
    parse_key,
)

# ---------------------------------------------------------------------------
# Confirmation and staleness
# ---------------------------------------------------------------------------

SEMANTIC_HASH_VERSION = 2

_CONSTRAINT_FIELDS = (
    "statement",
    "layer",
    "rigor",
    "cost_or_consequence",
    "enforced_by",
    "exception_or_dissent",
    "forbids_tags",
    "locked_hashes",
)
_VALIDITY = {"valid_from_story", "valid_until_story", "valid_from_page", "valid_until_page"}
# Bookkeeping about a record rather than what it says about the story.
_NOT_SEMANTIC = (set(_RecordBase.model_fields) - _VALIDITY) | {"external_id"}


def _sha(value: Any) -> str:
    text = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(text.encode()).hexdigest()


# Planning notes about a record, and later fields that count only once someone sets them: a rule
# confirmed before they existed stays confirmed.
_PLANNING = {"commitment", "target_payoff_page", "last_touched_page", "needs_plant_before_page"}
_OPTIONAL = {
    "mentions", "staging_pos", "staging_mode", "mutability", "decay_after_story", "public_name", "public_role",
}


def _semantic(rec: BaseModel) -> dict[str, Any]:
    unset = {f for f in _OPTIONAL & type(rec).model_fields.keys()
             if getattr(rec, f) == type(rec).model_fields[f].get_default()}
    out = rec.model_dump(mode="json", exclude=_NOT_SEMANTIC | _PLANNING | unset)
    # Hashed as the `secret` flag it replaced, for the same reason. Only `common` is new.
    if (visibility := out.pop("visibility", None)) is not None:
        out |= {"secret": visibility == "secret"} | ({"visibility": visibility} if visibility == "common" else {})
    return out


def _incident_edges(snapshot: Snapshot, node_id: str) -> list[EdgeAssertion]:
    """The edges a rule about this node reads: its own location and the passages it joins."""
    return [
        e
        for e in snapshot.edges.values()
        if (e.rel == "located_at" and e.src == node_id)
        or (e.rel == "connected_to" and node_id in (e.src, e.dst))
    ]


def _slot_nodes(template_id: str, slots: Mapping[str, Any], snapshot: Snapshot) -> set[str]:
    """Every node the bound slots make the rule read, following a thread to its two events."""
    template = RULE_TEMPLATES.get(template_id)
    if template is None:
        return set()
    out: set[str] = set()
    for slot in template.slots:
        if slot.kind == "int" or slot.name not in slots:
            continue
        bound = slots[slot.name]
        if slot.many:
            if not isinstance(bound, list) or not all(isinstance(x, str) for x in bound):
                continue
            ids = bound
        else:
            if not isinstance(bound, str):
                continue
            ids = [bound]
        out.update(ids)
        if slot.kind == "Thread":
            for tid in ids:
                thread = snapshot.nodes.get(tid)
                out.update(x for f in ("setup_event_id", "payoff_event_id") if (x := getattr(thread, f, None)))
    return out


def _slot_problem(template_id: str, slots: Mapping[str, Any], snapshot: Snapshot) -> str | None:
    template = RULE_TEMPLATES.get(template_id)
    if template is None:
        return f"unknown rule template {template_id!r}"
    known = {s.name: s for s in template.slots}
    if extra := set(slots) - set(known):
        return f"{template_id} has no slot {sorted(extra)}"
    for slot in template.slots:
        value = slots.get(slot.name)
        if value is None:
            if slot.required:
                return f"slot {slot.name!r} is not bound"
        elif slot.kind == "int":
            if type(value) is not int or value < 0:
                return f"slot {slot.name!r} must be a number, zero or more"
        else:
            if slot.many:
                if not isinstance(value, list) or not value or not all(isinstance(x, str) for x in value):
                    return f"slot {slot.name!r} must be a list of different IDs"
                ids = value
            else:
                if not isinstance(value, str):
                    return f"slot {slot.name!r} must name a {slot.kind}, got {value!r}"
                ids = [value]
            if len(set(ids)) != len(ids):
                return f"slot {slot.name!r} must be a list of different IDs"
            for nid in ids:
                if getattr(snapshot.nodes.get(nid), "kind", None) != slot.kind:
                    return f"slot {slot.name!r} must name a {slot.kind}, got {nid!r}"
    return None


def _dependency_hashes(
    constraint: Constraint, template_id: str, slots: Mapping[str, Any], snapshot: Snapshot
) -> dict[str, str]:
    """Hash all the rule rests on. `formal_spec` is left out, or confirming a rule would stale it."""
    exempt = sorted(
        ([e.src, e.props, e.model_dump(mode="json", include=_VALIDITY)] for e in asp.exemptions(constraint, snapshot)),
        key=_sha,
    )
    own = constraint.model_dump(mode="json", include=set(_CONSTRAINT_FIELDS))
    out = {constraint.id: _sha([SEMANTIC_HASH_VERSION, own, exempt])}
    for nid in _slot_nodes(template_id, slots, snapshot):
        node = snapshot.nodes.get(nid)
        edges = sorted((_semantic(e) for e in _incident_edges(snapshot, nid)), key=_sha)
        out[nid] = "absent" if node is None else _sha([SEMANTIC_HASH_VERSION, _semantic(node), edges])
    return out


def _rule_sha(template_id: str, template_version: str, slots: Mapping[str, Any], deps: Mapping[str, str]) -> str:
    return _sha([SEMANTIC_HASH_VERSION, template_id, template_version, dict(slots), sorted(deps.items())])


def is_formal_spec_stale(constraint: Constraint, authoritative_snapshot: Snapshot) -> bool:
    """Whether what the author confirmed differs from what the snapshot now says.

    Everything is worked out again from the snapshot; nothing stored in the spec is trusted. Pass
    the author's snapshot: a filtered one is missing edges and would look like a change.
    """
    spec = constraint.formal_spec
    if spec is None:
        return False
    if _slot_problem(spec.template_id, spec.slot_bindings, authoritative_snapshot) is not None:
        return True
    version = RULE_TEMPLATES[spec.template_id].version
    deps = _dependency_hashes(constraint, spec.template_id, spec.slot_bindings, authoritative_snapshot)
    return (
        spec.template_version != version
        or spec.confirmed_dep_hashes != deps
        or spec.confirmed_rule_sha256 != _rule_sha(spec.template_id, version, spec.slot_bindings, deps)
    )


def stale_rule_ids(snapshot: Snapshot) -> set[str]:
    """The active formal rules in an author snapshot that need confirming again."""
    return {
        n.id
        for n in snapshot.nodes.values()
        if isinstance(n, Constraint)
        and n.formal_spec is not None
        and n.formal_spec.state == "active"
        and is_formal_spec_stale(n, snapshot)
    }


def _label(snapshot: Snapshot, ref: str) -> str:
    node = snapshot.nodes.get(ref)
    return ref if node is None else node_label(node)


def _gloss(template_id: str, slots: Mapping[str, Any], snapshot: Snapshot) -> str:
    template = RULE_TEMPLATES[template_id]
    unbound = {"thread": "every linear thread", "deadline": "its own deadline", "traveler": "anyone"}
    names = {
        s.name: ", ".join(_label(snapshot, str(x)) for x in (slots[s.name] if s.many else [slots[s.name]]))
        if s.name in slots
        else unbound[s.name]
        for s in template.slots
    }
    return template.gloss.format(**names)


def build_confirmed_formal_spec(
    constraint: Constraint,
    snapshot: Snapshot,
    template_id: str,
    slot_bindings: Mapping[str, str | int | list[str]],
    *,
    proposed_by: Literal["author", "llm_extractor"] = "author",
) -> FormalRuleSpec:
    """The spec an author confirms for `constraint` as things stand in `snapshot`."""
    slots = dict(slot_bindings)
    problem = _slot_problem(template_id, slots, snapshot)
    if problem is not None:
        raise ValueError(problem)
    template = RULE_TEMPLATES[template_id]
    deps = _dependency_hashes(constraint, template_id, slots, snapshot)
    return FormalRuleSpec(
        template_id=template_id,
        template_version=template.version,
        slot_bindings=slots,
        confirmed_dep_hashes=deps,
        confirmed_rule_sha256=_rule_sha(template_id, template.version, slots, deps),
        plain_english_gloss=_gloss(template_id, slots, snapshot),
        state="active",
        proposed_by=proposed_by,
        confirmed_at_frontier=snapshot.frontier,
    )


# ---------------------------------------------------------------------------
# Scope and start state
# ---------------------------------------------------------------------------


class _Stop(Exception):
    """The run ends here with INCONCLUSIVE."""

    def __init__(self, reason: InconclusiveReason, summary: str) -> None:
        super().__init__(summary)
        self.reason, self.summary = reason, summary


@dataclass
class _Run:
    """What is known so far about one run; an early stop reports whatever is filled in."""

    scenario: ScenarioSpec
    pack: DomainPack
    graph: ProjectedGraph
    authoritative: Snapshot
    cluster_ids: tuple[str, ...]
    deadline: float
    nodes: set[str] = field(default_factory=set)
    added: list[str] = field(default_factory=list)
    assumptions: list[str] = field(default_factory=list)
    conditional: bool = False
    unformalized: list[str] = field(default_factory=list)
    suspended: list[str] = field(default_factory=list)
    active: list[Constraint] = field(default_factory=list)
    obligations: list[asp.Obligation] = field(default_factory=list)
    program: str = ""
    manifest: VerificationManifest | None = None
    unchecked: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)

    @property
    def projected(self) -> Snapshot:
        return self.graph.snap

    @cached_property
    def indexes(self) -> list[ClusterIndex]:
        return [index_graph(self.graph, lens) for lens in LENSES]


def _question_family(kind: CheckKind) -> str:
    """Rules are only ever compiled together with rules of their own family."""
    return kind if kind in ("culprit_uniqueness", "arithmetic_consistency") else "play"


def _rule_kind(constraint: Constraint) -> CheckKind:
    return RULE_TEMPLATES[constraint.formal_spec.template_id].check_kind  # type: ignore[union-attr]


def _clusters_holding(indexes: Iterable[ClusterIndex], ids: set[str]) -> list[str]:
    return sorted(
        c.cluster_id
        for index in indexes
        for c in index.clusters.values()
        if ids & c.members and not index.is_remainder(c)
    )


def _rule_inputs(constraint: Constraint, snapshot: Snapshot) -> set[str]:
    spec = constraint.formal_spec
    if spec is None or spec.template_id not in RULE_TEMPLATES:
        return set()
    out = _slot_nodes(spec.template_id, spec.slot_bindings, snapshot)
    if spec.template_id == "story.chekhov_closure" and "thread" not in spec.slot_bindings:
        for th in asp.closure_threads({}, snapshot):
            out |= _slot_nodes(spec.template_id, {"thread": th.id}, snapshot)
    return out | set(asp.exempt_ids(constraint, snapshot))


def _constraints(run: _Run) -> list[Constraint]:
    """Constraints this projection may see, with the author's formal specs put back.

    A spec comes back only when the projection shows everything it reads. Otherwise the rule is
    listed as unchecked, which says no more than the projection already does.
    """
    out = []
    for node in run.projected.nodes.values():
        if not isinstance(node, Constraint):
            continue
        full = run.authoritative.nodes.get(node.id)
        if isinstance(full, Constraint) and _rule_inputs(full, run.authoritative) <= run.projected.nodes.keys():
            node = full
            spec = full.formal_spec
            if (
                spec is not None
                and run.graph.projection.max_content_rating is not None
                and _slot_problem(spec.template_id, spec.slot_bindings, run.authoritative) is None
            ):
                # The stored gloss quotes the bound records in full; retell it from what this route may read.
                gloss = _gloss(spec.template_id, spec.slot_bindings, run.projected)
                node = full.model_copy(
                    update={"formal_spec": spec.model_copy(update={"plain_english_gloss": gloss})}
                )
        out.append(node)
    return out


def _cluster_nodes(run: _Run) -> set[str]:
    """Every node of the chosen clusters, from the whole projected snapshot rather than a tool page."""
    by_lens: dict[Lens, tuple[ClusterIndex, list[str]]] = {}
    for cid in run.cluster_ids:
        try:
            index, cluster = open_cluster(run.graph, cid)
        except ClusterError as exc:
            raise _Stop("manifest_error", f"{cid}: {exc.message}") from None
        by_lens.setdefault(index.lens, (index, []))[1].append(cluster.cluster_id)
    return {n for index, cids in by_lens.values() for n in index.node_ids_for_clusters(cids).node_ids}


def _select_scope(run: _Run) -> None:
    """Take the union of the chosen clusters and close it over what the question's rules depend on."""
    snap, constraints = run.projected, _constraints(run)
    target, family = run.scenario.goal_or_violation_id, _question_family(run.scenario.check_kind)
    if family == "arithmetic_consistency":
        from .z3_sidecar import timeline_closure
    if not run.cluster_ids:
        run.nodes = set(snap.nodes)
    else:
        chosen = _cluster_nodes(run)
        scope = chosen | ({target} & snap.nodes.keys())
        if family == "culprit_uniqueness":
            scope |= set(run.scenario.domains.get("Char", ())) & snap.nodes.keys()
        ruled = {e.dst for e in snap.edges.values() if e.rel == "bound_by"}
        before = -1
        while len(scope) != before:
            before = len(scope)
            for c in constraints:
                inputs = _rule_inputs(c, run.authoritative)
                # A rule bound to nobody in particular governs the whole world.
                if c.id == target or c.id in scope or inputs & scope or (not inputs and c.id not in ruled):
                    scope |= {c.id} | inputs
            if family == "arithmetic_consistency":
                scope |= timeline_closure(snap, scope)
            if family != "play":
                continue
            for e in snap.edges.values():
                # Whoever stands in a scoped place can act there, and what they hold comes along.
                if (e.rel == "located_at" and e.dst in scope) or (e.rel == "holds" and e.dst in scope):
                    scope.add(e.src)
                if e.rel == "holds" and e.src in scope:
                    scope.add(e.dst)
                if e.rel == "located_at" and e.src in scope and isinstance(snap.nodes.get(e.src), (Char, Object)):
                    scope.add(e.dst)
                passage = snap.edges.get(e.dst)
                if e.rel == "enables" and passage is not None and {passage.src, passage.dst} <= scope:
                    scope.add(e.src)
        run.nodes = scope & snap.nodes.keys()
        run.added = sorted(run.nodes - chosen)
        run.conditional = run.nodes != snap.nodes.keys()
        for e in snap.edges.values() if family == "play" else ():
            if e.rel in ("connected_to", "sightline_to", "sound_bleeds_to") and (e.src in scope) != (e.dst in scope):
                run.assumptions.append(f"fixed_at_t0: nothing passes along {e.id} between {e.src} and {e.dst}")

    for c in constraints:
        if c.id not in run.nodes:
            continue
        state = c.formal_spec.state if c.formal_spec is not None else None
        {"active": run.active, "suspended": run.suspended}.get(state, run.unformalized).append(  # type: ignore[attr-defined]
            c if state == "active" else c.id
        )


def _start_from_snapshot(snap: Snapshot, pack: DomainPack) -> list[tuple[FluentKey, str]]:
    """What the graph says about each fluent the pack declares. Contradictions are kept, for base-SAT to find."""
    facts: list[tuple[FluentKey, str]] = []
    for n in snap.nodes.values():
        if isinstance(n, Char) and n.lifecycle == "alive":
            facts.append((("present", n.id), "true"))
        elif isinstance(n, Object) and n.concealed:
            facts.append((("concealed", n.id), "true"))
    for e in snap.edges.values():
        if e.rel == "located_at":
            rel = "located_at" if isinstance(snap.nodes.get(e.src), Char) else "item_at"
            facts.append(((rel, e.src), e.dst))
        elif e.rel == "holds":
            facts.append((("held_by", e.dst), e.src))
        elif e.rel in ("connected_to", "sightline_to", "sound_bleeds_to"):
            facts.append(((e.rel, e.src, e.dst), "true"))
            if e.rel == "connected_to" and e.props.get("door") is not None:
                facts.append((("door", e.src, e.dst), e.props["door"]))
        elif e.rel == "enables" and (passage := snap.edges.get(e.dst)) is not None and passage.rel == "connected_to":
            facts.append((("unlocks", e.src, passage.src, passage.dst), "true"))
    declared = {f.name: f for f in pack.fluents}
    return [(declared[k[0]].key(k[1:]), v) for k, v in facts if k[0] in declared]


def _resolve_scenario(run: _Run) -> None:
    """Fill in the finite domains and the start state, noting everything the question assumes."""
    spec, pack = run.scenario, run.pack
    for sid in spec.allowed_action_schemas:
        if all(a.schema_id != sid for a in pack.actions):
            raise _Stop("manifest_error", f"{sid} is not an action of {pack.pack_id}.")
    kinds: set[str] = set()
    if spec.allowed_action_schemas:  # With no moves to make, only the authored timeline matters.
        kinds = {k for f in pack.fluents for k in (*f.args, f.value) if isinstance(k, str)}
        kinds |= {p.kind for sid in spec.allowed_action_schemas for p in pack.action(sid).params}
    kinds &= set(get_args(NodeParamKind))
    snap = run.projected
    if bad := sorted(set(spec.domains) - kinds):
        raise _Stop("manifest_error", f"The model has no {', '.join(bad)} domain.")
    domains: dict[str, tuple[str, ...]] = {}
    for kind in sorted(kinds):
        in_scope = {nid for nid in run.nodes if snap.nodes[nid].kind == kind}
        chosen = set(spec.domains.get(kind, in_scope))
        if missing := sorted(chosen - in_scope):
            raise _Stop("manifest_error", f"Not a {kind} in this scope: {', '.join(missing)}.")
        domains[kind] = tuple(sorted(chosen))
        visible = {n.id for n in snap.nodes.values() if n.kind == kind}
        run.conditional |= chosen != visible
    universe = {x for d in domains.values() for x in d}
    if len(universe) > MAX_NODES_PER_SCOPE:
        raise _Stop("bound_exceeded", f"The scope has {len(universe)} nodes; a check takes at most "
                                      f"{MAX_NODES_PER_SCOPE}. Choose fewer clusters.")

    found = {(k, v) for k, v in _start_from_snapshot(snap, pack) if set(k[1:]) <= universe}
    assumed: set[tuple[FluentKey, str]] = set()
    for text, value in spec.initial_fluents:
        assumed.add((_checked_fluent(run, parse_key(text), value, domains), value))
    keys = {k for k, _ in assumed}
    for k, v in sorted(assumed - found):
        run.assumptions.append(f"assumed at the start: {format_key(k)} = {v}")
        run.conditional = True
    start = sorted({(k, v) for k, v in found if k not in keys} | assumed)
    run.assumptions.extend(spec.external_assumptions)
    run.scenario = spec.model_copy(
        update={"domains": domains, "initial_fluents": tuple((format_key(k), v) for k, v in start)}
    )


def _checked_fluent(run: _Run, key: FluentKey, value: str, domains: Mapping[str, tuple[str, ...]]) -> FluentKey:
    decl = run.pack.fluent(key[0])
    if decl is None or len(key) != len(decl.args) + 1:
        raise _Stop("manifest_error", f"{format_key(key)} is not a fluent of {run.pack.pack_id}.")
    allowed = ("true", "false") if decl.value == "bool" else decl.value
    allowed = allowed if isinstance(allowed, tuple) else domains.get(allowed, ())
    if value not in allowed or any(a not in domains.get(k, ()) for a, k in zip(key[1:], decl.args, strict=True)):
        raise _Stop("manifest_error", f"{format_key(key)} = {value} names something outside this scope.")
    return decl.key(key[1:])


# ---------------------------------------------------------------------------
# Solver
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class _Answer:
    sat: bool
    proven: bool
    atoms: tuple[str, ...] = ()


def _clingo(program: str, run: _Run, *flags: str) -> dict[str, Any]:
    """Solve in a child process that is killed at the deadline and refused memory past the limit."""
    if importlib.util.find_spec("clingo") is None:
        raise ImportError(
            "iceberg formal ASP checks require the optional [formal] extra: "
            "install with `pip install 'meridian-iceberg[formal]'`"
        )
    left = run.deadline - time.monotonic()
    if left <= 0:
        raise _Stop("timeout", "The solver ran out of time.")
    # clingo stops itself a little early so that the best witness so far is still reported.
    argv = [sys.executable, "-m", "clingo", "--outf=2", f"--time-limit={max(1, int(left) - 1)}", *flags, "-"]
    with subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        cap = run.scenario.grounding_rss_limit_mb * 2**20
        try:
            resource.prlimit(proc.pid, resource.RLIMIT_DATA, (cap, cap))
            stdout, stderr = proc.communicate(program.encode(), timeout=left)
        except subprocess.TimeoutExpired:
            proc.kill()
            raise _Stop("timeout", "The solver ran out of time.") from None
    errors = stderr.decode(errors="replace")
    if (
        proc.returncode in (-6, -9, -11, 33)
        or "bad_alloc" in errors
        or "MemoryError" in errors
        or "failed to map segment" in errors
        or "cannot allocate memory" in errors
    ):
        raise _Stop("bound_exceeded", f"The check needs more than {run.scenario.grounding_rss_limit_mb} MB.")
    try:
        out = json.loads(stdout)
        out["Result"]
    except (ValueError, KeyError):
        raise RuntimeError(f"clingo failed (exit {proc.returncode}): {errors.strip()[-2000:]}") from None
    return out


def _witnesses(out: Mapping[str, Any]) -> list[dict[str, Any]]:
    return out["Call"][-1].get("Witnesses", []) if out.get("Call") else []


def _solve(program: str, run: _Run) -> _Answer:
    out = _clingo(program, run)
    result, witnesses = out["Result"], _witnesses(out)
    if result == "UNSATISFIABLE":
        return _Answer(sat=False, proven=True)
    if witnesses:
        return _Answer(True, result == "OPTIMUM FOUND", tuple(witnesses[-1].get("Value", ())))
    if result == "SATISFIABLE":
        return _Answer(sat=True, proven=False)
    raise _Stop("timeout", "The solver ran out of time.")


def _culprits(program: str, run: _Run) -> list[str]:
    """Up to two different culprits. Fewer than two means the search finished and found no more."""
    from clingo import parse_term

    out = _clingo(program, run, "--project", "--models=2")
    found = sorted(parse_term(a).arguments[0].string for w in _witnesses(out) for a in w["Value"])
    if len(found) < 2 and (out["Result"] == "UNKNOWN" or out["Models"]["More"] != "no"):
        raise _Stop("timeout", "The solver ran out of time before it had tried every suspect.")
    return found


def _replay(run: _Run, atoms: Iterable[str]) -> list[tuple[int, str, dict[str, Any], ExecutionResult]]:
    """Play the solver's moves through the runtime executor, which rejects any it disagrees with."""
    from clingo import Function, SymbolType, parse_term

    def plain(sym: Any) -> Any:
        return [plain(a) for a in sym.arguments] if sym.type == SymbolType.Function else sym.string

    moves = []
    for atom in atoms:
        sym = parse_term(atom)
        if sym.match("do", 2):
            act: Function = sym.arguments[0]
            moves.append((sym.arguments[1].number, act.arguments[0].string, plain(act.arguments[1])))
    state = SimState(
        domains=dict(run.scenario.domains),
        fluents={parse_key(k): v for k, v in run.scenario.initial_fluents},
    )
    steps = []
    for step, schema_id, args in sorted(moves):
        schema = run.pack.action(schema_id)
        bindings = dict(zip((p.name for p in schema.params), args, strict=True))
        result = execute(state, schema, bindings, run.pack)
        state = result.state
        steps.append((step, schema_id, bindings, result))
    return steps


# ---------------------------------------------------------------------------
# Reporting
# ---------------------------------------------------------------------------


def _count(n: int, noun: str) -> str:
    return f"{n} {noun}" if n == 1 else f"{n} {noun}s"


def _trace(run: _Run, atoms: Iterable[str], target: asp.Obligation | None) -> list[TraceStep]:
    snap = run.projected
    steps = []
    for step, schema_id, bindings, result in _replay(run, atoms):
        touched = {d.key for d in result.deltas}
        ids = {x for v in bindings.values() for x in ([v] if isinstance(v, str) else v)}
        ids |= {x for d in result.deltas for x in (*d.key[1:], d.old, d.new) if x}
        nodes = sorted(ids & snap.nodes.keys())
        pairs = {frozenset(d.key[1:]) for d in result.deltas if d.key[0] == "door"}
        moved = {d.key[1] for d in result.deltas if d.key[0] in ("located_at", "item_at")}
        edges = sorted(
            e.id
            for e in snap.edges.values()
            if (e.rel == "connected_to" and frozenset((e.src, e.dst)) in pairs)
            or (e.rel == "located_at" and e.src in moved)
        )
        changed = {x for d in result.deltas for x in d.key[1:]}
        at_stake = {e.src for e in snap.edges.values() if e.rel == "about" and e.dst in changed}
        names = {
            k: _label(snap, v) if isinstance(v, str) else ", ".join(_label(snap, x) for x in v)
            for k, v in bindings.items()
        }
        steps.append(
            TraceStep(
                step_index=step,
                action_schema_id=schema_id,
                bindings=bindings,
                plain_english=run.pack.action(schema_id).plain_english_template.format(**names),
                state_deltas=[
                    f"{d.key[0]} ({', '.join(_label(snap, x) for x in d.key[1:])}): "
                    f"{_label(snap, d.old or 'unset')} -> {_label(snap, d.new or 'unset')}"
                    for d in result.deltas
                ],
                rule_ids_used=[target.constraint_id] if target and touched & set(target.watched) else [],
                affected_node_ids=nodes,
                affected_edge_ids=edges,
                affected_cluster_ids=_clusters_holding(run.indexes, ids),
                # Whoever perceives the step may learn something about what it changed.
                affected_matrix_cells=[
                    MatrixCellRef(holder_id=who, fact_id=fid)
                    for who in sorted(result.delivered_channels)
                    for fid in sorted(at_stake)
                ],
                source_spans=[
                    GroundedSpanDTO(
                        record_id=nid,
                        span_status="hypothetical_witness",
                        plain_english_why="A move the checker found, not something the manuscript says happened.",
                    )
                    for nid in nodes[:1]
                ],
            )
        )
    return steps


def _manifest(run: _Run) -> VerificationManifest:
    body = {
        "projection": run.scenario.projection,
        "scenario_spec_sha256": _sha(run.scenario.model_dump(mode="json")),
        "expected_obligation_defs": tuple(
            (c.id, c.formal_spec.confirmed_rule_sha256) for c in run.active  # type: ignore[union-attr]
        ),
        "compiled_program_sha256": hashlib.sha256(run.program.encode()).hexdigest(),
    }
    digest = _sha(
        [
            {k: v.model_dump(mode="json") if isinstance(v, BaseModel) else v for k, v in body.items()},
            asp.COMPILER_VERSION,
            run.pack.pack_id,
            run.pack.version,
        ]
    )
    return VerificationManifest(manifest_sha256=digest, **body)


def _caveat(run: _Run) -> ScopeCaveat:
    kind = run.scenario.check_kind
    note = [*run.notes]
    if _question_family(kind) == "play":
        note.insert(0, f"Covers at most {run.scenario.horizon} steps and only the modeled actions.")
    if run.unchecked:
        names = ", ".join(_label(run.projected, cid) for cid in sorted(run.unchecked))
        note.append(f"Other formal rules in scope were not checked by this run: {names}.")
    if run.conditional:
        note.append("Conditional on the chosen scope and assumptions; it can change when more of the story is included.")
    return ScopeCaveat(
        cluster_ids=list(dict.fromkeys(run.cluster_ids)),
        merged_due_to_deps=run.added,
        horizon=run.scenario.horizon,
        external_port_assumptions=run.assumptions,
        is_conditional_scope=run.conditional,
        excludes_arithmetic=kind != "arithmetic_consistency",
        unformalized_constraint_ids=sorted(run.unformalized),
        suspended_constraint_ids=sorted(run.suspended),
        note=" ".join(note),
    )


def _verify_manifest_obligations(
    run: _Run,
    manifest: VerificationManifest,
    *,
    goal: tuple[FluentKey, str] | None = None,
    arithmetic_rules: Mapping[str, Sequence[Any]] | None = None,
) -> None:
    """Independently check before solving that the compiled program carries every confirmed rule's real encoding."""
    if manifest.compiled_program_sha256 != hashlib.sha256(run.program.encode()).hexdigest():
        raise _Stop("manifest_error", "Compiled program digest does not match the verification manifest.")
    expected = tuple((c.id, c.formal_spec.confirmed_rule_sha256) for c in run.active)  # type: ignore[union-attr]
    if manifest.expected_obligation_defs != expected:
        raise _Stop("manifest_error", "Manifest obligation definitions do not match active confirmed rules.")

    lines = set(run.program.split("\n"))
    kind = run.scenario.check_kind

    if kind == "arithmetic_consistency":
        missing = [
            c.id
            for c in run.active
            if arithmetic_rules is None
            or c.id not in arithmetic_rules
            or c.id not in lines
            or (c.formal_spec.template_id == "arith.resource_conservation" and not arithmetic_rules[c.id])  # type: ignore[union-attr]
        ]
        if missing:
            raise _Stop("manifest_error", f"Confirmed rules missing from the compiled check: {', '.join(missing)}.")
        return

    missing: list[str] = []
    for c in run.active:
        spec = c.formal_spec
        assert spec is not None
        cid = asp.quote(c.id)
        sha = asp.quote(spec.confirmed_rule_sha256)
        ok = f"obligation({cid},{sha})." in lines
        slots = spec.slot_bindings
        if ok and spec.template_id == "core4.locked_door":
            a, b = sorted((slots["side_a"], slots["side_b"]))
            door = asp.key_term(("door", a, b))
            has_key = f'derived(("has_key",X,{asp.quote(a)},{asp.quote(b)}),T-1)'
            moved = f'step(T), does(X,T), assign({door},V,T), V != "locked"'
            required = {
                f'locked_obligation({cid},0) :- holds({door},"locked",0).',
                f'locked_obligation({cid},T) :- step(T), holds({door},"locked",T), not holds({door},"locked",T-1).',
                f"locked_obligation({cid},T) :- step(T), locked_obligation({cid},T-1), not authorized_unlock({cid},T).",
                f"authorized_unlock({cid},T) :- {moved}, {has_key}.",
                f'violated({cid},T) :- step(T), locked_obligation({cid},T), holds({door},"open",T).',
                *(
                    f"authorized_unlock({cid},T) :- {moved}, X == {asp.quote(who)}."
                    for who in asp.exempt_ids(c, run.projected)
                ),
            }
            ok = required <= lines
            if ok and kind == "exploit_hunt" and c.id == run.scenario.goal_or_violation_id:
                ok = f"hit(T) :- violated({cid},T)." in lines
        elif ok and spec.template_id == "story.chekhov_closure":
            for th in asp.closure_threads(slots, run.projected):
                t = asp.quote(th.id)
                deadline = asp.thread_deadline(slots, th)
                window = run.scenario.horizon if deadline is None else deadline
                if (
                    f"violated({cid},{window}) :- planted({cid},{t},T0), not resolved({cid},{t},T0)." not in lines
                    or not any(ln.startswith(f"planted({cid},{t},T0) :- ") for ln in lines)
                    or not any(ln.startswith(f"resolved({cid},{t},T0) :- ") for ln in lines)
                    or (deadline is not None and not any(ln.startswith(f"violated({cid},T0) :- ") for ln in lines))
                ):
                    ok = False
                    break
            if ok and kind == "chekhov_closure" and c.id == run.scenario.goal_or_violation_id:
                ok = f":- not violated({cid},_)." in lines
        elif ok and spec.template_id == "mystery.deduction":
            known = ", ".join(f"clue({asp.quote(f)})" for f in slots["clues"])
            required = {f"cleared({cid},{asp.quote(who)}) :- {known}." for who in slots["cleared"]}
            required.add(":- culprit(C), cleared(_,C).")
            ok = required <= lines
        if not ok:
            missing.append(c.id)

    if kind == "reachability" and goal is not None:
        decl = run.pack.fluent(goal[0][0])
        if decl is not None and decl.value == "bool" and goal[1] == "false":
            expected_hit = f'hit(T) :- step(T), not holds({asp.key_term(goal[0])},"true",T).'
        else:
            expected_hit = f"hit(T) :- step(T), holds({asp.key_term(goal[0])},{asp.quote(goal[1])},T)."
        if expected_hit not in lines:
            raise _Stop("manifest_error", "Reachability goal encoding missing from the compiled check.")

    if missing:
        raise _Stop("manifest_error", f"Confirmed rules missing from the compiled check: {', '.join(missing)}.")


def verify(
    store: KBStore,
    scenario: ScenarioSpec,
    *,
    pack: DomainPack = CORE4_ROOM,
    cluster_ids: Sequence[str] = (),
) -> VerificationResult:
    """Answer one scenario. Without `cluster_ids` the scope is the whole projected snapshot.

    Cluster IDs are the ones `clusters.list_clusters` returns, and may come from several lenses.
    """
    began = time.monotonic()
    projection = scenario.projection
    empty = Snapshot(branch_id=projection.branch_id, frontier=projection.frontier)
    run = _Run(
        scenario=scenario,
        pack=pack,
        graph=ProjectedGraph(projection, empty, pack=getattr(store, "pack", "fiction")),
        authoritative=empty,
        cluster_ids=tuple(cluster_ids),
        deadline=began + scenario.solver_timeout_s,
    )
    outcome: dict[str, Any]
    try:
        try:
            graph = project_graph(store, projection)
        except ClusterError as exc:
            raise _Stop("manifest_error", exc.message) from None
        if (
            projection.projection_mode == "author"
            and projection.as_of_fabula_story is None
            and projection.as_of_syuzhet_page is None
            and projection.max_content_rating is None
        ):
            authoritative = graph.snap
        else:
            authoritative = store.snapshot(
                QueryContext(
                    branch_id=projection.branch_id,
                    as_of_frontier=projection.frontier,
                    include_tentative=projection.include_tentative,
                )
            )
        run.graph = graph
        run.authoritative = authoritative
        outcome = _check(run)
    except _Stop as stop:
        outcome = {"status": "INCONCLUSIVE", "inconclusive_reason": stop.reason, "summary_plain_english": stop.summary}
    manifest = run.manifest or _manifest(run)
    return VerificationResult(
        **{
            "optimal_witness_proven": False,
            **outcome,
            "run_id": f"formal-{manifest.manifest_sha256[:16]}",
            "check_kind": scenario.check_kind,
            "backend": "z3" if scenario.check_kind == "arithmetic_consistency" else "clingo",
            "manifest_sha256": manifest.manifest_sha256,
            "projection": projection,
            "scope_caveat": _caveat(run),
            "elapsed_ms": int((time.monotonic() - began) * 1000),
        }
    )


def _check(run: _Run) -> dict[str, Any]:
    kind, goal_id = run.scenario.check_kind, run.scenario.goal_or_violation_id
    if kind == "culprit_uniqueness":
        return _check_culprit(run)
    if kind == "arithmetic_consistency":
        return _check_arithmetic(run)
    _select_scope(run)
    _resolve_scenario(run)
    _keep_fresh_rules(run)

    horizon = run.scenario.horizon
    # Slots and events are read as of the projection, so a rule cannot use what it hides.
    run.obligations = [asp.compile_obligation(c, run.projected, horizon) for c in run.active]
    target, goal = None, None
    if kind == "reachability":
        key, value = goal = _parse_goal(run, goal_id)
        wanted = f"{key[0]} ({', '.join(_label(run.projected, x) for x in key[1:])}) = {_label(run.projected, value)}"
        question = asp.goal_query(goal, run.pack)
    else:
        target = _target(run, goal_id, kind)
        question = asp.exploit_query(target) if kind == "exploit_hunt" else asp.closure_query(target)
    try:
        dynamics = asp.compile_dynamics(run.scenario, run.pack)
    except asp.CompileBoundExceeded as exc:
        raise _Stop("bound_exceeded", f"{exc}.") from exc
    world = asp.with_obligations(dynamics, run.obligations)
    run.program = f"{world}\n{question}"
    run.manifest = _manifest(run)
    _verify_manifest_obligations(run, run.manifest, goal=goal)

    answer = _solve(run.program, run)
    if answer.sat:
        steps = _trace(run, answer.atoms, target)
        if target is None:
            status, summary = "PASS", f"{wanted} can be reached in {_count(len(steps), 'step')}."
        else:
            gloss = next(c for c in run.active if c.id == goal_id).formal_spec.plain_english_gloss  # type: ignore[union-attr]
            status, summary = "FAIL", f"Broken in {_count(len(steps), 'step')}: {gloss}"
        return {"status": status, "summary_plain_english": summary, "witness_steps": steps,
                "optimal_witness_proven": answer.proven}

    if target is None or not _exercised(run, world, target):
        if not _solve(world, run).sat:
            raise _Stop("base_inconsistent", "The start state contradicts itself, so nothing can happen in it.")
        if target is not None:
            raise _Stop("not_exercised", f"Nothing can touch what the rule is about within {horizon} steps, "
                                         "so finding no violation says nothing.")
        return {"status": "UNREACHABLE", "summary_plain_english": f"{wanted} cannot be reached in {_count(horizon, 'step')}."}
    return {"status": "PASS", "summary_plain_english": f"No violation exists within {horizon} steps."}


def _keep_fresh_rules(run: _Run) -> None:
    """Stop on a rule that needs confirming again, then set aside the ones another check covers."""
    for c in run.active:
        if is_formal_spec_stale(c, run.authoritative):
            raise _Stop("stale_or_missing_formal_spec",
                        f'"{c.name}" ({c.id}) changed after its formal rule was confirmed. Confirm it again.')
    family = _question_family(run.scenario.check_kind)
    _set_aside(run, {c.id for c in run.active if _question_family(_rule_kind(c)) != family})


def _set_aside(run: _Run, ids: set[str]) -> None:
    run.unchecked.extend(ids)
    run.active = [c for c in run.active if c.id not in ids]


def _reads_the_record(run: _Run, *domains: str) -> None:
    """These checks read the story as it stands, so an action or assumption would be ignored."""
    spec = run.scenario
    if spec.allowed_action_schemas or spec.initial_fluents or set(spec.domains) - set(domains):
        raise _Stop("manifest_error", f"A {spec.check_kind} check takes no actions, assumed start or extra domains.")
    run.assumptions.extend(spec.external_assumptions)


# ---------------------------------------------------------------------------
# Whodunit
# ---------------------------------------------------------------------------


def _check_culprit(run: _Run) -> dict[str, Any]:
    """Can a reader at this page name the culprit, from what they have been told straight?"""
    snap, crime, page = run.projected, run.scenario.goal_or_violation_id, run.scenario.projection.as_of_syuzhet_page
    if run.scenario.projection.projection_mode != "reader" or page is None:
        raise _Stop("manifest_error", "A fair-play check needs the reader's view up to a page.")
    _reads_the_record(run, "Char")
    if not isinstance(snap.nodes.get(crime), Event):
        raise _Stop("manifest_error", f"{crime} is not an event the reader has seen.")
    suspects = sorted(set(run.scenario.domains.get("Char", ())))
    if not suspects:
        raise _Stop("base_inconsistent", "No suspects are declared, so nobody could have done it.")
    if unseen := [s for s in suspects if not isinstance(snap.nodes.get(s), Char)]:
        raise _Stop("manifest_error", f"Not a character the reader has met: {', '.join(unseen)}.")
    if len(suspects) > MAX_NODES_PER_SCOPE:
        raise _Stop("bound_exceeded", f"A check takes at most {MAX_NODES_PER_SCOPE} suspects.")

    _select_scope(run)
    _keep_fresh_rules(run)
    # A deduction the reader only got from an unreliable telling cannot be relied on either.
    include_undated = run.scenario.projection.include_undated_reveals
    mentioned = {r.target for r in snap.reader_assertions.values()}
    doubtful = mentioned - asp.confirmed_ids(snap, page, include_undated_reveals=include_undated)
    _set_aside(run, {c.id for c in run.active
                     if c.formal_spec.slot_bindings["crime"] != crime or c.id in doubtful})  # type: ignore[union-attr]
    clues = asp.confirmed_clues(run.active, snap, page, include_undated_reveals=include_undated)
    run.obligations = [asp.compile_obligation(c, snap, run.scenario.horizon) for c in run.active]

    base = asp.culprit_base(suspects)
    if not _solve(base, run).sat:
        raise _Stop("base_inconsistent", "The suspects contradict each other before any clue is read.")
    world = asp.with_obligations(base, run.obligations)
    run.program = asp.with_clues(world, clues)
    run.manifest = _manifest(run)
    _verify_manifest_obligations(run, run.manifest)
    run.notes.append(f"Only the {_count(len(suspects), 'declared suspect')} were considered.")

    found = _culprits(run.program, run)
    names = [_label(snap, c) for c in found]
    known = f"{_count(len(clues), 'confirmed clue')} by page {page}"
    if not found:
        return {"status": "UNSAT", "summary_plain_english": f"No suspect fits all confirmed reader clues ({known})."}
    if len(found) == 2:
        apart = asp.telling_facts(run.active, snap, found) & {n.id for n in snap.nodes.values() if isinstance(n, Fact)}
        return {
            "status": "AMBIGUOUS",
            "summary_plain_english": f"At least two suspects fit: {names[0]} and {names[1]} ({known}).",
            "culprit_diff": CulpritComparison(
                culprit_a_id=found[0],
                culprit_b_id=found[1],
                shared_clue_ids=clues,
                differentiating_facts=sorted(apart - set(clues)),
            ),
        }

    redundant, incomplete = [], False
    for clue in clues:
        try:
            if _culprits(asp.with_clues(world, [c for c in clues if c != clue]), run) == found:
                redundant.append(clue)
        except _Stop:
            incomplete = True
    if len(suspects) == 1:
        run.notes.append("With one suspect the answer is settled before any clue.")
    if len(redundant) > 1:
        run.notes.append("Each redundant clue can go on its own; dropping several at once may not be safe.")
    return {
        "status": "PASS",
        "summary_plain_english": f"Only {names[0]} fits ({known}).",
        "redundant_clue_ids": redundant,
        "incomplete_clue_necessity": incomplete,
    }


# ---------------------------------------------------------------------------
# Arithmetic
# ---------------------------------------------------------------------------


def _check_arithmetic(run: _Run) -> dict[str, Any]:
    """Can every travel-time and resource rule in scope hold at once, given the recorded story?"""
    from . import z3_sidecar as z3

    goal_id = run.scenario.goal_or_violation_id
    _reads_the_record(run)
    _select_scope(run)
    _keep_fresh_rules(run)
    if all(c.id != goal_id for c in run.active):
        raise _Stop("stale_or_missing_formal_spec", f"{goal_id} has no active arithmetic rule in this scope.")
    problem = z3.compile_arithmetic(run.projected, run.nodes, run.active)
    run.program = problem.text()
    run.manifest = _manifest(run)
    _verify_manifest_obligations(run, run.manifest, arithmetic_rules=problem.rules)
    left = run.deadline - time.monotonic()
    if left <= 0:
        raise _Stop("timeout", "The solver ran out of time.")
    answer = z3.solve(problem, timeout_s=left, memory_mb=run.scenario.grounding_rss_limit_mb)
    if answer.outcome == "timeout":
        raise _Stop("timeout", "The solver ran out of time.")
    if answer.outcome == "out_of_memory":
        raise _Stop("bound_exceeded", f"The check needs more than {run.scenario.grounding_rss_limit_mb} MB.")
    if answer.outcome == "base_unsat":
        raise _Stop("base_inconsistent", "The recorded times and amounts contradict each other before any rule applies.")
    if answer.outcome == "unsat":
        glosses = {c.id: c.formal_spec.plain_english_gloss for c in run.active}  # type: ignore[union-attr]
        blame = " ".join(glosses[cid] for cid in answer.core)
        lead = "This rule cannot hold" if len(answer.core) == 1 else "These rules cannot all hold"
        return {"status": "UNSAT", "summary_plain_english": f"{lead}: {blame}", "unsat_core_rule_ids": list(answer.core)}
    if not problem.rules[goal_id]:
        raise _Stop("not_exercised", f"Nobody in scope is seen at both ends of what {goal_id} covers, "
                                     "so meeting it says nothing.")
    return {"status": "PASS",
            "summary_plain_english": f"The recorded story fits {_count(len(run.active), 'arithmetic rule')}."}


def _exercised(run: _Run, world: str, target: asp.Obligation) -> bool:
    """Whether some legal move touches what the rule is about.

    A lock nobody can open legally leaves no such move even when the repair is right. So if the
    door starts locked, ask again with it merely closed: the door must still be a working one.
    """
    query = asp.exercise_query(target)
    if _solve(f"{world}\n{query}", run).sat:
        return True
    start = dict(run.scenario.initial_fluents)
    locked = [format_key(k) for k in target.watched if start.get(format_key(k)) == "locked"]
    if not locked or not _solve(world, run).sat:
        return False
    fluents = tuple((k, "closed" if k in locked else v) for k, v in run.scenario.initial_fluents)
    control = asp.compile_dynamics(run.scenario.model_copy(update={"initial_fluents": fluents}), run.pack)
    if not _solve(f"{asp.with_obligations(control, run.obligations)}\n{query}", run).sat:
        return False
    run.notes.append("Nobody in scope can legally move this lock; the door was shown to work by starting it closed.")
    return True


def _target(run: _Run, constraint_id: str, kind: str) -> asp.Obligation:
    """The obligation being checked, once the horizon is known to be long enough to judge it."""
    constraint = next((c for c in run.active if c.id == constraint_id), None)
    if constraint is None:
        raise _Stop("stale_or_missing_formal_spec", f"{constraint_id} has no active formal rule in this scope.")
    spec = constraint.formal_spec
    if RULE_TEMPLATES[spec.template_id].check_kind != kind:  # type: ignore[union-attr]
        raise _Stop("manifest_error", f"{constraint_id} is not a {kind} rule.")
    run.unchecked.extend(c.id for c in run.active if c.id != constraint_id)
    horizon = run.scenario.horizon
    if kind == "chekhov_closure":
        for th in asp.closure_threads(spec.slot_bindings, run.projected):  # type: ignore[union-attr]
            deadline = asp.thread_deadline(spec.slot_bindings, th)  # type: ignore[union-attr]
            if deadline is not None and deadline > horizon:
                raise _Stop("bound_exceeded", f'"{_label(run.projected, th.id)}" is due by step {deadline}, past the {horizon} steps checked.')
            for ref in (th.setup_event_id, th.payoff_event_id):
                event = run.projected.nodes.get(ref) if ref else None
                if not isinstance(event, Event):
                    continue
                if event.t_story is None:
                    raise _Stop("manifest_error", f"{event.id} has no story time, so {th.id} cannot be placed.")
                late_payoff = ref == th.payoff_event_id and deadline is not None
                if not 0 <= event.t_story <= horizon and not (late_payoff and event.t_story > horizon):
                    raise _Stop("bound_exceeded", f"{event.id} falls outside the {horizon} steps checked.")
    return next(o for o in run.obligations if o.constraint_id == constraint_id)


def _parse_goal(run: _Run, text: str) -> tuple[FluentKey, str]:
    key_text, _, value = text.partition("=")
    try:
        key = parse_key(key_text)
    except ValueError as exc:
        raise _Stop("manifest_error", f"{exc}.") from exc
    key = _checked_fluent(run, key, value, run.scenario.domains)
    start_values: dict[FluentKey, set[str]] = {}
    for k_text, v in run.scenario.initial_fluents:
        start_values.setdefault(parse_key(k_text), set()).add(v)
    if len(start_values.get(key, ())) <= 1:
        start_map = {k: next(iter(vs)) for k, vs in start_values.items() if len(vs) == 1}
        if run.pack.fluent_value(start_map, key) == value:
            raise _Stop("not_exercised", f"{text} already holds at the start, so reaching it shows nothing.")
    return key, value


# ---------------------------------------------------------------------------
# Blast radius of a rule change
# ---------------------------------------------------------------------------


class RecheckDiff(_StrictModel):
    scenario_id: str
    before: VerificationResult
    after: VerificationResult


class RuleChangePreview(_StrictModel):
    """What a set of writes would do, worked out on a copy. Confirm it against `base_frontier`."""

    branch_id: str
    base_frontier: str
    would_commit: bool
    errors: tuple[Diagnostic, ...] = ()
    stale_dependencies: tuple[Diagnostic, ...] = ()
    reopenable_branches: tuple[Diagnostic, ...] = ()
    newly_stale_rule_ids: tuple[str, ...] = ()
    dropped_rule_ids: tuple[str, ...] = ()
    affected_cluster_ids: tuple[str, ...] = ()
    rechecks: tuple[RecheckDiff, ...] = ()
    boundary_note: str = (
        "Tracked: records linked by dependency or closure, and confirmed formal rules. Not tracked: prose "
        "and soft norms that rely on this without a link. A person has to look for those."
    )


def _active_rules(snapshot: Snapshot) -> set[str]:
    return {
        n.id
        for n in snapshot.nodes.values()
        if isinstance(n, Constraint) and n.formal_spec is not None and n.formal_spec.state == "active"
    }


def preview_rule_change(
    store: KBStore,
    branch_id: str,
    candidate_ops: Iterable[WriteOp],
    *,
    ctx: CommitContext | None = None,
    rechecks: Sequence[ScenarioSpec] = (),
    pack: DomainPack = CORE4_ROOM,
) -> RuleChangePreview:
    """Commit `candidate_ops` to a throwaway copy and report what they would disturb.

    `ctx` is the trust the real commit would have. Each scenario in `rechecks` runs before and after.
    """
    ctx = (ctx or CommitContext(max_provenance="author_stated")).model_copy(update={"branch_id": branch_id})
    base_frontier = store.head_frontier(branch_id)
    if ctx.expected_frontier not in (None, base_frontier):
        err = Diagnostic(
            rule_id="FRONTIER_CONFLICT",
            code="frontier-conflict",
            severity="error",
            subject_id=branch_id,
            message="Branch head changed",
            advice=f"Read {branch_id} again at {base_frontier!r} and rebuild the preview",
        )
        return RuleChangePreview(
            branch_id=branch_id,
            base_frontier=base_frontier,
            would_commit=False,
            errors=(err,),
        )
    scratch_ctx = ctx.model_copy(update={"expected_frontier": None})
    with tempfile.TemporaryDirectory(prefix="iceberg-preview-") as tmpdir:
        main_path = Path(tmpdir) / "main.loro"
        main_path.write_bytes(store.export_loro_bytes("main"))
        if branch_id != "main":
            br_path = _branch_directory(main_path) / f"{branch_id}.loro"
            br_path.parent.mkdir(parents=True, exist_ok=True)
            br_path.write_bytes(store.export_loro_bytes(branch_id))
        with LoroKBStore(main_path, pack=store.pack) as candidate:
            result = candidate.commit(WriteOpBatch(ops=tuple(candidate_ops)), scratch_ctx)
            warnings = result.validation.warnings
            already = {
                (d.rule_id, d.subject_id)
                for d in validate_raw_maps(
                    store.raw_maps(branch_id, as_of_frontier=base_frontier), pack=store.pack
                ).warnings
            }
            base = {
                "branch_id": branch_id,
                "base_frontier": base_frontier,
                "would_commit": result.ok,
                "errors": result.validation.new_errors,
                "stale_dependencies": tuple(d for d in warnings if d.rule_id == "R7_STALE_DEPENDENCY"),
                "reopenable_branches": tuple(
                    d for d in warnings if d.rule_id == "R7_REOPENABLE_BRANCH" and (d.rule_id, d.subject_id) not in already
                ),
            }
            if not result.ok:
                return RuleChangePreview(**base)
            before = store.snapshot(QueryContext(branch_id=branch_id, as_of_frontier=base_frontier))
            after = candidate.snapshot(QueryContext(branch_id=branch_id, as_of_frontier=result.frontier))
            newly_stale = stale_rule_ids(after) - stale_rule_ids(before)
            dropped = _active_rules(before) - _active_rules(after)
            disturbed = newly_stale | dropped | {
                d.subject_id for d in (*base["stale_dependencies"], *base["reopenable_branches"])
            }
            diffs = []
            for spec in rechecks:
                moved = spec.projection.model_copy(update={"frontier": result.frontier})
                diffs.append(
                    RecheckDiff(
                        scenario_id=spec.scenario_id,
                        before=verify(store, spec, pack=pack),
                        after=verify(candidate, spec.model_copy(update={"projection": moved}), pack=pack),
                    )
                )
            # A rule belongs to no place itself, so point at the clusters that hold what it is about.
            rules = [n for n in before.nodes.values() if isinstance(n, Constraint) and n.id in disturbed]
            touched = disturbed.union(*(_rule_inputs(c, before) for c in rules))
            graph = ProjectedGraph(
                ProjectionKey(branch_id=branch_id, frontier=base_frontier, projection_mode="author"),
                before,
                pack=store.pack,
            )
            return RuleChangePreview(
                **base,
                newly_stale_rule_ids=tuple(sorted(newly_stale)),
                dropped_rule_ids=tuple(sorted(dropped)),
                affected_cluster_ids=tuple(_clusters_holding((index_graph(graph, lens) for lens in LENSES), touched)),
                rechecks=tuple(diffs),
            )
