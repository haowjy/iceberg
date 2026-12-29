"""Five bounded read-only tools over the cluster index, shared by LLM agents and the UI.

Pages hold at most `limit` entries of each list they return. A bad argument, such as a limit
above the cap, raises `ValueError`; everything that depends on the story raises `ClusterError`.
"""

from __future__ import annotations

import hashlib
import math
from collections import Counter, defaultdict
from collections.abc import Iterable, Mapping, Sequence
from typing import Any

import regex

from ..ids import normalize_id
from ..projection_types import GroundedSpanDTO, ProjectionKey
from ..projections import _is_secret
from ..schema import (
    Char,
    Constraint,
    Event,
    Group,
    Node,
    NodeKind,
    Object,
    Place,
    Record,
    SourceSpan,
    Thread,
    ViewKind,
    _StrictModel,
)
from ..store import KBStore
from .index import (
    LENSES,
    PROCESS_CURSOR_KEY,
    AggregatedBridge,
    BoundaryPort,
    ClusterError,
    Lens,
    Link,
    ProjectedGraph,
    decode_cursor,
    encode_cursor,
    index_graph,
    is_open_thread,
    node_label,
    open_cluster,
    project_graph,
)

MAX_FIND = 15
MAX_PAGE = 100
MAX_TOP_PORTS = 5
MAX_BRIDGES = 10


class ViewQuery(_StrictModel):
    projection: ProjectionKey
    # Keep only records with an active alert, the nodes those concern, and promised Threads still open.
    conflicts_only: bool = False

    @classmethod
    def from_request(cls, payload: Mapping[str, Any]) -> ViewQuery:
        """Parse an untrusted request, reporting a missing reader page as a typed error."""
        projection = payload.get("projection")
        if (
            isinstance(projection, Mapping)
            and projection.get("projection_mode") == "reader"
            and projection.get("as_of_syuzhet_page") is None
        ):
            raise ClusterError("PROJECTION_CURSOR_REQUIRED")
        return cls.model_validate(payload)


class NodeHit(_StrictModel):
    node_id: str
    kind: NodeKind
    label: str
    # The most specific clusters holding this node, ready for `expand_cluster`.
    cluster_ids_by_lens: dict[str, tuple[str, ...]]


class NodeCard(_StrictModel):
    node_id: str
    kind: NodeKind
    label: str
    detail: str = ""
    # "tentative" in any mode; "secret" for the author only.
    flags: tuple[str, ...] = ()
    # Filled only when the projection asks for quotes.
    quotes: tuple[str, ...] = ()


class RelationGroup(_StrictModel):
    """`src -> rel -> [dst, ...]`. `edge_ids` matches `dst` and is empty for a node's own fields."""

    src: str
    rel: str
    dst: tuple[str, ...]
    edge_ids: tuple[str, ...] = ()


class ClusterCardSummary(_StrictModel):
    cluster_id: str
    label: str
    parent_cluster_id: str | None
    member_counts: dict[str, int]
    active_alert_count: int
    total_ports: int
    top_ports: tuple[BoundaryPort, ...]


class _Response(_StrictModel):
    pinned_frontier: str
    truncated: bool
    next_cursor: str | None = None


class FindNodesResult(_Response):
    nodes: tuple[NodeHit, ...]


class ListClustersResult(_Response):
    clusters: tuple[ClusterCardSummary, ...]
    # The busiest bridges touching a cluster on this page.
    bridges: tuple[AggregatedBridge, ...]
    bridges_truncated: bool


class ExpandClusterResult(_Response):
    """Each member appears in exactly one of `nodes`, `constraints` and `open_threads`."""

    cluster_id: str
    label: str
    parent_cluster_id: str | None
    member_counts: dict[str, int]
    nodes: tuple[NodeCard, ...]
    constraints: tuple[NodeCard, ...]
    open_threads: tuple[NodeCard, ...]
    # Links inside the cluster first, then links that leave it.
    relations: tuple[RelationGroup, ...]
    edge_attrs: dict[str, dict[str, Any]]
    ports: tuple[BoundaryPort, ...]


class NeighborsResult(_Response):
    center: NodeCard
    # Every node this page's relations touch, except the center.
    nodes: tuple[NodeCard, ...]
    relations: tuple[RelationGroup, ...]
    edge_attrs: dict[str, dict[str, Any]]
    # Visible links in the neighborhood that no page so far has returned.
    omitted_visible_link_counts: dict[str, int]


class GetSpansResult(_Response):
    spans: tuple[GroundedSpanDTO, ...]
    # Requested IDs that are missing or hidden; the two cases are indistinguishable.
    not_found_or_hidden: tuple[str, ...]


# ----------------------------------------------------------------------------
# Shared pieces
# ----------------------------------------------------------------------------
def _check_limit(limit: int, cap: int) -> None:
    if type(limit) is not int or not 1 <= limit <= cap:
        raise ValueError(f"limit must be in [1, {cap}], got {limit}")


class _Pager:
    """One request's place in its pages. A bad cursor fails before anything is looked up."""

    def __init__(
        self,
        key: bytes,
        query: ViewQuery,
        endpoint: str,
        params: dict[str, Any],
        limit: int,
        cursor: str | None,
        cap: int = MAX_PAGE,
    ) -> None:
        _check_limit(limit, cap)
        self._bound = (key, query.projection, endpoint, {**params, "conflicts_only": query.conflicts_only})
        self.start = decode_cursor(*self._bound, cursor)
        self.end = self.start + limit

    def slice[T](self, items: Sequence[T]) -> Sequence[T]:
        return items[self.start : self.end]

    def footer(self, *lists: Sequence[Any]) -> dict[str, Any]:
        more = any(len(x) > self.end for x in lists)
        return {
            "pinned_frontier": self._bound[1].frontier,
            "truncated": more,
            "next_cursor": encode_cursor(*self._bound, self.end) if more else None,
        }


def _detail(n: Node) -> str:
    parts: list[str] = []
    if isinstance(n, Char):
        parts = [n.lifecycle if n.lifecycle != "alive" else "", n.social_role]
    elif isinstance(n, (Place, Object)):
        condition = n.condition if isinstance(n, Object) and n.condition != "intact" else ""
        parts = [condition, n.description]
    elif isinstance(n, Event):
        clocks = (("page", n.t_page), ("story", n.t_story))
        parts = [f"{name} {t}" for name, t in clocks if t is not None]
    elif isinstance(n, Thread):
        parts = [n.status, n.closure_note]
    elif isinstance(n, Group):
        parts = [n.group_kind, n.public_face]
    elif isinstance(n, Constraint):
        parts = [n.statement, n.cost_or_consequence]
    return "; ".join(p for p in parts if p)


def _card(graph: ProjectedGraph, node_id: str) -> NodeCard:
    n = graph.snap.nodes[node_id]
    secret = graph.projection.projection_mode == "author" and _is_secret(n)
    flags = (("secret", secret), ("tentative", n.canon_status == "tentative"))
    return NodeCard(
        node_id=n.id,
        kind=n.kind,
        label=node_label(n),
        detail=_detail(n),
        flags=tuple(name for name, on in flags if on),
        quotes=tuple(s.quote for s in n.spans if s.quote) if graph.projection.include_quotes else (),
    )


def _relations(links: Iterable[Link]) -> dict[str, Any]:
    """Group links as `src -> rel -> [dst, ...]`, with edge properties listed once by edge."""
    groups: dict[tuple[str, str], list[Link]] = defaultdict(list)
    attrs: dict[str, dict[str, Any]] = {}
    for link in links:
        groups[link.src, link.rel].append(link)
        if link.edge is not None:
            draft = {"canon_status": "tentative"} if link.edge.canon_status == "tentative" else {}
            if found := {**dict(sorted(link.edge.props.items())), **draft}:
                attrs[link.link_id] = found
    return {
        "relations": tuple(
            RelationGroup(
                src=src,
                rel=rel,
                dst=tuple(x.dst for x in group),
                edge_ids=tuple(x.link_id for x in group if x.edge is not None),
            )
            for (src, rel), group in groups.items()
        ),
        "edge_attrs": attrs,
    }


_UNSPACED = r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Thai}]"
_TOKEN_RE = regex.compile(rf"{_UNSPACED}+|(?:(?!{_UNSPACED})[\p{{L}}\p{{M}}\p{{N}}])+")
_UNSPACED_RE = regex.compile(_UNSPACED)


def _tokens(text: str) -> set[str]:
    """Casefolded words, or character pairs for scripts that do not separate words."""
    out: set[str] = set()
    for tok in _TOKEN_RE.findall(normalize_id(text).casefold()):
        if _UNSPACED_RE.match(tok) and len(tok) > 1:
            out.update(tok[i : i + 2] for i in range(len(tok) - 1))
        else:
            out.add(tok)
    return out


# ----------------------------------------------------------------------------
# Tools
# ----------------------------------------------------------------------------
def find_nodes(
    store: KBStore,
    query: ViewQuery,
    text: str,
    kinds: Iterable[NodeKind] | None = None,
    limit: int = MAX_FIND,
) -> FindNodesResult:
    """Find where to start: the nodes whose visible text best matches `text`."""
    _check_limit(limit, MAX_FIND)
    graph = project_graph(store, query.projection)
    wanted = None if kinds is None else set(kinds)
    docs = {
        n.id: _tokens(" ".join((n.id, node_label(n), _detail(n), *getattr(n, "aliases", ()))))
        for n in graph.snap.nodes.values()
    }
    # A rare word says more than a common one. Only visible text sets the weights.
    frequency = Counter(tok for doc in docs.values() for tok in doc)
    terms = sorted(_tokens(text) & frequency.keys())
    weight = {tok: math.log(1 + len(docs) / frequency[tok]) for tok in terms}
    ranked = []
    for nid, doc in docs.items():
        score = sum(weight[tok] for tok in terms if tok in doc)
        if (
            score
            and (wanted is None or graph.snap.nodes[nid].kind in wanted)
            and (not query.conflicts_only or nid in graph.conflict_ids)
        ):
            ranked.append((-score, nid))
    ranked.sort()
    homes = {lens: index_graph(graph, lens).homes for lens in LENSES} if ranked else {}
    return FindNodesResult(
        pinned_frontier=query.projection.frontier,
        truncated=len(ranked) > limit,
        nodes=tuple(
            NodeHit(
                node_id=nid,
                kind=graph.snap.nodes[nid].kind,
                label=node_label(graph.snap.nodes[nid]),
                cluster_ids_by_lens={lens: homes[lens][nid] for lens in LENSES},
            )
            for _, nid in ranked[:limit]
        ),
    )


def list_clusters(
    store: KBStore,
    query: ViewQuery,
    lens: Lens = "place",
    page_size: int = 25,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> ListClustersResult:
    """Summarize clusters through one lens, top-level clusters first."""
    if lens not in LENSES:
        raise ValueError(f"lens must be one of {LENSES}, got {lens!r}")
    pager = _Pager(cursor_key, query, "list_clusters", {"lens": lens}, page_size, cursor)
    index = index_graph(project_graph(store, query.projection), lens)
    clusters = [
        c
        for c in index.clusters.values()
        if not query.conflicts_only or c.members & index.graph.conflict_ids
    ]
    if not clusters:
        raise ClusterError("EMPTY_SLICE")
    page = pager.slice(clusters)
    cards = []
    for c in page:
        ports = index.ports(c)
        cards.append(
            ClusterCardSummary(
                cluster_id=c.cluster_id,
                label=c.label,
                parent_cluster_id=c.parent_cluster_id,
                member_counts=index.member_counts(c),
                active_alert_count=index.alert_count(c),
                total_ports=len(ports),
                top_ports=tuple(ports[:MAX_TOP_PORTS]),
            )
        )
    shown = {c.cluster_id for c in page}
    bridges = [b for b in index.bridges() if shown & {b.src_cluster_id, b.dst_cluster_id}]
    return ListClustersResult(
        clusters=tuple(cards),
        bridges=tuple(bridges[:MAX_BRIDGES]),
        bridges_truncated=len(bridges) > MAX_BRIDGES,
        **pager.footer(clusters),
    )


def expand_cluster(
    store: KBStore,
    query: ViewQuery,
    cluster_id: str,
    views: Iterable[ViewKind] | None = None,
    kinds: Iterable[NodeKind] | None = None,
    limit: int = 50,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> ExpandClusterResult:
    """Open one cluster: its members, how they relate, and where they lead outside it.

    `views` and `kinds` select members; relations and ports follow the selection.
    """
    cluster_id = normalize_id(cluster_id)
    wanted_views = None if views is None else sorted(set(views))
    wanted_kinds = None if kinds is None else sorted(set(kinds))
    params = {"cluster_id": cluster_id, "views": wanted_views, "kinds": wanted_kinds}
    pager = _Pager(cursor_key, query, "expand_cluster", params, limit, cursor)
    graph = project_graph(store, query.projection)
    index, cluster = open_cluster(graph, cluster_id)

    nodes = graph.snap.nodes
    selected = {
        m
        for m in cluster.members
        if (wanted_views is None or nodes[m].view in wanted_views)
        and (wanted_kinds is None or nodes[m].kind in wanted_kinds)
        and (not query.conflicts_only or m in graph.conflict_ids)
    }
    if not selected:
        raise ClusterError("EMPTY_SLICE")
    ordinary: list[str] = []
    rules: list[str] = []
    threads: list[str] = []
    for m in sorted(selected):
        n = nodes[m]
        (rules if isinstance(n, Constraint) else threads if is_open_thread(n) else ordinary).append(m)
    links = [x for x in graph.links if x.nodes & selected]
    links.sort(key=lambda x: not x.nodes <= cluster.members)
    ports = [p for p in index.ports(cluster) if p.node_id in selected]
    return ExpandClusterResult(
        cluster_id=cluster.cluster_id,
        label=cluster.label,
        parent_cluster_id=cluster.parent_cluster_id,
        member_counts=index.member_counts(cluster),
        nodes=tuple(_card(graph, m) for m in pager.slice(ordinary)),
        constraints=tuple(_card(graph, m) for m in pager.slice(rules)),
        open_threads=tuple(_card(graph, m) for m in pager.slice(threads)),
        ports=tuple(pager.slice(ports)),
        **_relations(pager.slice(links)),
        **pager.footer(ordinary, rules, threads, links, ports),
    )


def _ego_links(graph: ProjectedGraph, center: str, depth: int, rels: set[str] | None) -> list[Link]:
    """Links within `depth` hops of `center`, nearest first, following only `rels`."""
    found: dict[str, Link] = {}
    seen = {center}
    frontier = [center]
    for _ in range(depth):
        layer = {
            x.link_id: x
            for nid in frontier
            for x in graph.links_by_node.get(nid, ())
            if x.link_id not in found and (rels is None or x.rel in rels)
        }
        found.update((x.link_id, x) for x in sorted(layer.values(), key=lambda x: x[:4]))
        frontier = sorted({nid for x in layer.values() for nid in x.nodes} - seen)
        seen.update(frontier)
    return list(found.values())


def neighbors(
    store: KBStore,
    query: ViewQuery,
    node_id: str,
    depth: int = 1,
    rel_filter: Iterable[str] | None = None,
    limit: int = 50,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> NeighborsResult:
    """Follow one node's links for one or two hops. `limit` counts links.

    `rel_filter` takes edge relations and node field names, such as `actors` or `location_id`.
    """
    if type(depth) is not int or depth not in (1, 2):
        raise ValueError(f"depth must be 1 or 2, got {depth}")
    node_id = normalize_id(node_id)
    rels = None if rel_filter is None else set(rel_filter)
    params = {"node_id": node_id, "depth": depth, "rel_filter": None if rels is None else sorted(rels)}
    pager = _Pager(cursor_key, query, "neighbors", params, limit, cursor)
    graph = project_graph(store, query.projection)
    if node_id not in graph.snap.nodes:
        raise ClusterError("NOT_FOUND_OR_HIDDEN")
    links = _ego_links(graph, node_id, depth, rels)
    if query.conflicts_only:
        links = [x for x in links if (x.nodes - {node_id} or x.nodes) & graph.conflict_ids]
    page = pager.slice(links)
    omitted = Counter(x.rel for x in _ego_links(graph, node_id, depth, None))
    omitted.subtract(x.rel for x in links[: pager.end])
    return NeighborsResult(
        center=_card(graph, node_id),
        nodes=tuple(_card(graph, nid) for nid in sorted({n for x in page for n in x.nodes} - {node_id})),
        omitted_visible_link_counts={rel: count for rel, count in sorted(omitted.items()) if count},
        **_relations(page),
        **pager.footer(links),
    )


_PROVENANCE_WHY = {
    "author_stated": "The author stated this directly.",
    "text_explicit": "The manuscript says this explicitly.",
    "model_inferred": "A model inferred this from the story.",
    "reader_assumed": "A reader would assume this.",
    "from_memory": "This was recalled from memory.",
}
_STATUS_WHY = {
    "verified": "The quote matches its recorded hash.",
    "stale_hash": "The quote no longer matches its recorded hash.",
    "unverified_no_hash": "The passage has not been checked.",
    "inferred_no_quote": "No manuscript passage is recorded for it.",
}


def _grounded(rec: Record, span: SourceSpan | None) -> GroundedSpanDTO:
    if span is None:
        status = "inferred_no_quote"
    elif span.quote is None or span.sha256 is None:
        # Restricted projections drop the quote, so its hash cannot be checked there.
        status = "unverified_no_hash"
    else:
        matches = hashlib.sha256(span.quote.encode()).hexdigest() == span.sha256
        status = "verified" if matches else "stale_hash"
    where = (
        {}
        if span is None
        else {
            "doc_id": span.doc_id,
            "block_id": span.block_id,
            "start": span.start,
            "end": span.end,
            "cursor_start": span.cursor_start,
            "cursor_end": span.cursor_end,
            "quote": span.quote,
        }
    )
    return GroundedSpanDTO(
        record_id=rec.id,
        span_status=status,
        plain_english_why=f"{_PROVENANCE_WHY[rec.provenance]} {_STATUS_WHY[status]}",
        **where,
    )


def get_spans(
    store: KBStore,
    query: ViewQuery,
    record_ids: Iterable[str],
    limit: int = 25,
    cursor: str | None = None,
    *,
    cursor_key: bytes = PROCESS_CURSOR_KEY,
) -> GetSpansResult:
    """Show where records are grounded in the manuscript. Accepts node and edge IDs.

    Fails with `NOT_FOUND_OR_HIDDEN` when none of the IDs is visible.
    """
    wanted = sorted({normalize_id(r) for r in record_ids})
    if len(wanted) > MAX_PAGE:
        raise ValueError(f"record_ids accepts at most {MAX_PAGE} IDs, got {len(wanted)}")
    pager = _Pager(cursor_key, query, "get_spans", {"record_ids": wanted}, limit, cursor)
    graph = project_graph(store, query.projection)
    visible = [
        r for r in wanted if r in graph.records and (not query.conflicts_only or r in graph.conflict_ids)
    ]
    if not visible:
        raise ClusterError("NOT_FOUND_OR_HIDDEN")
    spans = [
        _grounded(graph.records[r], span) for r in visible for span in graph.records[r].spans or (None,)
    ]
    return GetSpansResult(
        spans=tuple(pager.slice(spans)),
        not_found_or_hidden=tuple(r for r in wanted if r not in visible),
        **pager.footer(spans),
    )
