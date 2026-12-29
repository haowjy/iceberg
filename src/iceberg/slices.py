"""Bounded typed slice APIs over GraphKB with unified QueryContext enforcement."""

from __future__ import annotations

from collections import defaultdict, deque
from collections.abc import Collection, Iterable, Iterator
from dataclasses import dataclass, field, replace
from typing import Any

from .dsl import Detail, ParsedDSL, render_dsl
from .ids import normalize_id
from .schema import (
    OPEN_THREAD_STATUSES,
    BeliefAssertion,
    Char,
    CommitmentTier,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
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
    # What the slice worked out about the records it returns, by record ID.
    notes: dict[str, dict[str, Any]] = field(default_factory=dict)
    # Whole-branch counts, for slices whose point is how much is left.
    totals: dict[str, int] = field(default_factory=dict)

    def with_notes(self, notes: dict[str, dict[str, Any]]) -> SliceResult:
        kept = self.nodes.keys() | self.edges.keys()
        return replace(self, notes={rid: n for rid, n in notes.items() if n and rid in kept})

    def to_dsl(self, detail: Detail = "full") -> str:
        return render_dsl(
            ParsedDSL(
                nodes=self.nodes,
                edges=self.edges,
                deliveries=self.deliveries,
                beliefs=self.beliefs,
                reader_assertions=self.reader_assertions,
                signals=self.signals,
            ),
            detail,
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


def _hot_notes(snap: Snapshot) -> set[str]:
    """The author's reminders for the next session, which no character or reader can know."""
    return {n.id for n in snap.nodes.values() if isinstance(n, Fact) and n.role == "hot_note"}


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
    hot_notes = _hot_notes(snap)

    def observations() -> Iterator[Record]:
        yield actor
        yield from sorted(
            (d for d in snap.deliveries.values() if d.recipient_id == cid and d.fact_id not in hot_notes),
            key=lambda d: (d.t_story is not None, d.t_story or 0, d.seq, d.id),
            reverse=True,
        )
        yield from sorted(
            (b for b in snap.beliefs.values() if b.holder == cid and b.target not in hot_notes), key=lambda b: b.id
        )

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


def last_touched_pages(snap: Snapshot, page: int | None = None) -> dict[str, int]:
    """The page each Thread last came up on, as of `page`.

    That is the author's `last_touched_page`, unless it is still ahead of `page`; otherwise the
    latest dated Event that the Thread names, that an edge ties to it, or that foreshadows or
    pays off its setup or payoff. A Thread never touched is absent.
    """
    tied: dict[str, set[str]] = defaultdict(set)
    echoes: dict[str, set[str]] = defaultdict(set)
    for e in snap.edges.values():
        for a, b in ((e.src, e.dst), (e.dst, e.src)):
            tied[a].add(b)
            if e.rel in ("foreshadows", "payoff_for"):
                echoes[a].add(b)
    out: dict[str, int] = {}
    for t in snap.nodes.values():
        if not isinstance(t, Thread):
            continue
        if t.last_touched_page is not None and (page is None or t.last_touched_page <= page):
            out[t.id] = t.last_touched_page
            continue
        ends = [x for x in (t.setup_event_id, t.payoff_event_id) if x is not None]
        linked = {*ends, *t.closed_by, *tied[t.id]}.union(*(echoes[x] for x in ends))
        pages = [
            n.t_page
            for x in linked
            if isinstance(n := snap.nodes.get(x), Event)
            and n.t_page is not None
            and (page is None or n.t_page <= page)
        ]
        if pages:
            out[t.id] = max(pages)
    return out


def open_setups(
    store: KBStore,
    ctx: QueryContext | None = None,
    *,
    statuses: Collection[str] = OPEN_THREAD_STATUSES,
    commitment: Collection[CommitmentTier] = ("promised",),
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    """Unresolved Threads of the given tiers, and setups nothing has paid off, most pressing first.

    A `foreshadows` edge belongs to the Thread at either end, or else to the Threads its source
    sets up, and is listed only with them. One that belongs to no Thread counts as promised.
    With `as_of_page`, `notes` says how long each Thread has gone untouched and whether it is overdue.
    """
    _validate_bounds(limit)
    q, snap = _snap_ctx(store, ctx)
    threads = [n for n in snap.nodes.values() if isinstance(n, Thread) and n.view == "D"]
    wanted = {t.id for t in threads if t.commitment in commitment and t.status in statuses}
    set_up_by: dict[str, set[str]] = defaultdict(set)
    for t in threads:
        if t.setup_event_id is not None:
            set_up_by[t.setup_event_id].add(t.id)
    page = q.as_of_page
    touched = last_touched_pages(snap, page)
    notes: dict[str, dict[str, Any]] = {}
    for tid in wanted:
        t = snap.nodes[tid]
        note = notes[tid] = {}
        if tid in touched:
            note["last_touched_page"] = touched[tid]
        if page is not None:
            if tid in touched:
                note["stale_pages"] = page - touched[tid]
            target = t.target_payoff_page
            note["overdue"] = target is not None and page > target and t.payoff_event_id not in snap.nodes

    def urgency(tid: str) -> tuple[bool, int, str]:
        return (not notes[tid].get("overdue"), -notes[tid].get("stale_pages", 0), tid)

    def listed(e: EdgeAssertion) -> bool:
        ends = {x for x in (e.src, e.dst) if isinstance(snap.nodes.get(x), Thread)}
        owners = ends or set_up_by[e.src]
        return bool(owners & wanted) if owners else "promised" in commitment

    def unresolved() -> Iterator[Record]:
        yield from (snap.nodes[tid] for tid in sorted(wanted, key=urgency))
        paid = {(e.dst, e.src) for e in snap.edges.values() if e.rel == "payoff_for" and e.src in snap.nodes}
        for e in sorted(snap.edges.values(), key=lambda e: e.id):
            if e.rel == "foreshadows" and e.src in snap.nodes and (e.src, e.dst) not in paid and listed(e):
                yield e
                yield snap.nodes[e.src]

    return _bounded(q, limit, unresolved()).with_notes(notes)


def _whole_plan(ctx: QueryContext | None, name: str) -> QueryContext:
    q = ctx or QueryContext()
    if q.as_of_story is not None:
        raise ValueError(f"{name} reads the whole plan, so it takes no story-time cutoff")
    return q


def needs_plant(
    store: KBStore,
    ctx: QueryContext | None = None,
    *,
    before_page: int | None = None,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    """Threads whose setup must still be planted in earlier pages, earliest deadline first.

    `before_page` keeps the Threads whose own `needs_plant_before_page` is no later than that.
    A Thread whose payoff is already written still needs its plant; a dropped, parked or refuted
    one does not. A setup without a page is not planted yet.
    """
    _validate_bounds(limit)
    q = _whole_plan(ctx, "needs_plant")
    if q.as_of_page is not None:
        raise ValueError("needs_plant reads the whole plan; use before_page instead of a page cutoff")
    q, snap = _snap_ctx(store, q)
    queue: list[tuple[int, str, Event | None]] = []
    for t in snap.nodes.values():
        if not isinstance(t, Thread) or t.view != "D" or (cutoff := t.needs_plant_before_page) is None:
            continue
        if t.commitment == "dropped" or t.status in ("parked", "refuted"):
            continue
        setup = snap.nodes.get(t.setup_event_id)
        planted = isinstance(setup, Event) and setup.t_page is not None and setup.t_page < cutoff
        if not planted and (before_page is None or cutoff <= before_page):
            queue.append((cutoff, t.id, setup))
    queue.sort(key=lambda x: x[:2])

    def records() -> Iterator[Record]:
        for _, tid, _ in queue:
            yield snap.nodes[tid]
        yield from (setup for _, _, setup in queue if setup is not None)

    return _bounded(q, limit, records()).with_notes(
        {
            tid: {
                "plant_before_page": cutoff,
                "setup": "none" if setup is None else "no page" if setup.t_page is None else f"page {setup.t_page}",
            }
            for cutoff, tid, setup in queue
        }
    )


def _told(snap: Snapshot, char_id: str, fact_id: str, by_story: int | None) -> bool:
    """Whether a delivery has let this character know or suspect the fact by then."""
    for b in snap.beliefs.values():
        if b.holder != char_id or b.target != fact_id or b.epistemic_state in ("unaware", "believes_false"):
            continue
        d = snap.deliveries.get(b.delivery_id)
        if d is None or d.recipient_id != char_id:
            continue
        when = [t for t in (b.valid_from_story, d.t_story) if t is not None]
        if by_story is None or not when or max(when) <= by_story:
            return True
    return False


def readiness(
    store: KBStore,
    ctx: QueryContext | None = None,
    *,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    """Planned Events and Threads that are not ready to draft, then the scaffolding still standing.

    Planned means tentative, or later than `ctx.as_of_page`: an Event past that page, or an
    unresolved Thread whose payoff is. A beat is not ready while it depends on an unsettled Fact,
    or while someone acts on a secret Fact that no delivery has told them.
    """
    _validate_bounds(limit)
    q = _whole_plan(ctx, "readiness")
    page = q.as_of_page
    # The page says what counts as planned. As a cutoff it would remove the plan itself.
    q, snap = _snap_ctx(store, q.model_copy(update={"include_tentative": True, "as_of_page": None}))
    # Read apart: a hypothetical replacement must not hide the record it might replace.
    what_if = store.snapshot(q.model_copy(update={"include_hypothetical": True})).nodes

    def ahead(n: Record | None) -> bool:
        return page is not None and isinstance(n, Event) and n.t_page is not None and n.t_page > page

    def planned(n: Node) -> bool:
        if isinstance(n, Event):
            return n.canon_status == "tentative" or ahead(n)
        if not isinstance(n, Thread) or n.commitment == "dropped" or n.status not in OPEN_THREAD_STATUSES:
            return False
        due = page is not None and n.target_payoff_page is not None and n.target_payoff_page > page
        return n.canon_status == "tentative" or due or ahead(snap.nodes.get(n.payoff_event_id))

    needs: dict[str, set[str]] = defaultdict(set)
    for e in snap.edges.values():
        if e.rel in ("depends_on", "caused_by"):
            needs[e.src].add(e.dst)
        elif e.rel == "enables":
            needs[e.dst].add(e.src)

    notes: dict[str, dict[str, Any]] = {}
    beats = sorted(
        (n for n in snap.nodes.values() if planned(n)),
        key=lambda n: (getattr(n, "t_page", None) is None, getattr(n, "t_page", None) or 0, n.id),
    )
    causes: list[Record] = []
    for beat in beats:
        facts = [f for x in sorted(needs[beat.id]) if isinstance(f := snap.nodes.get(x) or what_if.get(x), Fact)]
        unsettled = [f for f in facts if f.canon_status != "committed"]
        acting = isinstance(beat, Event) and beat.staging_mode not in ("dream", "frame")
        untold = {
            f.id: chars
            for f in facts
            if f.secret
            and acting
            and (chars := [c for c in dict.fromkeys(beat.actors) if not _told(snap, c, f.id, beat.t_story)])
        }
        if unsettled or untold:
            notes[beat.id] = {
                **({"unsettled_facts": [f.id for f in unsettled]} if unsettled else {}),
                **({"never_told": untold} if untold else {}),
            }
            causes += (f for f in facts if f in unsettled or f.id in untold)
    standing = sorted((r for r in snap.records.values() if r.scaffolding), key=lambda r: r.id)
    not_ready = [b for b in beats if b.id in notes]
    result = _bounded(q, limit, [*not_ready, *causes, *standing]).with_notes(notes)
    return replace(result, totals={"not_ready": len(not_ready), "scaffolding": len(standing)})


def reader_knows(
    store: KBStore,
    ctx: QueryContext | None = None,
    *,
    limit: int = DEFAULT_LIMIT,
) -> SliceResult:
    _validate_bounds(limit)
    q, snap = _snap_ctx(store, ctx)
    hot_notes = _hot_notes(snap)

    def reveals() -> Iterator[Record]:
        disclosed = [
            r for r in snap.reader_assertions.values() if r.exposure != "withheld" and r.target not in hot_notes
        ]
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
