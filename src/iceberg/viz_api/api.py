"""Six read-only view endpoints over one projected snapshot.

Each starts from `project_graph`, so nothing here can count, order or link a record the
projection hides. Paging, cursors and errors are the cluster tools'. A page holds at most
`limit` entries of each list, and payloads carry meaning only: no coordinates or colors.
"""

from __future__ import annotations

from bisect import bisect_right
from collections import defaultdict, deque
from collections.abc import Iterator, Mapping, Sequence
import hashlib
from itertools import islice
import re
from typing import Any, Literal

from pydantic import SerializerFunctionWrapHandler, model_serializer

from ..clusters.index import (
    LENSES,
    PROCESS_CURSOR_KEY,
    ClusterError,
    ClusterIndex,
    Lens,
    Link,
    ProjectedGraph,
    index_graph,
    is_open_thread,
    node_label,
    open_cluster,
    project_graph,
)
from ..clusters.tools import NodeCard, ViewQuery, _card, _grounded, _Pager, _Response
from ..formal.schema import VerificationResult
from ..ids import normalize_id
from ..projection_types import GroundedSpanDTO, ProjectionKey
from ..schema import (
    AcquisitionKind,
    BeliefAssertion,
    BeliefModality,
    Char,
    EpistemicState,
    Event,
    EventRole,
    Fact,
    NodeKind,
    Object,
    ReaderAssertion,
    ReliabilityKind,
    Thread,
    ThreadStatus,
    TruthMode,
    _StrictModel,
)
from ..store import KBStore

MAX_TIMELINE = 200
MAX_ROWS = 100
MAX_DIFF = 200
MAX_HOPS = 3
MAX_PATHS = 25


# ----------------------------------------------------------------------------
# Timeline
# ----------------------------------------------------------------------------
class ThreadLane(_StrictModel):
    thread_id: str
    label: str
    parent_id: str | None
    status: ThreadStatus
    # Closed by something that is no longer canon.
    reopenable: bool
    # Pages since an open thread last had an event. None when it is closed or never had one.
    stalled_chapters: int | None


class TimelineEvent(_StrictModel):
    event_id: str
    label: str
    thread_ids: tuple[str, ...]
    location_id: str | None
    # Whose view this is. Events record no viewpoint of their own, so it is None outside `pov`.
    pov_char_id: str | None
    t_page: int | None
    t_story: int | None
    coord_status: Literal["placed", "undated_story", "unplaced_page", "unplaced_both"]
    role: EventRole
    is_flashback: bool
    is_flashforward: bool
    # 1 is the most prominent of all visible events. A rank, not a score.
    prominence_rank: int
    alert_ids: tuple[str, ...]


class ParadoxArc(_StrictModel):
    """`src_id` has to come before `dst_id` and does not."""

    arc_id: str
    kind: Literal["causal", "foreshadowing"]
    src_id: str
    dst_id: str
    anachrony: bool = False


class TimelineProjectionDTO(_Response):
    lanes: tuple[ThreadLane, ...]
    events: tuple[TimelineEvent, ...]
    paradox_arcs: tuple[ParadoxArc, ...]


def _off_main_line(events: Sequence[Event]) -> tuple[set[str], set[str]]:
    """The events told out of story order, as (flashbacks, flash-forwards).

    The main line is the longest run of events that page order and story order agree on. An
    event off it is a flashback if the main line had already passed its date, and a
    flash-forward otherwise. On a tie the main line starts as early as it can, so "tenth, then
    fifth" reads as a flashback.
    """
    placed = sorted(
        (e for e in events if e.t_page is not None and e.t_story is not None),
        key=lambda e: (e.t_page, e.t_story, e.id),
    )
    # longest[i]: the longest in-order run starting at i, built from the back.
    tails: list[int] = []
    longest = [0] * len(placed)
    for i in range(len(placed) - 1, -1, -1):
        at = bisect_right(tails, -placed[i].t_story)
        tails[at : at + 1] = [-placed[i].t_story]
        longest[i] = at + 1
    back: set[str] = set()
    forward: set[str] = set()
    need, reached = len(tails), None
    for i, e in enumerate(placed):
        if longest[i] == need and (reached is None or e.t_story >= reached):
            need, reached = need - 1, e.t_story
        elif reached is not None and e.t_story < reached:
            back.add(e.id)
        else:
            forward.add(e.id)
    return back, forward


def _threads_by_node(graph: ProjectedGraph) -> dict[str, set[str]]:
    """The threads each node belongs to: by arc membership or by any direct link."""
    nodes = graph.snap.nodes
    index = index_graph(graph, "arc")
    out: dict[str, set[str]] = defaultdict(set)
    for nid, homes in index.homes.items():
        out[nid].update(root for cid in homes if (root := index.clusters[cid].root_id) is not None)
    for link in graph.links:
        for tid in link.nodes:
            if isinstance(nodes[tid], Thread):
                for other in link.nodes - {tid}:
                    out[other].add(tid)
    return out


def _paradox_arcs(graph: ProjectedGraph) -> list[ParadoxArc]:
    arcs: list[ParadoxArc] = []
    for d in (*graph.diagnostics.errors, *graph.diagnostics.warnings):
        if d.rule_id != "R3_TEMPORAL_PARADOX":
            continue
        edge = graph.snap.edges.get(d.subject_id)
        anachrony = d.severity == "warning" or (edge is not None and edge.props.get("anachrony") is True)
        if edge is None:
            kind: Literal["causal", "foreshadowing"] = "causal"
            src, dst = d.witness_ids[0], d.subject_id
        elif edge.rel in ("foreshadows", "payoff_for"):
            kind = "foreshadowing"
            src, dst = (edge.src, edge.dst) if edge.rel == "foreshadows" else (edge.dst, edge.src)
        else:
            kind = "causal"
            src, dst = (edge.dst, edge.src) if edge.rel in ("caused_by", "depends_on") else (edge.src, edge.dst)
        arcs.append(
            ParadoxArc(
                arc_id=f"{d.rule_id}:{d.subject_id}",
                kind=kind,
                src_id=src,
                dst_id=dst,
                anachrony=anachrony,
            )
        )
    return sorted(arcs, key=lambda a: (a.arc_id, a.anachrony))


def _coord_status(e: Event) -> str:
    if e.t_page is None:
        return "unplaced_both" if e.t_story is None else "unplaced_page"
    return "undated_story" if e.t_story is None else "placed"


def get_timeline_projection(
    store: KBStore,
    query: ViewQuery,
    limit: int = MAX_TIMELINE,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> TimelineProjectionDTO:
    """Threads and events on both clocks, for the swimlanes and the story curve alike."""
    pager = _Pager(cursor_key, query, "get_timeline_projection", {}, limit, cursor, cap=MAX_TIMELINE)
    graph = project_graph(store, query.projection)
    nodes = graph.snap.nodes
    events = [n for n in nodes.values() if isinstance(n, Event)]
    threads = sorted((n for n in nodes.values() if isinstance(n, Thread)), key=lambda t: t.id)
    if not events and not threads:
        raise ClusterError("EMPTY_SLICE")

    # Everything relative is worked out over all visible events, before any filter or page.
    back, forward = _off_main_line(events)
    by_node = _threads_by_node(graph)
    weight = {e.id: len(graph.links_by_node.get(e.id, ())) for e in events}
    ranked = sorted(events, key=lambda e: (e.role != "turning_point", -weight[e.id], e.id))
    rank = {e.id: i for i, e in enumerate(ranked, 1)}
    alert_ids: dict[str, list[str]] = defaultdict(list)
    for d in graph.diagnostics.warnings:
        for nid in graph.anchors(d.subject_id):
            alert_ids[nid].append(f"{d.rule_id}:{d.subject_id}")
    reopenable = {d.subject_id for d in graph.diagnostics.warnings if d.rule_id == "R7_REOPENABLE_BRANCH"}
    last_page: dict[str, int] = {}
    for e in events:
        if e.t_page is not None:
            for tid in by_node[e.id]:
                last_page[tid] = max(e.t_page, last_page.get(tid, e.t_page))
    now = query.projection.as_of_syuzhet_page
    if now is None:
        now = max((e.t_page for e in events if e.t_page is not None), default=0)

    arcs = _paradox_arcs(graph)
    if query.conflicts_only:
        keep = graph.conflict_ids | {x for a in arcs for x in (a.src_id, a.dst_id)}
        events = [e for e in events if e.id in keep]
        threads = [t for t in threads if t.id in keep]
    # Page order, with unplaced events last.
    events.sort(key=lambda e: (e.t_page is None, e.t_page or 0, e.t_story is None, e.t_story or 0, e.id))
    pov = query.projection.pov_char_id
    return TimelineProjectionDTO(
        lanes=tuple(
            ThreadLane(
                thread_id=t.id,
                label=node_label(t),
                parent_id=t.parent_id,
                status=t.status,
                reopenable=t.id in reopenable,
                stalled_chapters=now - last_page[t.id] if is_open_thread(t) and t.id in last_page else None,
            )
            for t in pager.slice(threads)
        ),
        events=tuple(
            TimelineEvent(
                event_id=e.id,
                label=node_label(e),
                thread_ids=tuple(sorted(by_node[e.id])),
                location_id=e.location_id,
                pov_char_id=pov,
                t_page=e.t_page,
                t_story=e.t_story,
                coord_status=_coord_status(e),
                role=e.role,
                is_flashback=e.id in back,
                is_flashforward=e.id in forward,
                prominence_rank=rank[e.id],
                alert_ids=tuple(sorted(alert_ids[e.id])),
            )
            for e in pager.slice(events)
        ),
        paradox_arcs=tuple(pager.slice(arcs)),
        **pager.footer(threads, events, arcs),
    )


# ----------------------------------------------------------------------------
# Epistemic matrix
# ----------------------------------------------------------------------------
class FactRow(_StrictModel):
    row_idx: int
    fact_id: str
    label: str
    truth_mode: TruthMode
    # A thread ID or a page, as `group_by` asked. None when the fact has neither.
    group: str | int | None


class CharColumn(_StrictModel):
    col_idx: int
    char_id: str
    label: str


class CharBeliefCellDTO(_StrictModel):
    belief_id: str
    epistemic_state: EpistemicState
    acquisition: AcquisitionKind
    # "lens" only when the character has no factual belief about the fact.
    modality: BeliefModality
    # Learned exactly at the projection's as-of page, or its as-of story time if it has no page.
    learned_here: bool
    # The character knows a secret that nothing on record disclosed to them. Author views only.
    has_leak_error: bool
    delivery_id: str | None
    span_ref: GroundedSpanDTO | None


# (row_idx, col_idx, cell). A pair that is not listed is untracked, which is not `unaware`.
CharCell = tuple[int, int, CharBeliefCellDTO]


class ReaderCellDTO(_StrictModel):
    row_idx: int
    status: Literal["unasserted", "withheld", "buried", "prominent", "flagged"]
    reliability: ReliabilityKind | None
    revealed_at_page: int | None
    omitted_by_narrator: bool
    narrator_id: str | None = None


class EpistemicMatrixDTO(_Response):
    """`None` marks a part this mode never has; an empty tuple means there is nothing in it."""

    cluster_id: str | None
    group_by: Literal["thread", "reveal_page"]
    rows: tuple[FactRow, ...]
    char_cols: tuple[CharColumn, ...] | None
    char_cells: tuple[CharCell, ...] | None
    reader_col: tuple[ReaderCellDTO, ...] | None

    @model_serializer(mode="wrap")
    def _omit_restricted_parts(self, handler: SerializerFunctionWrapHandler) -> dict[str, Any]:
        data: dict[str, Any] = handler(self)
        for key in ("char_cols", "char_cells", "reader_col"):
            if getattr(self, key) is None:
                data.pop(key, None)
        return data


_EXPOSURE_RANK = {"withheld": 0, "buried": 1, "prominent": 2, "flagged": 3}


def _reader_state(
    assertions: Sequence[ReaderAssertion],
    page: int | None,
    *,
    include_undated_reveals: bool = False,
) -> ReaderAssertion | None:
    """What the reader last heard about a fact by `page`, or else the plan to hold it back."""
    told = [
        r
        for r in assertions
        if r.exposure != "withheld"
        and (
            page is None
            or (r.revealed_at_page is not None and r.revealed_at_page <= page)
            or (include_undated_reveals and r.revealed_at_page is None)
        )
    ]
    return max(
        told or assertions,
        key=lambda r: (r.revealed_at_page is not None, r.revealed_at_page or 0, _EXPOSURE_RANK[r.exposure], r.id),
        default=None,
    )


def _reader_cell(
    row_idx: int,
    r: ReaderAssertion | None,
    page: int | None,
    *,
    include_undated_reveals: bool = False,
) -> ReaderCellDTO:
    status = "unasserted" if r is None else r.exposure
    if r is not None and page is not None:
        if r.revealed_at_page is not None and r.revealed_at_page > page:
            status = "withheld"
        elif r.revealed_at_page is None and not include_undated_reveals:
            status = "withheld"
    return ReaderCellDTO(
        row_idx=row_idx,
        status=status,
        reliability=r and r.reliability,
        revealed_at_page=r and r.revealed_at_page,
        omitted_by_narrator=r is not None and r.omitted_by_narrator,
        narrator_id=r.narrator_id if r is not None else None,
    )


def _learned_at(graph: ProjectedGraph, b: BeliefAssertion) -> tuple[set[int], set[int]]:
    """The pages and story times at which a belief is recorded as forming."""
    delivery = graph.snap.deliveries.get(b.delivery_id or "")
    sources = [graph.snap.nodes.get(x or "") for x in (b.source_event, delivery and delivery.event_id)]
    events = [e for e in sources if isinstance(e, Event)]
    pages = {b.valid_from_page, *(e.t_page for e in events)}
    times = {b.valid_from_story, delivery and delivery.t_story, *(e.t_story for e in events)}
    return pages - {None}, times - {None}


def get_epistemic_matrix(
    store: KBStore,
    query: ViewQuery,
    cluster_id: str | None = None,
    group_by: Literal["thread", "reveal_page"] = "thread",
    row_limit: int = MAX_ROWS,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> EpistemicMatrixDTO:
    """Who knows which fact, and what the reader has been told about it."""
    if group_by not in ("thread", "reveal_page"):
        raise ValueError(f"group_by must be 'thread' or 'reveal_page', got {group_by!r}")
    cluster_id = None if cluster_id is None else normalize_id(cluster_id)
    params = {"cluster_id": cluster_id, "group_by": group_by}
    pager = _Pager(cursor_key, query, "get_epistemic_matrix", params, row_limit, cursor)
    key = query.projection
    graph = project_graph(store, key)
    nodes = graph.snap.nodes
    facts = {n.id: n for n in nodes.values() if isinstance(n, Fact)}
    if cluster_id is not None:
        members = open_cluster(graph, cluster_id)[1].members
        facts = {fid: f for fid, f in facts.items() if fid in members}

    mode, page = key.projection_mode, key.as_of_syuzhet_page
    readers, leaks = graph.snap.reader_assertions, set()
    if mode == "author":
        # The author may see past the cursor. A cut snapshot loses both what is still to be
        # revealed and the evidence that clears a belief of being a leak.
        uncut = graph
        if (page, key.as_of_fabula_story) != (None, None):
            uncut = project_graph(
                store, key.model_copy(update={"as_of_syuzhet_page": None, "as_of_fabula_story": None})
            )
        readers = uncut.snap.reader_assertions
        leaks = {d.subject_id for d in uncut.diagnostics.errors if d.rule_id == "R6_EPISTEMIC_LEAK"}
    told: dict[str, list[ReaderAssertion]] = defaultdict(list)
    for r in readers.values():
        told[r.target].append(r)
    reader = {
        fid: _reader_state(told[fid], page, include_undated_reveals=key.include_undated_reveals) for fid in facts
    }
    if mode == "reader":
        facts = {fid: f for fid, f in facts.items() if reader[fid] is not None}

    held: dict[tuple[str, str], list[BeliefAssertion]] = defaultdict(list)
    for b in graph.snap.beliefs.values():
        if b.target in facts and isinstance(nodes.get(b.holder), Char):
            held[b.target, b.holder].append(b)
    if query.conflicts_only:
        leaking = {b.target for bs in held.values() for b in bs if b.id in leaks}
        facts = {fid: f for fid, f in facts.items() if fid in graph.conflict_ids | leaking}
    if not facts:
        raise ClusterError("EMPTY_SLICE")

    if group_by == "thread":
        by_node = _threads_by_node(graph)
        group: dict[str, Any] = {fid: min(by_node[fid], default=None) for fid in facts}
    else:
        group = {fid: reader[fid] and reader[fid].revealed_at_page for fid in facts}
    order = sorted(facts, key=lambda fid: (group[fid] is None, group[fid] or 0, fid))
    shown = list(enumerate(order))[pager.start : pager.end]

    cols = cells = None
    if mode != "reader":
        chars = sorted(
            (n for n in nodes.values() if isinstance(n, Char) and key.pov_char_id in (None, n.id)), key=lambda c: c.id
        )
        cols = tuple(CharColumn(col_idx=i, char_id=c.id, label=node_label(c)) for i, c in enumerate(chars))

        def cell(beliefs: list[BeliefAssertion]) -> CharBeliefCellDTO:
            when = {b.id: _learned_at(graph, b) for b in beliefs}
            # The latest factual belief is what the character holds now.
            b = max(beliefs, key=lambda b: (b.modality == "factual", max(when[b.id][1], default=-1),
                                            max(when[b.id][0], default=-1), b.id))
            pages, times = when[b.id]
            return CharBeliefCellDTO(
                belief_id=b.id,
                epistemic_state=b.epistemic_state,
                acquisition=b.acquisition,
                modality=b.modality,
                learned_here=page in pages if page is not None else key.as_of_fabula_story in times,
                has_leak_error=b.id in leaks,
                delivery_id=b.delivery_id,
                span_ref=_grounded(b, b.spans[0]) if b.spans else None,
            )

        cells = tuple(
            (row, col.col_idx, cell(held[fid, col.char_id]))
            for row, fid in shown
            for col in cols
            if (fid, col.char_id) in held
        )
    return EpistemicMatrixDTO(
        cluster_id=cluster_id,
        group_by=group_by,
        rows=tuple(
            FactRow(row_idx=i, fact_id=fid, label=node_label(facts[fid]), truth_mode=facts[fid].truth_mode,
                    group=group[fid])
            for i, fid in shown
        ),
        char_cols=cols,
        char_cells=cells,
        reader_col=(
            None
            if mode == "pov"
            else tuple(
                _reader_cell(i, reader[fid], page, include_undated_reveals=key.include_undated_reveals)
                for i, fid in shown
            )
        ),
        **pager.footer(order),
    )


# ----------------------------------------------------------------------------
# Verification report
# ----------------------------------------------------------------------------
class VerificationReportDTO(_Response):
    report: VerificationResult


def get_verification_report(
    report_store: Mapping[str, VerificationResult], query: ViewQuery, run_id: str
) -> VerificationReportDTO:
    """Look up a finished check. One made for any other projection does not exist here."""
    report = report_store.get(run_id)
    if report is None or report.projection != query.projection:
        raise ClusterError("NOT_FOUND_OR_HIDDEN")
    return VerificationReportDTO(
        pinned_frontier=query.projection.frontier, truncated=False, report=report
    )


# ----------------------------------------------------------------------------
# Bridges
# ----------------------------------------------------------------------------
class BridgeStep(_StrictModel):
    """One link on a path, walked `from_id` to `to_id`. `src`, `rel` and `dst` are as recorded."""

    link_id: str
    from_id: str
    to_id: str
    src: str
    rel: str
    dst: str


class BridgePath(_StrictModel):
    """Runs from a boundary port of the first cluster to one of the second."""

    src_port_id: str
    dst_port_id: str
    steps: tuple[BridgeStep, ...]


class TraceBridgeResult(_Response):
    src_cluster_id: str
    dst_cluster_id: str
    paths: tuple[BridgePath, ...]
    # Every node this page's paths touch.
    nodes: tuple[NodeCard, ...]


def _bridge_paths(index: ClusterIndex, src: str, dst: str, max_hops: int) -> Iterator[BridgePath]:
    """Paths out of `src` and into `dst`, shortest first, touching each only at its end.

    Yields lazily, so a page costs what it shows. Members of both clusters can only be stops
    on the way, which is how a shared character joins two groups.
    """
    clusters = [index.get(src), index.get(dst)]
    if any(index.is_remainder(c) for c in clusters):
        return
    here, there = clusters[0].members - clusters[1].members, clusters[1].members - clusters[0].members

    def around(nid: str) -> list[tuple[Link, str]]:
        links = index.graph.links_by_node.get(nid, ())
        return [(x, other) for x in links for other in sorted(x.nodes - {nid})]

    # Hops from each node to `there`, so the walk below never enters a dead end.
    away = dict.fromkeys(there, 0)
    frontier = sorted(there)
    for hop in range(1, max_hops + 1):
        frontier = sorted({o for nid in frontier if nid not in here for _, o in around(nid)} - away.keys())
        away.update(dict.fromkeys(frontier, hop))

    def walk(at: str, seen: tuple[str, ...], left: int) -> Iterator[tuple[tuple[Link, str, str], ...]]:
        for link, to in around(at):
            if left == 1:
                if to in there:
                    yield ((link, at, to),)
            elif to not in here and to not in there and to not in seen and away.get(to, max_hops) < left:
                for rest in walk(to, (*seen, to), left - 1):
                    yield ((link, at, to), *rest)

    for hops in range(1, max_hops + 1):
        for start in sorted(n for n in here if away.get(n, max_hops + 1) <= hops):
            for path in walk(start, (start,), hops):
                yield BridgePath(
                    src_port_id=start,
                    dst_port_id=path[-1][2],
                    steps=tuple(
                        BridgeStep(link_id=x.link_id, from_id=a, to_id=b, src=x.src, rel=x.rel, dst=x.dst)
                        for x, a, b in path
                    ),
                )


def trace_bridge(
    store: KBStore,
    query: ViewQuery,
    src_cluster_id: str,
    dst_cluster_id: str,
    lens: Lens = "place",
    max_hops: int = MAX_HOPS,
    limit: int = MAX_PATHS,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> TraceBridgeResult:
    """Show how two clusters connect. No paths means none within `max_hops`."""
    if lens not in LENSES:
        raise ValueError(f"lens must be one of {LENSES}, got {lens!r}")
    if type(max_hops) is not int or not 1 <= max_hops <= MAX_HOPS:
        raise ValueError(f"max_hops must be in [1, {MAX_HOPS}], got {max_hops}")
    src, dst = normalize_id(src_cluster_id), normalize_id(dst_cluster_id)
    params = {"src": src, "dst": dst, "lens": lens, "max_hops": max_hops}
    pager = _Pager(cursor_key, query, "trace_bridge", params, limit, cursor, cap=MAX_PATHS)
    graph = project_graph(store, query.projection)
    index = index_graph(graph, lens)
    index.get(src), index.get(dst)
    paths = _bridge_paths(index, src, dst, max_hops)
    if query.conflicts_only:
        paths = (p for p in paths if any({s.from_id, s.to_id} & graph.conflict_ids for s in p.steps))
    # One path past the page is enough to know whether there is another.
    found = list(islice(paths, pager.end + 1))
    page = pager.slice(found)
    return TraceBridgeResult(
        src_cluster_id=src,
        dst_cluster_id=dst,
        paths=tuple(page),
        nodes=tuple(_card(graph, n) for n in sorted({x for p in page for s in p.steps for x in (s.from_id, s.to_id)})),
        **pager.footer(found),
    )


# ----------------------------------------------------------------------------
# Diff
# ----------------------------------------------------------------------------
class BranchDiffDTO(_Response):
    """`pinned_frontier` is the base's; each side's own frontier is in its projection."""

    base_projection: ProjectionKey
    compare_projection: ProjectionKey
    added_ids: tuple[str, ...]
    removed_ids: tuple[str, ...]
    changed_ids: tuple[str, ...]


def diff_projections(
    store: KBStore,
    base: ProjectionKey,
    compare: ProjectionKey,
    limit: int = MAX_DIFF,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> BranchDiffDTO:
    """Which records differ between two views, each filtered before they are compared."""
    params = {"compare": compare.model_dump()}
    pager = _Pager(cursor_key, ViewQuery(projection=base), "diff_projections", params, limit, cursor, cap=MAX_DIFF)
    before, after = (project_graph(store, key).records for key in (base, compare))
    added = sorted(after.keys() - before.keys())
    removed = sorted(before.keys() - after.keys())
    changed = sorted(rid for rid in before.keys() & after.keys() if before[rid] != after[rid])
    return BranchDiffDTO(
        base_projection=base,
        compare_projection=compare,
        added_ids=tuple(pager.slice(added)),
        removed_ids=tuple(pager.slice(removed)),
        changed_ids=tuple(pager.slice(changed)),
        **pager.footer(added, removed, changed),
    )


# ----------------------------------------------------------------------------
# Dynamics curves
# ----------------------------------------------------------------------------
class SignalPointDTO(_StrictModel):
    signal_id: str
    t_page: int | None
    t_story: int | None
    value: float
    cycle: int | None
    phase: float | None
    phase_label: str
    note: str
    span_ref: GroundedSpanDTO | None


class SignalSeriesDTO(_StrictModel):
    concept: str
    target_id: str | None
    target_label: str | None
    has_cycles: bool
    points: tuple[SignalPointDTO, ...]


class DynamicsCurvesDTO(_Response):
    series: tuple[SignalSeriesDTO, ...]
    concepts: tuple[str, ...]


def get_dynamics_curves(
    store: KBStore,
    query: ViewQuery,
    *,
    concept: str | None = None,
    target_id: str | None = None,
    limit: int = MAX_ROWS,
    cursor: str | None = None,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> DynamicsCurvesDTO:
    """Linear and circular story/character dynamic curves over visible signals."""
    target_id = None if target_id is None else normalize_id(target_id)
    params = {"concept": concept, "target_id": target_id}
    pager = _Pager(cursor_key, query, "get_dynamics_curves", params, limit, cursor, cap=MAX_ROWS)
    graph = project_graph(store, query.projection)
    nodes = graph.snap.nodes
    matching = [
        s
        for s in graph.snap.signals.values()
        if (concept is None or s.concept == concept)
        and (target_id is None or s.target == target_id)
        and (
            not query.conflicts_only
            or s.id in graph.conflict_ids
            or (s.target is not None and s.target in graph.conflict_ids)
        )
    ]
    if not matching:
        raise ClusterError("EMPTY_SLICE")

    grouped: dict[tuple[str, str | None], list[SignalPointDTO]] = defaultdict(list)
    for s in matching:
        grouped[s.concept, s.target].append(
            SignalPointDTO(
                signal_id=s.id,
                t_page=s.t_page,
                t_story=s.t_story,
                value=s.value,
                cycle=s.cycle,
                phase=s.phase,
                phase_label=s.phase_label,
                note=s.note,
                span_ref=_grounded(s, s.spans[0]) if s.spans else None,
            )
        )

    all_series: list[SignalSeriesDTO] = []
    for (series_concept, tid), points in sorted(
        grouped.items(), key=lambda kv: (kv[0][0], kv[0][1] is None, kv[0][1] or "")
    ):
        ordered_points = tuple(
            sorted(
                points,
                key=lambda p: (
                    p.t_page is None,
                    p.t_page or 0,
                    p.t_story is None,
                    p.t_story or 0,
                    p.cycle is None,
                    p.cycle or 0,
                    p.phase is None,
                    p.phase or 0.0,
                    p.signal_id,
                ),
            )
        )
        all_series.append(
            SignalSeriesDTO(
                concept=series_concept,
                target_id=tid,
                target_label=node_label(nodes[tid]) if tid is not None and tid in nodes else None,
                has_cycles=any(p.phase is not None for p in ordered_points),
                points=ordered_points,
            )
        )

    concepts = tuple(sorted({s.concept for s in all_series}))
    return DynamicsCurvesDTO(
        series=tuple(pager.slice(all_series)),
        concepts=concepts,
        **pager.footer(all_series),
    )


# ----------------------------------------------------------------------------
# Analysis of Competing Hypotheses (ACH) matrix
# ----------------------------------------------------------------------------
ACHCellState = Literal["supports", "contradicts", "conflicted", "unlinked"]


class ACHHypothesisCol(_StrictModel):
    col_idx: int
    hypothesis_id: str
    label: str
    contradicts_count: int
    supports_count: int
    conflicted_count: int
    unlinked_count: int


class ACHCellDTO(_StrictModel):
    col_idx: int
    hypothesis_id: str
    state: ACHCellState
    edge_ids: tuple[str, ...] = ()
    warrant_ids: tuple[str, ...] = ()


class ACHEvidenceRow(_StrictModel):
    row_idx: int
    evidence_id: str
    kind: NodeKind
    label: str
    diagnostic: bool
    cells: tuple[ACHCellDTO, ...]


class ACHMatrixDTO(_Response):
    hypotheses: tuple[ACHHypothesisCol, ...]
    rows: tuple[ACHEvidenceRow, ...]
    diagnostic_only: bool = False


def get_ach_matrix(
    store: KBStore,
    query: ViewQuery,
    hypotheses: Sequence[str],
    *,
    diagnostic_only: bool = False,
) -> ACHMatrixDTO:
    """Heuer ACH diagnosticity matrix over visible hypotheses, evidence, and warrants."""
    graph = project_graph(store, query.projection)
    nodes = graph.snap.nodes
    visible_hyps = list(
        dict.fromkeys(
            hid
            for raw in hypotheses
            if isinstance(nodes.get(hid := normalize_id(raw)), Fact)
        )
    )
    if not visible_hyps:
        raise ClusterError("NOT_FOUND_OR_HIDDEN")
    hyp_set = set(visible_hyps)

    # Index direct implies/refutes edges targeting requested hypotheses, and Warrant-on-Edge chains.
    implies_by_pair: dict[tuple[str, str], list[str]] = defaultdict(list)
    refutes_by_pair: dict[tuple[str, str], list[str]] = defaultdict(list)
    warrants_on_edge: dict[str, list[str]] = defaultdict(list)
    evidence_ids: set[str] = {
        nid for nid, n in nodes.items() if isinstance(n, Fact) and n.role == "evidence"
    }

    for e in sorted(graph.snap.edges.values(), key=lambda x: x.id):
        if e.rel == "implies" and e.dst in graph.snap.edges:
            warrants_on_edge[e.dst].append(e.id)
            continue
        if e.rel in ("implies", "refutes") and e.dst in hyp_set and isinstance(nodes.get(e.src), (Fact, Event, Object)):
            evidence_ids.add(e.src)
            if e.rel == "implies":
                implies_by_pair[e.src, e.dst].append(e.id)
            else:
                refutes_by_pair[e.src, e.dst].append(e.id)

    def collect_warrants(seed_edges: Sequence[str]) -> tuple[str, ...]:
        seen: set[str] = set()
        queue = deque(seed_edges)
        while queue:
            cur = queue.popleft()
            for wid in warrants_on_edge.get(cur, ()):
                if wid not in seen:
                    seen.add(wid)
                    queue.append(wid)
        return tuple(sorted(seen))

    raw_rows: list[tuple[str, bool, dict[str, tuple[ACHCellState, tuple[str, ...], tuple[str, ...]]]]] = []
    for eid in sorted(evidence_ids):
        cell_map: dict[str, tuple[ACHCellState, tuple[str, ...], tuple[str, ...]]] = {}
        states: list[ACHCellState] = []
        for hid in visible_hyps:
            imp = implies_by_pair.get((eid, hid), [])
            ref = refutes_by_pair.get((eid, hid), [])
            if imp and ref:
                state: ACHCellState = "conflicted"
            elif imp:
                state = "supports"
            elif ref:
                state = "contradicts"
            else:
                state = "unlinked"
            edge_ids = tuple(sorted((*imp, *ref)))
            warrant_ids = collect_warrants(edge_ids)
            cell_map[hid] = (state, edge_ids, warrant_ids)
            states.append(state)

        unique_states = set(states)
        non_diagnostic = (unique_states == {"unlinked"}) or (
            len(unique_states) == 1 and next(iter(unique_states)) in ("supports", "contradicts")
        )
        diagnostic = not non_diagnostic
        if query.conflicts_only and eid not in graph.conflict_ids and not any(
            s in ("contradicts", "conflicted") for s in states
        ):
            continue
        if diagnostic_only and not diagnostic:
            continue
        raw_rows.append((eid, diagnostic, cell_map))

    # Rank hypotheses ascending by contradicts count (tie-break by hypothesis_id).
    counts: dict[str, dict[ACHCellState, int]] = {
        hid: {"supports": 0, "contradicts": 0, "conflicted": 0, "unlinked": 0}
        for hid in visible_hyps
    }
    for _, _, cell_map in raw_rows:
        for hid, (state, _, _) in cell_map.items():
            counts[hid][state] += 1

    ordered_hyps = sorted(visible_hyps, key=lambda hid: (counts[hid]["contradicts"], hid))
    hyp_cols = tuple(
        ACHHypothesisCol(
            col_idx=i,
            hypothesis_id=hid,
            label=node_label(nodes[hid]),
            contradicts_count=counts[hid]["contradicts"],
            supports_count=counts[hid]["supports"],
            conflicted_count=counts[hid]["conflicted"],
            unlinked_count=counts[hid]["unlinked"],
        )
        for i, hid in enumerate(ordered_hyps)
    )
    rows = tuple(
        ACHEvidenceRow(
            row_idx=r_idx,
            evidence_id=eid,
            kind=nodes[eid].kind,
            label=node_label(nodes[eid]),
            diagnostic=diagnostic,
            cells=tuple(
                ACHCellDTO(
                    col_idx=c_idx,
                    hypothesis_id=hid,
                    state=cell_map[hid][0],
                    edge_ids=cell_map[hid][1],
                    warrant_ids=cell_map[hid][2],
                )
                for c_idx, hid in enumerate(ordered_hyps)
            ),
        )
        for r_idx, (eid, diagnostic, cell_map) in enumerate(raw_rows)
    )
    return ACHMatrixDTO(
        pinned_frontier=query.projection.frontier,
        truncated=False,
        hypotheses=hyp_cols,
        rows=rows,
        diagnostic_only=diagnostic_only,
    )


# ----------------------------------------------------------------------------
# Lossy Mermaid export
# ----------------------------------------------------------------------------
_HTML_TAG_RE = re.compile(r"<[^>]*>")
_NON_ID_RE = re.compile(r"[^A-Za-z0-9_]+")
_WS_RE = re.compile(r"\s+")


def _mermaid_id(raw_id: str, prefix: str = "n") -> str:
    slug = _NON_ID_RE.sub("_", raw_id).strip("_")[:24] or "id"
    digest = hashlib.sha256(raw_id.encode("utf-8")).hexdigest()[:6]
    return f"{prefix}_{slug}_{digest}"


def _mermaid_label(text: str, max_len: int = 64) -> str:
    cleaned = _HTML_TAG_RE.sub("", text)
    cleaned = _WS_RE.sub(" ", cleaned).strip()
    cleaned = cleaned.replace('"', "'")
    if len(cleaned) > max_len:
        cleaned = cleaned[: max_len - 3].rstrip() + "..."
    return cleaned or "unnamed"


def to_mermaid(
    store: KBStore,
    query: ViewQuery,
    *,
    view: Literal["cluster", "causal", "dynamics"] = "cluster",
    cluster_id: str | None = None,
    center_id: str | None = None,
    hops: int = 2,
    max_nodes: int = 35,
    direction: Literal["LR", "TD"] = "LR",
) -> str:
    """Strictly read-only, lossy Mermaid projection downstream of `project_graph` + `ClusterIndex`."""
    if view not in ("cluster", "causal", "dynamics"):
        raise ValueError(f"view must be 'cluster', 'causal', or 'dynamics', got {view!r}")
    if direction not in ("LR", "TD"):
        raise ValueError(f"direction must be 'LR' or 'TD', got {direction!r}")
    if type(hops) is not int or hops < 0:
        raise ValueError(f"hops must be an integer >= 0, got {hops!r}")
    if type(max_nodes) is not int or max_nodes < 1:
        raise ValueError(f"max_nodes must be an integer >= 1, got {max_nodes!r}")

    graph = project_graph(store, query.projection)
    nodes = graph.snap.nodes

    # Scope nodes when cluster_id / center_id / conflicts_only is requested.
    lens: Lens = "place"
    if cluster_id is not None:
        cid_norm = normalize_id(cluster_id)
        idx, cluster = open_cluster(graph, cid_norm)
        lens = idx.lens
        selected: set[str] = set(cluster.members)
    else:
        selected = set(nodes)

    if center_id is not None:
        center = normalize_id(center_id)
        if center not in nodes:
            raise ClusterError("NOT_FOUND_OR_HIDDEN")
        visited = {center}
        frontier = [center]
        for _ in range(hops):
            nxt: list[str] = []
            for cur in frontier:
                for link in graph.links_by_node.get(cur, ()):
                    for other in sorted(link.nodes - visited):
                        visited.add(other)
                        nxt.append(other)
            frontier = nxt
        selected &= visited

    if query.conflicts_only:
        selected &= graph.conflict_ids

    if view == "dynamics":
        return _mermaid_dynamics(graph, selected if (cluster_id is not None or center_id is not None or query.conflicts_only) else None)

    ordered = sorted(selected)
    truncated_comment: str | None = None
    if len(ordered) > max_nodes:
        truncated_comment = (
            f"%% Truncated: showing {max_nodes} of {len(ordered)} nodes; "
            "pass --cluster or --center --hops to narrow"
        )
        ordered = ordered[:max_nodes]
    kept = set(ordered)

    lines: list[str] = [f"flowchart {direction}"]
    if truncated_comment is not None:
        lines.append(truncated_comment)

    if view == "cluster":
        index = index_graph(graph, lens)
        by_cluster: dict[str, list[str]] = defaultdict(list)
        for nid in ordered:
            home = index.homes.get(nid, ())[0] if index.homes.get(nid) else ""
            by_cluster[home].append(nid)
        for cid in sorted(by_cluster):
            members = by_cluster[cid]
            if cid and cid in index.clusters:
                c = index.clusters[cid]
                lines.append(f'  subgraph {_mermaid_id(cid, "sg")}["{_mermaid_label(c.label)}"]')
                for nid in members:
                    lines.append(f'    {_mermaid_id(nid)}["{_mermaid_label(node_label(nodes[nid]))}"]')
                lines.append("  end")
            else:
                for nid in members:
                    lines.append(f'  {_mermaid_id(nid)}["{_mermaid_label(node_label(nodes[nid]))}"]')

        link_idx = 0
        error_link_indices: list[int] = []
        for e in sorted(graph.snap.edges.values(), key=lambda x: x.id):
            if e.src in kept and e.dst in kept:
                lines.append(f"  {_mermaid_id(e.src)} -->|{_mermaid_label(e.rel, 32)}| {_mermaid_id(e.dst)}")
                link_idx += 1

        for d in graph.diagnostics.errors:
            edge = graph.snap.edges.get(d.subject_id)
            if edge is not None and edge.src in kept and edge.dst in kept:
                src_id, dst_id = edge.src, edge.dst
            elif d.subject_id in kept and (w := next((x for x in d.witness_ids if x in kept and x != d.subject_id), None)):
                src_id, dst_id = d.subject_id, w
            else:
                continue
            lines.append(f"  {_mermaid_id(src_id)} -.->|{_mermaid_label(d.rule_id, 32)}| {_mermaid_id(dst_id)}")
            error_link_indices.append(link_idx)
            link_idx += 1
        for idx_num in error_link_indices:
            lines.append(f"  linkStyle {idx_num} stroke:#dc2626,stroke-width:2px,stroke-dasharray:5 5")
        return "\n".join(lines)

    # view == "causal"
    for nid in ordered:
        lines.append(f'  {_mermaid_id(nid)}["{_mermaid_label(node_label(nodes[nid]))}"]')

    rendered_edges: dict[str, tuple[str, str]] = {}
    for e in sorted(graph.snap.edges.values(), key=lambda x: x.id):
        if e.src in kept and e.dst in kept:
            lines.append(f"  {_mermaid_id(e.src)} -->|{_mermaid_label(e.rel, 32)}| {_mermaid_id(e.dst)}")
            rendered_edges[e.id] = (_mermaid_id(e.src), _mermaid_id(e.dst))

    # Render Warrant-on-Edge (`implies -> ^edge_id`) via fixed-point loop for chained warrants.
    warrant_edges = sorted(
        (e for e in graph.snap.edges.values() if e.rel == "implies" and e.dst in graph.snap.edges),
        key=lambda x: x.id,
    )
    rendered_warrants: dict[str, str] = {}
    while True:
        added = False
        for w in warrant_edges:
            if w.id in rendered_warrants or w.src not in kept:
                continue
            target_endpoints = rendered_edges.get(w.dst)
            target_warrant = rendered_warrants.get(w.dst)
            if target_endpoints is None and target_warrant is None:
                continue
            w_mid = _mermaid_id(w.id, "w")
            w_label = _mermaid_label(f"warrant: {node_label(nodes[w.src])}", 48)
            lines.append(f'  {w_mid}{{"{w_label}"}}')
            lines.append(f"  {_mermaid_id(w.src)} -.->|warrants| {w_mid}")
            if target_endpoints is not None:
                t_src, t_dst = target_endpoints
                lines.append(f"  {w_mid} -.->|on| {t_src}")
                lines.append(f"  {w_mid} -.->|supports| {t_dst}")
            else:
                lines.append(f"  {w_mid} -.->|supports| {target_warrant}")
            rendered_warrants[w.id] = w_mid
            added = True
        if not added:
            break
    return "\n".join(lines)


def _mermaid_dynamics(graph: ProjectedGraph, scoped_nodes: set[str] | None) -> str:
    signals = [
        s
        for s in graph.snap.signals.values()
        if scoped_nodes is None or s.target is None or s.target in scoped_nodes
    ]
    if not signals:
        raise ClusterError("EMPTY_SLICE")

    use_page = any(s.t_page is not None for s in signals)
    grouped: dict[tuple[str, str | None], list[tuple[int, float]]] = defaultdict(list)
    x_ticks_set: set[int] = set()
    for idx, s in enumerate(
        sorted(
            signals,
            key=lambda x: (
                x.t_page is None,
                x.t_page or 0,
                x.t_story is None,
                x.t_story or 0,
                x.id,
            ),
        ),
        start=1,
    ):
        tick = s.t_page if use_page and s.t_page is not None else (s.t_story if s.t_story is not None else idx)
        x_ticks_set.add(tick)
        grouped[s.concept, s.target].append((tick, s.value))

    x_ticks = sorted(x_ticks_set)
    lines = [
        "xychart-beta",
        '    title "Story Dynamics"',
        f"    x-axis [{', '.join(str(x) for x in x_ticks)}]",
    ]
    nodes = graph.snap.nodes
    for (concept, target), pts in sorted(grouped.items(), key=lambda kv: (kv[0][0], kv[0][1] is None, kv[0][1] or "")):
        by_tick = dict(pts)
        values: list[str] = []
        last_val = pts[0][1]
        for tick in x_ticks:
            if tick in by_tick:
                last_val = by_tick[tick]
            values.append(f"{last_val:g}")
        series_name = concept if target is None else f"{concept} ({node_label(nodes[target]) if target in nodes else target})"
        lines.append(f'    line "{_mermaid_label(series_name, 48)}" [{", ".join(values)}]')
    return "\n".join(lines)
