"""Shared cluster-zoom index over one projected snapshot.

Clusters come from what the author wrote: Place trees, Groups and Thread trees. Everything
here is derived from `project_snapshot`, so membership, counts, ports and bridges cannot
reflect a record the projection hides.
"""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import secrets
from collections import Counter, defaultdict
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from functools import cached_property
from typing import Any, Literal, NamedTuple

from ..ids import normalize_id
from ..projection_types import ProjectionKey
from ..projections import _event_chars, project_snapshot
from ..schema import (
    BeliefAssertion,
    Char,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    HistoricalStatus,
    Node,
    NodeKind,
    Object,
    Place,
    QueryContext,
    ReaderAssertion,
    Record,
    SignalAssertion,
    Snapshot,
    Thread,
    ValidationResult,
    ValidationSnapshot,
    _StrictModel,
)
from ..store import KBStore
from ..validator import Pack, validate

Lens = Literal["place", "group", "arc"]
LENSES: tuple[Lens, ...] = ("place", "group", "arc")
# Holds the nodes no authored cluster claims. It is a remainder, not a region of the story,
# so it has no ports or bridges.
_REMAINDER: dict[str, tuple[str, str]] = {
    "place": ("place:__unassigned__", "Unassigned"),
    "group": ("group:__unaffiliated__", "Unaffiliated"),
    "arc": ("arc:__unthreaded__", "Unthreaded"),
}
OPEN_THREAD_STATUSES = frozenset({"planted", "open", "advanced", "blocked"})
_MAX_EXTERNAL_IDS = 5

# Node fields that point at other nodes. Each becomes a link named after its field.
_REF_FIELDS: dict[str, tuple[str, ...]] = {
    "Place": ("parent_place_id",),
    "Group": ("leader_id", "home_place_id"),
    "Constraint": ("enforced_by",),
    "Thread": ("parent_id", "setup_event_id", "payoff_event_id"),
    "Event": (
        "location_id",
        "referenced_event_id",
        "actors",
        "participants",
        "observers",
        "kills",
        "posthumous_actors",
    ),
}

ErrorCode = Literal["NOT_FOUND_OR_HIDDEN", "PROJECTION_CURSOR_REQUIRED", "INVALID_CURSOR", "EMPTY_SLICE"]
_ERROR_MESSAGES: dict[str, str] = {
    "NOT_FOUND_OR_HIDDEN": "No visible record matches this request.",
    "PROJECTION_CURSOR_REQUIRED": "Reader mode requires as_of_syuzhet_page.",
    "INVALID_CURSOR": "This cursor does not belong to this request. Start again without a cursor.",
    "EMPTY_SLICE": "Nothing is visible in this slice. Try a later as_of, another lens or fewer filters.",
}


class ClusterError(Exception):
    """Machine-readable failure. The message depends only on the code, never on hidden data."""

    def __init__(self, code: ErrorCode) -> None:
        self.code = code
        self.message = _ERROR_MESSAGES[code]
        super().__init__(f"{code}: {self.message}")

    def to_dict(self) -> dict[str, str]:
        return {"code": self.code, "message": self.message}


# ----------------------------------------------------------------------------
# Projection-bound cursors
# ----------------------------------------------------------------------------
PROCESS_CURSOR_KEY = secrets.token_bytes(32)


def encode_cursor(key: bytes, projection: ProjectionKey, endpoint: str, params: dict[str, Any], offset: int) -> str:
    """Sign `offset` for exactly this projection, endpoint and set of filters."""
    head = offset.to_bytes(8, "big")
    bound = json.dumps(
        [
            projection.model_dump(),
            projection.frontier,
            projection.include_undated_reveals,
            endpoint,
            params,
            offset,
        ],
        sort_keys=True,
        ensure_ascii=False,
        separators=(",", ":"),
    )
    signature = hmac.digest(key, bound.encode(), hashlib.sha256)
    return base64.urlsafe_b64encode(head + signature).rstrip(b"=").decode()


def decode_cursor(
    key: bytes, projection: ProjectionKey, endpoint: str, params: dict[str, Any], cursor: str | None
) -> int:
    """Return the offset a cursor carries, or 0 when there is no cursor."""
    if cursor is None:
        return 0
    try:
        raw = base64.urlsafe_b64decode(cursor + "=" * (-len(cursor) % 4))
    except ValueError:
        raise ClusterError("INVALID_CURSOR") from None
    offset = int.from_bytes(raw[:8], "big")
    expected = encode_cursor(key, projection, endpoint, params, offset)
    if not hmac.compare_digest(expected.encode(), cursor.encode()):
        raise ClusterError("INVALID_CURSOR")
    return offset


# ----------------------------------------------------------------------------
# Projected graph
# ----------------------------------------------------------------------------
class Link(NamedTuple):
    """An EdgeAssertion or a reference field. `nodes` are the nodes it ultimately touches."""

    src: str
    rel: str
    dst: str
    link_id: str
    nodes: frozenset[str]
    edge: EdgeAssertion | None


def node_label(n: Node) -> str:
    if isinstance(n, Fact):
        return n.text
    return n.summary if isinstance(n, (Event, Thread)) else n.name


@dataclass(frozen=True)
class ProjectedGraph:
    """One projected snapshot with the links and alerts every endpoint reads."""

    projection: ProjectionKey
    snap: Snapshot
    pack: Pack = "fiction"
    # Lazily loaded for author views when `diagnostics` runs; never populated for restricted views.
    _history_loader: Callable[[], dict[str, HistoricalStatus]] | None = field(
        default=None, repr=False, compare=False
    )

    @cached_property
    def history(self) -> dict[str, HistoricalStatus]:
        """Why each ID that left canon did so. Author views only: it names records no one else may see."""
        if self._history_loader is None:
            return {}
        return {rid: why for rid, why in self._history_loader().items() if rid not in self.records}

    @cached_property
    def records(self) -> dict[str, Record]:
        s = self.snap
        return {**s.nodes, **s.edges, **s.deliveries, **s.beliefs, **s.reader_assertions, **s.signals}

    def anchors(self, record_id: str, _seen: frozenset[str] = frozenset()) -> frozenset[str]:
        """The nodes a record is about; a node anchors itself."""
        if record_id in self.snap.nodes:
            return frozenset((record_id,))
        rec = self.records.get(record_id)
        if rec is None or record_id in _seen:
            return frozenset()
        refs: tuple[str | None, ...] = ()
        if isinstance(rec, EdgeAssertion):
            refs = (rec.src, rec.dst)
        elif isinstance(rec, BeliefAssertion):
            refs = (rec.holder, rec.target)
        elif isinstance(rec, DeliveryRecord):
            refs = (rec.recipient_id, rec.event_id, rec.fact_id)
        elif isinstance(rec, (ReaderAssertion, SignalAssertion)) and rec.target is not None:
            refs = (rec.target,)
        seen = _seen | {record_id}
        return frozenset().union(*(self.anchors(r, seen) for r in refs if r is not None))

    @cached_property
    def links(self) -> tuple[Link, ...]:
        """All links whose two ends are visible, in a fixed order."""
        nodes = self.snap.nodes
        out = [
            Link(e.src, e.rel, e.dst, e.id, self.anchors(e.id), e)
            for e in self.snap.edges.values()
            if e.src in self.records and e.dst in self.records
        ]

        def ref(src: str, rel: str, dst: str) -> None:
            if dst in nodes:
                # `#` is not legal in an ID, so this never collides with a record.
                out.append(Link(src, rel, dst, f"{src}#{rel}#{dst}", frozenset((src, dst)), None))

        for n in nodes.values():
            for name in _REF_FIELDS.get(n.kind, ()):
                value = getattr(n, name)
                for dst in dict.fromkeys(value if isinstance(value, tuple) else (value,)):
                    ref(n.id, name, dst)
            if isinstance(n, Thread):
                for dst in dict.fromkeys(n.closed_by):
                    ref(n.id, "closed_by", dst)
        for signal in self.snap.signals.values():
            if signal.target is not None and signal.target in self.records:
                out.append(Link(signal.id, "target", signal.target, signal.id, self.anchors(signal.id), None))
        return tuple(sorted(out, key=lambda x: x[:4]))

    @cached_property
    def links_by_node(self) -> dict[str, list[Link]]:
        out: dict[str, list[Link]] = defaultdict(list)
        for link in self.links:
            for nid in link.nodes:
                out[nid].append(link)
        return out

    @cached_property
    def diagnostics(self) -> ValidationResult:
        """What the validator says about this snapshot alone.

        The store refuses to commit validator errors, so an error is usually an artifact of
        records the projection left out.
        """
        replaced = {r.supersedes for r in self.records.values() if r.supersedes is not None}
        val_snap = ValidationSnapshot(
            branch_id=self.snap.branch_id,
            frontier=self.snap.frontier,
            nodes=self.snap.nodes,
            edges=self.snap.edges,
            deliveries=self.snap.deliveries,
            beliefs=self.snap.beliefs,
            reader_assertions=self.snap.reader_assertions,
            signals=self.snap.signals,
            historical_status=self.history,
        )
        result = validate(val_snap, pack=self.pack, changed_seeds=sorted(replaced | self.history.keys()))
        if self.projection.projection_mode != "pov":
            return result
        # A character's view holds no reader assertions, so every waiver would look unforeshadowed.
        kept = tuple(d for d in result.diagnostics if d.rule_id != "F4_UNFORESHADOWED_WAIVER")
        return result.model_copy(update={"diagnostics": kept})

    @cached_property
    def alerts(self) -> tuple[tuple[str, frozenset[str]], ...]:
        """Each active alert's subject and the nodes it concerns. Only warnings count."""
        return tuple((d.subject_id, self.anchors(d.subject_id)) for d in self.diagnostics.warnings)

    @cached_property
    def conflict_ids(self) -> frozenset[str]:
        """Records with an active alert, the nodes those concern, and unresolved Threads."""
        out = {n.id for n in self.snap.nodes.values() if is_open_thread(n)}
        for subject, nodes in self.alerts:
            out |= {subject, *nodes}
        return frozenset(out)


def is_open_thread(n: Node) -> bool:
    return isinstance(n, Thread) and n.status in OPEN_THREAD_STATUSES


def _load_history(store: KBStore, projection: ProjectionKey) -> dict[str, HistoricalStatus]:
    full = store.snapshot(
        QueryContext(
            branch_id=projection.branch_id,
            as_of_frontier=projection.frontier,
            include_tentative=True,
            include_hypothetical=True,
            include_superseded=True,
            include_rejected=True,
            include_shelved=True,
            max_content_rating=projection.max_content_rating,
        )
    )
    all_records = (
        *full.nodes.values(),
        *full.edges.values(),
        *full.deliveries.values(),
        *full.beliefs.values(),
        *full.reader_assertions.values(),
        *full.signals.values(),
    )
    out: dict[str, HistoricalStatus] = {}
    for r in all_records:
        if r.canon_status in ("rejected", "shelved"):
            out[r.id] = r.canon_status
    for r in all_records:
        if r.supersedes is not None and r.canon_status not in ("rejected", "shelved") and r.supersedes not in out:
            out[r.supersedes] = "superseded"
    return out


def project_graph(store: KBStore, projection: ProjectionKey) -> ProjectedGraph:
    """Apply the permission filter. Every endpoint starts here and never reads `store` again
    unless author-mode `diagnostics` lazily loads historical status for this pinned frontier."""
    try:
        snap = project_snapshot(store, projection)
    except (LookupError, ValueError):
        raise ClusterError("NOT_FOUND_OR_HIDDEN") from None
    pack = getattr(store, "pack", "fiction")
    if projection.projection_mode != "author":
        return ProjectedGraph(projection, snap, pack=pack)
    return ProjectedGraph(
        projection,
        snap,
        pack=pack,
        _history_loader=lambda: _load_history(store, projection),
    )


# ----------------------------------------------------------------------------
# Cluster index
# ----------------------------------------------------------------------------
class BoundaryPort(_StrictModel):
    """A member linked to another authored cluster. Lists at most five of those clusters."""

    node_id: str
    kind: NodeKind
    label: str
    link_count: int
    external_cluster_ids: tuple[str, ...]
    external_cluster_count: int


class AggregatedBridge(_StrictModel):
    """Links between two top-level clusters, each counted once."""

    src_cluster_id: str
    dst_cluster_id: str
    link_count: int
    relation_counts: dict[str, int]


class ClusterUnion(NamedTuple):
    node_ids: tuple[str, ...]
    edge_ids: tuple[str, ...]


@dataclass(frozen=True)
class Cluster:
    cluster_id: str
    label: str
    parent_cluster_id: str | None
    depth: int
    # Includes the members of every descendant cluster.
    members: frozenset[str]
    # The Place, Group or Thread it was made from; None for the remainder.
    root_id: str | None = None


@dataclass(frozen=True)
class ClusterIndex:
    lens: Lens
    graph: ProjectedGraph
    clusters: dict[str, Cluster]
    # The most specific clusters each node belongs to, before rollup into parents.
    homes: dict[str, tuple[str, ...]]

    @property
    def pinned_frontier(self) -> str:
        return self.graph.projection.frontier

    def get(self, cluster_id: str) -> Cluster:
        cluster = self.clusters.get(cluster_id)
        if cluster is None:
            raise ClusterError("NOT_FOUND_OR_HIDDEN")
        return cluster

    def is_remainder(self, cluster: Cluster) -> bool:
        return cluster.cluster_id == _REMAINDER[self.lens][0]

    def member_counts(self, cluster: Cluster) -> dict[str, int]:
        return dict(sorted(Counter(self.graph.snap.nodes[m].kind for m in cluster.members).items()))

    def alert_count(self, cluster: Cluster) -> int:
        return sum(1 for _, nodes in self.graph.alerts if nodes & cluster.members)

    def ports(self, cluster: Cluster) -> list[BoundaryPort]:
        """Members with links into other authored clusters, busiest first."""
        if self.is_remainder(cluster):
            return []
        remainder = _REMAINDER[self.lens][0]
        out = []
        for nid in cluster.members:
            count, external = 0, set()
            for link in self.graph.links_by_node.get(nid, ()):
                reached = {
                    cid for x in link.nodes - cluster.members for cid in self.homes.get(x, ()) if cid != remainder
                }
                if reached:
                    count += 1
                    external |= reached
            if count:
                n = self.graph.snap.nodes[nid]
                out.append(
                    BoundaryPort(
                        node_id=nid,
                        kind=n.kind,
                        label=node_label(n),
                        link_count=count,
                        external_cluster_ids=tuple(sorted(external)[:_MAX_EXTERNAL_IDS]),
                        external_cluster_count=len(external),
                    )
                )
        return sorted(out, key=lambda p: (-p.link_count, p.node_id))

    def bridges(self) -> list[AggregatedBridge]:
        """Links joining each pair of top-level clusters, busiest first."""
        roots: dict[str, set[str]] = defaultdict(set)
        for c in self.clusters.values():
            if c.parent_cluster_id is None and not self.is_remainder(c):
                for nid in c.members:
                    roots[nid].add(c.cluster_id)
        crossing: dict[tuple[str, str], Counter[str]] = defaultdict(Counter)
        for link in self.graph.links:
            ends = [roots[nid] for nid in link.nodes if nid in roots]
            pairs = {
                (min(a, b), max(a, b)) for x in ends for y in ends for a in x - y for b in y - x
            }
            for pair in pairs:
                crossing[pair][link.rel] += 1
        return sorted(
            (
                AggregatedBridge(
                    src_cluster_id=a,
                    dst_cluster_id=b,
                    link_count=rels.total(),
                    relation_counts=dict(sorted(rels.items())),
                )
                for (a, b), rels in crossing.items()
            ),
            key=lambda x: (-x.link_count, x.src_cluster_id, x.dst_cluster_id),
        )

    def node_ids_for_clusters(self, cluster_ids: Iterable[str]) -> ClusterUnion:
        """Every node in the given clusters and every edge that stays inside them.

        Formal checks must scope with this and never with tool pages, which are truncated.
        """
        nodes = frozenset().union(*(self.get(cid).members for cid in cluster_ids))
        edges = (x.link_id for x in self.graph.links if x.edge is not None and x.nodes <= nodes)
        return ClusterUnion(tuple(sorted(nodes)), tuple(sorted(edges)))


def build_cluster_index(store: KBStore, projection: ProjectionKey, lens: Lens) -> ClusterIndex:
    """Cluster what `projection` may see through one lens."""
    return index_graph(project_graph(store, projection), lens)


def open_cluster(graph: ProjectedGraph, cluster_id: str) -> tuple[ClusterIndex, Cluster]:
    """Find a cluster through the lens its ID names."""
    cluster_id = normalize_id(cluster_id)
    lens = cluster_id.partition(":")[0]
    if lens not in LENSES:
        raise ClusterError("NOT_FOUND_OR_HIDDEN")
    index = index_graph(graph, lens)
    return index, index.get(cluster_id)


def index_graph(graph: ProjectedGraph, lens: Lens) -> ClusterIndex:
    nodes = graph.snap.nodes
    parents, own = _MEMBERSHIP[lens](graph)
    parents = {nid: p if p in own else None for nid, p in parents.items()}

    def depth(nid: str) -> int:
        d = 0
        while (nid := parents[nid]) is not None:
            d += 1
        return d

    depths = {nid: depth(nid) for nid in own}
    members = {nid: set(m) for nid, m in own.items()}
    for nid in sorted(own, key=lambda x: -depths[x]):
        if parents[nid] is not None:
            members[parents[nid]] |= members[nid]

    def cluster_id(nid: str) -> str:
        cid = f"{lens}:{nid}"
        # Reserve the remainder ID even when empty. '#' cannot occur in a node ID.
        return f"{lens}:#{nid}" if cid == _REMAINDER[lens][0] else cid

    clusters = {
        cluster_id(nid): Cluster(
            cluster_id=cluster_id(nid),
            label=node_label(nodes[nid]),
            parent_cluster_id=None if parents[nid] is None else cluster_id(parents[nid]),
            depth=depths[nid],
            members=frozenset(members[nid]),
            root_id=nid,
        )
        for nid in sorted(own, key=lambda x: (depths[x], x))
    }
    homes: dict[str, list[str]] = defaultdict(list)
    for nid in sorted(own):
        for m in own[nid]:
            homes[m].append(cluster_id(nid))
    rest = nodes.keys() - homes.keys()
    if rest:
        rest_id, label = _REMAINDER[lens]
        clusters[rest_id] = Cluster(rest_id, label, None, 0, frozenset(rest))
        homes.update((nid, [rest_id]) for nid in rest)
    return ClusterIndex(lens, graph, clusters, {nid: tuple(h) for nid, h in homes.items()})


_Membership = tuple[dict[str, str | None], dict[str, set[str]]]


def _attach_facts_and_rules(graph: ProjectedGraph, own: dict[str, set[str]]) -> None:
    """Add each Fact `about` a member and each Constraint a member is `bound_by`."""
    facts: dict[str, set[str]] = defaultdict(set)
    rules: dict[str, set[str]] = defaultdict(set)
    for link in graph.links:
        if link.rel == "about":
            facts[link.dst].add(link.src)
        elif link.rel == "bound_by":
            rules[link.src].add(link.dst)
    for members in own.values():
        # A fact may be about a constraint, so attach constraints first.
        members |= {x for m in members for x in rules.get(m, ())}
        members |= {x for m in members for x in facts.get(m, ())}


def _place_members(graph: ProjectedGraph) -> _Membership:
    nodes = graph.snap.nodes
    parents = {n.id: n.parent_place_id for n in nodes.values() if isinstance(n, Place)}
    own = {pid: {pid} for pid in parents}
    # Without an as_of cutoff a snapshot holds every past location. The latest one wins, so
    # nobody is counted in two regions; older ones stay visible as links.
    latest: dict[str, tuple[Any, str]] = {}
    for link in graph.links:
        if link.rel == "located_at" and isinstance(nodes.get(link.src), (Char, Object)) and link.dst in own:
            since = tuple(
                (t is not None, t or 0) for t in (link.edge.valid_from_story, link.edge.valid_from_page)
            )
            latest[link.src] = max(latest.get(link.src, ((), "")), ((since, link.link_id), link.dst))
    for nid, (_, place) in latest.items():
        own[place].add(nid)
    for n in nodes.values():
        if isinstance(n, Event) and n.location_id in own:
            own[n.location_id].add(n.id)
    _attach_facts_and_rules(graph, own)
    return parents, own


def _group_members(graph: ProjectedGraph) -> _Membership:
    nodes = graph.snap.nodes
    own = {n.id: {n.id} for n in nodes.values() if isinstance(n, Group)}
    for link in graph.links:
        if link.rel == "member_of" and link.dst in own:
            own[link.dst].add(link.src)
        elif link.rel == "controls" and link.src in own and link.dst in nodes:
            own[link.src].add(link.dst)
    events = [(n.id, _event_chars(n)) for n in nodes.values() if isinstance(n, Event)]
    for members in own.values():
        members |= {eid for eid, chars in events if chars & members}
    _attach_facts_and_rules(graph, own)
    return dict.fromkeys(own), own


def _arc_members(graph: ProjectedGraph) -> _Membership:
    nodes = graph.snap.nodes
    threads = [n for n in nodes.values() if isinstance(n, Thread)]
    parents = {t.id: t.parent_id for t in threads}
    own = {
        t.id: {t.id, *(x for x in (t.setup_event_id, t.payoff_event_id) if x in nodes)} for t in threads
    }
    echoes: dict[str, set[str]] = defaultdict(set)
    for link in graph.links:
        if link.rel in ("foreshadows", "payoff_for"):
            for a, b in ((link.src, link.dst), (link.dst, link.src)):
                if isinstance(nodes.get(b), (Event, Fact)):
                    echoes[a].add(b)
    for members in own.values():
        members |= {x for m in members for x in echoes.get(m, ())}
    _attach_facts_and_rules(graph, own)
    for members in own.values():
        events = [nodes[m] for m in members if isinstance(nodes[m], Event)]
        members |= {c for e in events for c in _event_chars(e) if c in nodes}
    return parents, own


_MEMBERSHIP = {"place": _place_members, "group": _group_members, "arc": _arc_members}
