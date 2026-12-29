"""Bounded typed slice APIs over GraphKB with unified QueryContext enforcement."""

from __future__ import annotations

from collections import defaultdict, deque
from collections.abc import Iterable, Iterator
from dataclasses import dataclass, field, replace

from .dsl import ParsedDSL, render_dsl
from .ids import normalize_id
from .schema import (
    BeliefAssertion,
    Char,
    DeliveryRecord,
    EdgeAssertion,
    Node,
    Object,
    Place,
    QueryContext,
    ReaderAssertion,
    Record,
    SignalAssertion,
    Snapshot,
    Thread,
)
from .store import KBStore

MAX_HOPS_CAP = 4
DEFAULT_LIMIT = 15


def _validate_bounds(limit: int, max_hops: int | None = None) -> None:
    if type(limit) is not int or not 1 <= limit <= DEFAULT_LIMIT:
        raise ValueError(f"limit must be in [1, {DEFAULT_LIMIT}], got {limit}")
    if max_hops is not None and (type(max_hops) is not int or not 0 <= max_hops <= MAX_HOPS_CAP):
        raise ValueError(f"max_hops must be in [0, {MAX_HOPS_CAP}], got {max_hops}")


@dataclass(frozen=True)
class SliceResult:
    """Bounded read projection that renders directly to canonical Layer 1 Line-DSL."""

    ctx: QueryContext
    nodes: dict[str, Node] = field(default_factory=dict)
    edges: dict[str, EdgeAssertion] = field(default_factory=dict)
    deliveries: dict[str, DeliveryRecord] = field(default_factory=dict)
    beliefs: dict[str, BeliefAssertion] = field(default_factory=dict)
    reader_assertions: dict[str, ReaderAssertion] = field(default_factory=dict)
    truncated: bool = False
    signals: dict[str, SignalAssertion] = field(default_factory=dict)

    def to_dsl(self) -> str:
        return render_dsl(
            ParsedDSL(
                nodes=self.nodes,
                edges=self.edges,
                deliveries=self.deliveries,
                beliefs=self.beliefs,
                reader_assertions=self.reader_assertions,
                signals=self.signals,
            )
        )


def _closed_door_pairs(snap: Snapshot) -> set[tuple[str, str]]:
    blocked: set[tuple[str, str]] = set()
    for e in snap.edges.values():
        if e.rel == "connected_to" and e.props.get("door") in ("closed", "locked"):
            blocked.add((e.src, e.dst))
            blocked.add((e.dst, e.src))
    return blocked


def _lookup(snap: Snapshot, rid: str) -> Record | None:
    return (snap.nodes.get(rid) or snap.edges.get(rid) or snap.deliveries.get(rid)
            or snap.beliefs.get(rid) or snap.reader_assertions.get(rid) or snap.signals.get(rid))


def _snap_ctx(store: KBStore, ctx: QueryContext | None) -> tuple[QueryContext, Snapshot]:
    q = ctx or QueryContext()
    snap = store.snapshot(q)
    return q.model_copy(update={"as_of_frontier": snap.frontier}), snap


def _bounded(ctx: QueryContext, limit: int, records: Iterable[Record]) -> SliceResult:
    result = SliceResult(ctx)
    seen: set[str] = set()
    for rec in records:
        if rec.id in seen:
            continue
        if len(seen) == limit:
            return replace(result, truncated=True)
        seen.add(rec.id)
        if isinstance(rec, EdgeAssertion):
            result.edges[rec.id] = rec
        elif isinstance(rec, DeliveryRecord):
            result.deliveries[rec.id] = rec
        elif isinstance(rec, BeliefAssertion):
            result.beliefs[rec.id] = rec
        elif isinstance(rec, ReaderAssertion):
            result.reader_assertions[rec.id] = rec
        elif isinstance(rec, SignalAssertion):
            result.signals[rec.id] = rec
        else:
            result.nodes[rec.id] = rec
    return result


def what_knows(
    store: KBStore,
    char_id: str,
    ctx: QueryContext | None = None,
    *,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    _validate_bounds(limit)
    q, snap = _snap_ctx(store, ctx)
    cid = normalize_id(char_id)
    actor = snap.nodes.get(cid)
    if not isinstance(actor, Char):
        return SliceResult(q)

    def observations() -> Iterator[Record]:
        yield actor
        yield from sorted(
            (d for d in snap.deliveries.values() if d.recipient_id == cid),
            key=lambda d: (d.t_story is not None, d.t_story or 0, d.seq, d.id),
            reverse=True,
        )
        yield from sorted((b for b in snap.beliefs.values() if b.holder == cid), key=lambda b: b.id)

        # Project the same public fields as Core 4, not the author's complete records.
        edges = sorted(snap.edges.values(), key=lambda e: e.id)
        blocked = _closed_door_pairs(snap)
        current: set[str] = set()
        for e in edges:
            if e.rel == "located_at" and e.src == cid:
                place = snap.nodes.get(e.dst)
                if isinstance(place, Place):
                    current.add(place.id)
                    yield Place(id=place.id, name=place.name, description=place.description)
                    yield EdgeAssertion(id=e.id, src=e.src, rel=e.rel, dst=e.dst)

        visible = set(current)
        for e in edges:
            if e.rel == "connected_to" and (e.src in current or e.dst in current):
                other = e.dst if e.src in current else e.src
            elif e.rel == "sightline_to" and e.src in current and (e.src, e.dst) not in blocked:
                other = e.dst
            else:
                continue
            place = snap.nodes.get(other)
            if isinstance(place, Place):
                if e.rel == "sightline_to":
                    visible.add(other)
                yield Place(id=place.id, name=place.name)
                props = {"door": e.props["door"]} if e.rel == "connected_to" and "door" in e.props else {}
                yield EdgeAssertion(id=e.id, src=e.src, rel=e.rel, dst=e.dst, props=props)

        held = {e.dst for e in edges if e.rel == "holds" and e.src == cid}
        objects = set(held)
        for e in edges:
            if e.rel != "located_at" or e.dst not in visible or e.src == cid:
                continue
            who = snap.nodes.get(e.src)
            if isinstance(who, Char) and who.lifecycle not in ("absent", "unborn"):
                yield Char(id=who.id, name=who.name)
            elif isinstance(who, Object) and (not who.concealed or who.id in held):
                objects.add(who.id)
                yield Object(id=who.id, name=who.name, description=who.description)
            else:
                continue
            yield EdgeAssertion(id=e.id, src=e.src, rel=e.rel, dst=e.dst)
        for e in edges:
            if e.rel == "holds" and e.dst in objects and isinstance(snap.nodes.get(e.src), Char):
                obj = snap.nodes.get(e.dst)
                if isinstance(obj, Object):
                    yield Object(id=obj.id, name=obj.name, description=obj.description)
                    yield EdgeAssertion(id=e.id, src=e.src, rel=e.rel, dst=e.dst)

    return _bounded(q, limit, observations())


def sightlines(
    store: KBStore,
    place_id: str,
    ctx: QueryContext | None = None,
    *,
    max_hops: int = 2,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    _validate_bounds(limit, max_hops)
    q, snap = _snap_ctx(store, ctx)
    pid = normalize_id(place_id)
    if not isinstance(snap.nodes.get(pid), Place):
        return SliceResult(q)

    def paths() -> Iterator[Record]:
        yield snap.nodes[pid]
        blocked = _closed_door_pairs(snap)
        outgoing: dict[str, list[EdgeAssertion]] = defaultdict(list)
        doors = []
        for e in sorted(snap.edges.values(), key=lambda e: e.id):
            if e.rel == "connected_to":
                doors.append(e)
            elif e.rel == "sound_bleeds_to" or (e.rel == "sightline_to" and (e.src, e.dst) not in blocked):
                outgoing[e.src].append(e)
        seen = {pid}
        queue = deque([(pid, 0)])
        while queue:
            cur, depth = queue.popleft()
            if depth >= max_hops:
                continue
            for e in outgoing[cur]:
                dest = snap.nodes.get(e.dst)
                if not isinstance(dest, Place):
                    continue
                yield e
                if dest.id not in seen:
                    yield dest
                    seen.add(dest.id)
                    queue.append((dest.id, depth + 1))
        yield from (e for e in doors if e.src in seen and e.dst in seen)

    return _bounded(q, limit, paths())


def open_setups(
    store: KBStore,
    ctx: QueryContext | None = None,
    *,
    statuses: tuple[str, ...] = ("planted", "open", "advanced", "blocked"),
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    _validate_bounds(limit)
    q, snap = _snap_ctx(store, ctx)

    def unresolved() -> Iterator[Record]:
        paid = {(e.dst, e.src) for e in snap.edges.values() if e.rel == "payoff_for" and e.src in snap.nodes}
        resolved = set()
        for n in sorted(snap.nodes.values(), key=lambda n: n.id):
            if isinstance(n, Thread) and n.view == "D":
                if n.status == "resolved":
                    resolved.add(n.setup_event_id)
                if n.status in statuses:
                    yield n
        for e in sorted(snap.edges.values(), key=lambda e: e.id):
            if (e.rel == "foreshadows" and e.src in snap.nodes and e.src not in resolved
                    and (e.src, e.dst) not in paid):
                yield e
                yield snap.nodes[e.src]

    return _bounded(q, limit, unresolved())


def reader_knows(
    store: KBStore,
    ctx: QueryContext | None = None,
    *,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    _validate_bounds(limit)
    q, snap = _snap_ctx(store, ctx)

    def reveals() -> Iterator[Record]:
        disclosed = [r for r in snap.reader_assertions.values() if r.exposure != "withheld"]
        for r in sorted(disclosed, key=lambda r: (r.revealed_at_page is None, r.revealed_at_page or 0, r.id)):
            yield r
            if target := _lookup(snap, r.target):
                yield target

    return _bounded(q, limit, reveals())


type Links = dict[str, list[tuple[str, EdgeAssertion | None]]]


def dependency_links(snap: Snapshot, *, forward: bool) -> Links:
    """Each record's direct dependents (`forward`) or dependencies."""
    links: Links = defaultdict(list)

    def link(parent: str | None, child: str, edge: EdgeAssertion | None = None) -> None:
        if parent is not None:
            src, dst = (parent, child) if forward else (child, parent)
            links[src].append((dst, edge))

    for e in sorted(snap.edges.values(), key=lambda e: e.id):
        if e.rel in ("caused_by", "depends_on", "payoff_for"):
            link(e.dst, e.src, e)
        elif e.rel in ("enables", "foreshadows"):
            link(e.src, e.dst, e)
    for b in sorted(snap.beliefs.values(), key=lambda b: b.id):
        for ref in (b.target, b.source_event, b.delivery_id):
            link(ref, b.id)
    for d in sorted(snap.deliveries.values(), key=lambda d: d.id):
        link(d.event_id, d.id)
        link(d.fact_id, d.id)
    for r in sorted(snap.reader_assertions.values(), key=lambda r: r.id):
        link(r.target, r.id)
    for s in sorted(snap.signals.values(), key=lambda s: s.id):
        link(s.target, s.id)
    for n in sorted(snap.nodes.values(), key=lambda n: n.id):
        if isinstance(n, Thread):
            link(n.setup_event_id, n.id)
            link(n.payoff_event_id, n.id)
            link(n.parent_id, n.id)
            for ref in n.closed_by:
                link(ref, n.id)
    return links


def trace_snapshot(
    snap: Snapshot,
    target_id: str,
    links: Links,
    ctx: QueryContext | None = None,
    *,
    max_hops: int = MAX_HOPS_CAP,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    """Follow `links` from one record of a snapshot that is already loaded."""
    _validate_bounds(limit, max_hops)
    q = ctx or QueryContext(branch_id=snap.branch_id, as_of_frontier=snap.frontier)
    root = _lookup(snap, normalize_id(target_id))
    if root is None:
        return SliceResult(q)

    def walk() -> Iterator[Record]:
        yield root
        seen = {root.id}
        queue = deque([(root.id, 0)])
        while queue:
            cur, depth = queue.popleft()
            if depth >= max_hops:
                continue
            for dst, edge in links.get(cur, ()):
                target = _lookup(snap, dst)
                if target is None:
                    continue
                if dst not in seen:
                    yield target
                    seen.add(dst)
                    queue.append((dst, depth + 1))
                if edge is not None:
                    yield edge

    return _bounded(q, limit, walk())


def trace_back(
    store: KBStore,
    target_id: str,
    ctx: QueryContext | None = None,
    *,
    max_hops: int = MAX_HOPS_CAP,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    q, snap = _snap_ctx(store, ctx)
    links = dependency_links(snap, forward=False)
    return trace_snapshot(snap, target_id, links, q, max_hops=max_hops, limit=limit)


def trace_forward(
    store: KBStore,
    target_id: str,
    ctx: QueryContext | None = None,
    *,
    max_hops: int = MAX_HOPS_CAP,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    q, snap = _snap_ctx(store, ctx)
    links = dependency_links(snap, forward=True)
    return trace_snapshot(snap, target_id, links, q, max_hops=max_hops, limit=limit)


def relations(
    store: KBStore,
    entity_id: str,
    ctx: QueryContext | None = None,
    *,
    kind: str | None = None,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    _validate_bounds(limit)
    q, snap = _snap_ctx(store, ctx)
    root = _lookup(snap, normalize_id(entity_id))
    if root is None:
        return SliceResult(q)

    def neighbors() -> Iterator[Record]:
        yield root
        for e in sorted(snap.edges.values(), key=lambda e: e.id):
            if root.id not in (e.src, e.dst):
                continue
            if kind is not None and e.rel != kind and e.props.get("kind") != kind:
                continue
            if other := _lookup(snap, e.dst if e.src == root.id else e.src):
                yield e
                yield other

    return _bounded(q, limit, neighbors())
