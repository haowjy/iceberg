"""Allowlisted read-only projections for writers and restricted views.

`slices.py` serves full-access author reads. This module decides what a point-of-view
character or a reader may see. The permission filter always runs before anything counts,
ranks or truncates records, and no surviving record keeps a reference to a hidden one.
"""

from __future__ import annotations

from collections import defaultdict, deque
from collections.abc import Callable, Iterable, Mapping
from typing import Any

from pydantic import Field

from .dsl import Detail, render_brief, render_record
from .ids import normalize_id
from .projection_types import ProjectionKey
from .schema import (
    BeliefAssertion,
    Char,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    Node,
    Object,
    Place,
    QueryContext,
    ReaderAssertion,
    Record,
    SignalAssertion,
    Snapshot,
    Thread,
    _StrictModel,
    known_edge_props,
)
from .store import Floors, KBReader

NOT_FOUND_OR_HIDDEN = "NOT_FOUND_OR_HIDDEN"
DEFAULT_LIMIT = 15

# Relations through which an Event names something the reader sees on the page.
_EVENT_NAMES_RELS = ("violates", "bound_by", "rationalizes")


def check_limit(limit: int) -> None:
    if type(limit) is not int or not 1 <= limit <= DEFAULT_LIMIT:
        raise ValueError(f"limit must be in [1, {DEFAULT_LIMIT}], got {limit}")


def project_snapshot(store: KBReader, projection: ProjectionKey) -> Snapshot:
    """Materialize exactly what `projection` may see at its pinned frontier."""
    query = QueryContext(
        branch_id=projection.branch_id,
        as_of_frontier=projection.frontier,
        as_of_story=projection.as_of_fabula_story,
        as_of_page=projection.as_of_syuzhet_page,
        include_tentative=projection.include_tentative,
        include_undated_reveals=projection.include_undated_reveals,
        max_content_rating=projection.max_content_rating,
    )
    snap, floors = store.dated_snapshot(query)
    if projection.projection_mode == "pov":
        assert projection.pov_char_id is not None
        return project_pov(snap, projection.pov_char_id, undated=undated_ids(snap, floors, query))
    if projection.projection_mode == "reader":
        assert projection.as_of_syuzhet_page is not None
        return _project_reader(
            snap,
            projection.as_of_syuzhet_page,
            # A reader follows the pages, so what has a page needs no story time.
            undated=undated_ids(snap, floors, query.model_copy(update={"as_of_story": None})),
            include_undated_reveals=projection.include_undated_reveals,
            include_quotes=projection.include_quotes,
        )
    return snap


def _is_hot_note(rec: Record | None) -> bool:
    """The author's reminder about the next session. It is not part of the story."""
    return isinstance(rec, Fact) and rec.role == "hot_note"


# Entities and rules stand outside time: a view reaches them only through records that are dated.
_TIMELESS = (Char, Place, Object, Group, Constraint)


def undated_ids(snap: Snapshot, floors: Mapping[str, Floors], q: QueryContext) -> frozenset[str]:
    """What may lie ahead of a cutoff for all anyone wrote down. Something dated must vouch for it."""
    if q.include_undated_reveals:
        return frozenset()
    return frozenset(
        rid
        for rid, r in snap.records.items()
        if not isinstance(r, _TIMELESS)
        and not (isinstance(r, Fact) and r.visibility == "common")
        and (
            (q.as_of_page is not None and floors[rid].page is None)
            or (q.as_of_story is not None and floors[rid].story is None)
        )
    )


def project_pov(
    snap: Snapshot, pov: str, scene: Iterable[str] = (), *, undated: frozenset[str] = frozenset()
) -> Snapshot:
    """What character `pov` may see; `scene` adds the entities a caller places in front of them.

    A Fact or Thread needs a reason to be here: it is common, they know it, or it is theirs to guess at.
    """
    if not isinstance(snap.nodes.get(pov), Char):
        raise LookupError(NOT_FOUND_OR_HIDDEN)
    # Being unaware or misremembering is the author's verdict, which the character cannot be told.
    beliefs = [
        b
        for b in snap.beliefs.values()
        if b.holder == pov and b.id not in undated and b.epistemic_state not in ("unaware", "misremembers")
    ]
    # Thinking something untrue gives no access to the record that says it is true.
    factual = [b for b in beliefs if b.modality == "factual" and b.epistemic_state != "believes_false"]
    known = {b.target for b in factual if b.epistemic_state == "knows_true"}
    guessed = {b.target for b in factual} - known
    deliveries = [d for d in snap.deliveries.values() if d.recipient_id == pov and d.id not in undated]
    received = {d.id for d in deliveries}
    observed = [b for b in factual if b.acquisition == "observed"]
    disclosed = {b.target for b in observed if b.delivery_id in received and b.epistemic_state == "knows_true"}
    witnessed = {d.event_id for d in deliveries} | {
        ref for b in observed for ref in (b.target, b.source_event)
    }
    dated_edges = [e for e in snap.edges.values() if e.id not in undated or e.id in disclosed]
    held = {e.dst for e in dated_edges if e.rel == "holds" and e.src == pov}

    def grasped(n: Fact | Thread) -> bool:
        return n.id in known or (n.visibility == "local" and n.id in guessed)

    def attended(n: Node | None) -> bool:
        if not isinstance(n, Event):
            return False
        # Turning up in someone's dream is not being there.
        present = n.staging_mode != "dream" and pov in _event_chars(n)
        return n.id in witnessed or (present and n.id not in undated)

    def permitted(n: Node) -> bool:
        if _is_hot_note(n):
            return False
        if isinstance(n, Fact):
            return n.visibility == "common" or grasped(n)
        if isinstance(n, Thread):
            open_to_them = n.visibility == "common" or (
                n.visibility == "local" and attended(snap.nodes.get(n.setup_event_id))
            )
            return grasped(n) or (open_to_them and n.id not in undated)
        if isinstance(n, Object):
            return not n.concealed or n.id in held or n.id in known
        if isinstance(n, Event):
            return attended(n)
        return True

    def edge_permitted(e: EdgeAssertion) -> bool:
        if e.rel == "member_of" and e.props.get("covert") is True:
            return e.src == pov or e.id in disclosed
        if e.rel == "violates":
            return e.src == pov or _is_public_relation(e, snap) or e.id in disclosed
        return e.rel != "relates_to" or pov in (e.src, e.dst) or _is_public_relation(e, snap) or e.id in disclosed

    allowed = {nid for nid, n in snap.nodes.items() if permitted(n)}
    node_edges = [
        e for e in dated_edges if e.src in allowed and e.dst in allowed and edge_permitted(e)
    ]
    warrant_edges = [
        e
        for e in dated_edges
        if e.rel == "implies" and e.src in allowed and e.dst in snap.edges and edge_permitted(e)
    ]
    edges = [*node_edges, *warrant_edges]

    # An entity shows up only if something visible leads from `pov` to it, so an unlinked
    # secret place or group leaves no trace. Everyone may know a rule, but sharing one with
    # a hidden group must not reveal the group, so nothing is reached through a Constraint.
    rules = {nid for nid in allowed if isinstance(snap.nodes[nid], Constraint)}
    links: dict[str, set[str]] = defaultdict(set)
    for e in node_edges:
        if e.src not in rules and e.dst not in rules:
            links[e.src].add(e.dst)
            links[e.dst].add(e.src)
    roots = {pov, *scene}
    roots.update(e.src for e in node_edges if e.id in disclosed)
    roots.update(nid for nid in known if isinstance(snap.nodes.get(nid), Object))
    for nid in allowed:
        n = snap.nodes[nid]
        if isinstance(n, (Event, Fact, Thread)):
            roots.add(nid)
        if isinstance(n, Event):
            links[nid].update(_event_chars(n))
            links[nid].add(n.location_id)
        elif isinstance(n, Place):
            links[nid].add(n.parent_place_id)
    visible = (distances(roots & allowed, links).keys() & allowed) | rules
    return _redacted(snap, visible, edges, deliveries, beliefs, [], signals=[], own_char=pov)


def _project_reader(
    snap: Snapshot,
    page: int,
    *,
    undated: frozenset[str] = frozenset(),
    include_undated_reveals: bool = False,
    include_quotes: bool = False,
) -> Snapshot:
    """What a reader who has finished `page` has been shown.

    `snap` is already cut at `page`, so its reader assertions are disclosed and dated
    (or undated when `include_undated_reveals` is enabled).
    """
    revealed = {r.target for r in snap.reader_assertions.values()}
    events = {
        nid
        for nid, n in snap.nodes.items()
        if isinstance(n, Event)
        and ((n.t_page is not None and n.t_page <= page) or (include_undated_reveals and n.t_page is None))
    }

    def edge_permitted(e: EdgeAssertion) -> bool:
        if e.rel == "member_of" and e.props.get("covert") is True:
            return e.id in revealed
        if e.rel in ("relates_to", "violates"):
            return _is_public_relation(e, snap) or e.id in revealed
        return True

    edges = [
        e for e in snap.edges.values() if (e.id not in undated or e.id in revealed) and edge_permitted(e)
    ]
    named = set(revealed)
    for eid in events:
        named.update(_event_chars(snap.nodes[eid]))
        named.add(snap.nodes[eid].location_id)
    for e in edges:
        if e.id in revealed:
            named.update((e.src, e.dst))
        elif e.rel in _EVENT_NAMES_RELS and e.src in events:
            named.add(e.dst)

    def permitted(n: Node) -> bool:
        if _is_hot_note(n):
            return False
        if isinstance(n, Event):
            return n.id in events
        if isinstance(n, Thread):
            return n.id in revealed or (n.visibility != "secret" and n.setup_event_id in events)
        if (isinstance(n, Fact) and n.visibility == "secret") or (isinstance(n, Object) and n.concealed):
            return n.id in revealed
        return n.id in named

    visible = {nid for nid, n in snap.nodes.items() if permitted(n)}
    signals = (
        s
        for s in snap.signals.values()
        if not s.secret
        and ((s.t_page is not None and s.t_page <= page) or (include_undated_reveals and s.t_page is None))
    )
    return _redacted(
        snap,
        visible,
        edges,
        [],
        [],
        snap.reader_assertions.values(),
        signals=signals,
        quote_page=page if include_quotes else None,
    )


def _quotable(rec: Record, page: int) -> bool:
    """Whether the record itself is dated, and by then. Anything else may be quoted from later text."""
    if isinstance(rec, (Event, SignalAssertion)):
        at = rec.t_page
    elif isinstance(rec, ReaderAssertion):
        at = rec.revealed_at_page
    else:
        return False
    return at is not None and at <= page


def _event_chars(e: Event) -> set[str]:
    """Everyone present. `mentions` are only talked about, so they witness nothing."""
    return {*e.actors, *e.participants, *e.observers, *e.kills, *e.posthumous_actors}


def _is_public_relation(e: EdgeAssertion, snap: Snapshot) -> bool:
    """A relation is public unless marked otherwise; one involving a Group must say so."""
    if any(isinstance(snap.nodes.get(x), Group) for x in (e.src, e.dst)):
        return e.props.get("public") is True
    return e.props.get("public") is not False


def node_links(snap: Snapshot) -> dict[str, set[str]]:
    """What each record is tied to, both ways, by an edge or by a field that names it."""
    links: dict[str, set[str]] = defaultdict(set)

    def link(a: str, *others: str | None) -> None:
        for b in others:
            if b is not None:
                links[a].add(b)
                links[b].add(a)

    for e in snap.edges.values():
        link(e.src, e.dst)
    for n in snap.nodes.values():
        if isinstance(n, Event):
            link(n.id, n.location_id, *sorted(_event_chars(n)))
        elif isinstance(n, Thread):
            link(n.id, n.setup_event_id, n.payoff_event_id, n.parent_id)
        elif isinstance(n, Group):
            link(n.id, n.leader_id, n.home_place_id)
        elif isinstance(n, Constraint):
            link(n.id, n.enforced_by)
        elif isinstance(n, Place):
            link(n.id, n.parent_place_id)
    return links


def distances(roots: Iterable[str], links: dict[str, set[str]]) -> dict[str, int]:
    dist = dict.fromkeys(roots, 0)
    queue = deque(sorted(dist))
    while queue:
        cur = queue.popleft()
        for nxt in links.get(cur, ()):
            if nxt is not None and nxt not in dist:
                dist[nxt] = dist[cur] + 1
                queue.append(nxt)
    return dist


def _redacted(
    snap: Snapshot,
    visible: set[str],
    edges: Iterable[EdgeAssertion],
    deliveries: Iterable[DeliveryRecord],
    beliefs: Iterable[BeliefAssertion],
    readers: Iterable[ReaderAssertion],
    signals: Iterable[SignalAssertion] = (),
    *,
    own_char: str | None = None,
    quote_page: int | None = None,
) -> Snapshot:
    """Pack the permitted records with private fields and hidden references removed."""
    ids = set(visible)

    def ref(target: str | None) -> str | None:
        return target if target in ids else None

    def refs(targets: tuple[str, ...]) -> tuple[str, ...]:
        return tuple(t for t in targets if t in ids)

    def clean(rec: Any, **changes: Any) -> Any:
        # A document's name can give away as much as its text, so a span stays only with a quote to show.
        # Later spans are appended when the record comes up again, perhaps chapters further on.
        quoted = quote_page is not None and _quotable(rec, quote_page)
        spans = tuple(sp for sp in rec.spans[:1] if quoted and sp.quote is not None)
        return _only_public(rec, **{"spans": spans, "frame_id": ref(rec.frame_id), **changes})

    def clean_edge(e: EdgeAssertion) -> EdgeAssertion:
        hide = () if e.props.get("waiver_ref") in ids else _WAIVER_PROPS
        known = known_edge_props(e.rel)
        return clean(e, props={k: v for k, v in e.props.items() if k in known and k not in hide})

    out_nodes = {
        nid: clean(n, **_node_changes(n, ref, refs, own_char))
        for nid in sorted(visible)
        for n in (snap.nodes[nid],)
    }
    edge_list = list(edges)
    out_edges: dict[str, EdgeAssertion] = {
        e.id: clean_edge(e) for e in edge_list if e.src in ids and e.dst in ids
    }
    while True:
        added = False
        for e in edge_list:
            if e.id not in out_edges and e.rel == "implies" and e.src in ids and e.dst in out_edges:
                out_edges[e.id] = clean_edge(e)
                added = True
        if not added:
            break
    out_edges = dict(sorted(out_edges.items()))
    ids |= out_edges.keys()
    # A delivery's summary can quote its fact, so the two are hidden together.
    out_deliveries = {
        d.id: clean(d, event_id=ref(d.event_id), addressed_to=refs(d.addressed_to))
        for d in deliveries
        if d.fact_id is None or d.fact_id in ids
    }
    ids |= out_deliveries.keys()

    # Follow target -> assertion, never the reverse: cycles cannot make themselves visible.
    dependents: dict[str, set[str]] = defaultdict(set)
    readers = tuple(readers)
    signals = tuple(signals)
    for assertion in (*signals, *readers):
        if assertion.target is None:
            ids.add(assertion.id)
        else:
            dependents[assertion.target].add(assertion.id)
    reachable = distances(ids, dependents)
    return Snapshot(
        branch_id=snap.branch_id,
        frontier=snap.frontier,
        nodes=out_nodes,
        edges=out_edges,
        deliveries=out_deliveries,
        beliefs={
            b.id: clean(
                b,
                source_event=ref(b.source_event),
                origin_event_id=ref(b.origin_event_id),
                delivery_id=ref(b.delivery_id),
            )
            for b in beliefs
            if b.target in ids
        },
        reader_assertions={r.id: clean(r, narrator_id=ref(r.narrator_id)) for r in readers if r.id in reachable},
        signals={s.id: clean(s) for s in signals if s.id in reachable},
    )


# What a restricted view may show of each record. A field that is not listed is reset to its
# default, so a new one stays hidden until someone decides who may see it. References, spans
# and props go through `_node_changes` and `_redacted`, which drop what names a hidden record.
_PUBLIC_BASE = frozenset(
    {
        "id",
        "canon_status",
        "content_rating",
        "provenance",
        "variance",
        "attestation",
        "valid_from_story",
        "valid_until_story",
        "valid_from_page",
        "valid_until_page",
    }
)
_PUBLIC_NAMED = _PUBLIC_BASE | {"kind", "name", "aliases", "lang"}
_PUBLIC_FIELDS: dict[type, frozenset[str]] = {
    # `social_role` is an author's note. That a `public_name` was used at all would give away the other name.
    Char: _PUBLIC_NAMED | {"lifecycle", "public_role", "external_id"},
    Place: _PUBLIC_NAMED | {"description", "external_id"},
    Object: _PUBLIC_NAMED | {"description", "unique", "concealed", "condition", "quantity", "external_id"},
    Event: _PUBLIC_BASE
    | {
        "kind",
        "summary",
        "t_story",
        "t_page",
        "role",
        "track",
        "turn_type",
        "staging_pos",
        "staging_mode",
        "temporal_rel",
        "duration_mode",
        "external_id",
    },
    Thread: _PUBLIC_BASE
    | {
        "kind",
        "summary",
        "status",
        "affect_type",
        "mode",
        "truth_mode",
        "track",
        "deadline",
        "visible_sign",
        "visibility",
    },
    Fact: _PUBLIC_BASE | {"kind", "text", "visibility", "truth_mode", "observable_sign"},
    Group: frozenset(
        {"id", "kind", "canon_status", "content_rating", "provenance", "name", "group_kind", "public_face"}
    ),
    Constraint: _PUBLIC_BASE
    | {
        "kind",
        "name",
        "description",
        "layer",
        "rigor",
        "statement",
        "cost_or_consequence",
        "observable_sign",
        "exception_or_dissent",
    },
    EdgeAssertion: _PUBLIC_BASE | {"src", "rel", "dst"},
    DeliveryRecord: _PUBLIC_BASE
    | {"recipient_id", "fact_id", "channel", "summary", "speech", "t_story", "seq"},
    BeliefAssertion: _PUBLIC_BASE
    | {"holder", "target", "epistemic_state", "value", "acquisition", "modality"},
    ReaderAssertion: _PUBLIC_BASE
    | {"target", "revealed_at_page", "reliability", "exposure", "framing", "omitted_by_narrator"},
    SignalAssertion: _PUBLIC_BASE
    | {
        "concept",
        "target",
        "t_page",
        "t_story",
        "value",
        "phase",
        "phase_label",
        "cycle",
        "note",
        "secret",
    },
}
# What a character also sees of themselves.
_OWN_FIELDS = ("wants", "motive", "wound", "blind_spots", "skills_and_limits", "boundaries", "voice_notes")
# These describe the waiver, so they go wherever it goes.
_WAIVER_PROPS = ("waiver_ref", "waiver_scope", "cost_note")


def _only_public(rec: Any, **changes: Any) -> Any:
    public = _PUBLIC_FIELDS[type(rec)]
    hidden = {
        name: info.get_default(call_default_factory=True)
        for name, info in type(rec).model_fields.items()
        if name not in public
    }
    return rec.model_copy(update={**hidden, **changes})


def _node_changes(
    n: Node,
    ref: Callable[[str | None], str | None],
    refs: Callable[[tuple[str, ...]], tuple[str, ...]],
    own_char: str | None,
) -> dict[str, Any]:
    """The fields of a visible node that depend on who is looking and what else they see."""
    if isinstance(n, Char):
        own = _OWN_FIELDS if n.id == own_char else ()
        return {
            **({"name": n.public_name, "aliases": ()} if n.public_name else {}),
            **{f: getattr(n, f) for f in own},
        }
    if isinstance(n, Group):
        return {"spans": (), "frame_id": None}
    if isinstance(n, Constraint):
        return {"enforced_by": ref(n.enforced_by)}
    if isinstance(n, Place):
        return {"parent_place_id": ref(n.parent_place_id)}
    if isinstance(n, Event):
        return {
            "location_id": ref(n.location_id),
            "referenced_event_id": ref(n.referenced_event_id),
            **{
                f: refs(getattr(n, f))
                for f in ("actors", "participants", "observers", "kills", "posthumous_actors", "mentions")
            },
        }
    if isinstance(n, Thread):
        # A thread still looks open to anyone who has not seen what ended it.
        endings = (n.payoff_event_id, *n.closed_by)
        unseen = any(x is not None and ref(x) is None for x in endings)
        return {
            "parent_id": ref(n.parent_id),
            "setup_event_id": ref(n.setup_event_id),
            "payoff_event_id": ref(n.payoff_event_id),
            "closed_by": () if unseen else refs(n.closed_by),
            **({"status": "open"} if unseen else {}),
        }
    return {}


class ObservableTrace(_StrictModel):
    """The outward sign of a Fact or Thread the character already knows of. A hidden one leaves none."""

    text: str = Field(min_length=1)


class WorldItem(_StrictModel):
    record: Record
    secret: bool = False


class WorldViewPacket(_StrictModel):
    """Bounded scene context for a writer, nearest records first.

    With `pov_char_id=None` the packet is author-only and marks secret records. Never give
    that packet to a drafter writing from one character's point of view.
    """

    place_id: str
    char_ids: tuple[str, ...]
    pov_char_id: str | None = None
    items: tuple[WorldItem, ...] = ()
    traces: tuple[ObservableTrace, ...] = ()
    truncated: bool = False

    def render(self, detail: Detail = "full") -> str:
        def line(rec: Record) -> str:
            return (
                render_record(rec)
                if detail == "full"
                else render_brief(rec, names_only=detail == "names_only", stance=self.pov_char_id is not None)
            )

        lines = [("[SECRET] " if i.secret else "") + line(i.record) for i in self.items]
        return "\n".join(lines + [f"observable: {t.text}" for t in self.traces])


def _is_secret(rec: Record) -> bool:
    if isinstance(rec, (Fact, Thread)):
        return rec.visibility == "secret"
    if isinstance(rec, SignalAssertion):
        return rec.secret
    if isinstance(rec, Object):
        return rec.concealed
    if isinstance(rec, EdgeAssertion):
        return (rec.rel == "member_of" and rec.props.get("covert") is True) or (
            rec.rel in ("relates_to", "violates") and rec.props.get("public") is False
        )
    return False


def build_world_packet(
    store: KBReader,
    place_id: str,
    char_ids: Iterable[str],
    ctx: QueryContext | None = None,
    pov_char_id: str | None = None,
    limit: int = DEFAULT_LIMIT,
    *,
    known_scene_only: bool = False,
) -> WorldViewPacket:
    """Collect the records nearest to a scene, filtered to what `pov_char_id` may see.

    The scene itself is shown to them, unless `known_scene_only` refuses one they do not know.
    """
    check_limit(limit)
    place = normalize_id(place_id)
    chars = tuple(normalize_id(c) for c in char_ids)
    pov = None if pov_char_id is None else normalize_id(pov_char_id)
    q = ctx or QueryContext()
    snap, floors = store.dated_snapshot(q)
    scene = {place, *chars} | ({pov} if pov else set())
    if pov is not None:
        snap = project_pov(snap, pov, () if known_scene_only else scene, undated=undated_ids(snap, floors, q))
    if not scene <= snap.nodes.keys():
        raise LookupError(NOT_FOUND_OR_HIDDEN)

    links = node_links(snap)
    hops = distances(scene, links)
    far = len(snap.nodes) + 1

    # Sort by hop. Within a hop, nodes come first, then traces, then records that mention nodes.
    ranked: list[tuple[int, int, str, WorldItem | ObservableTrace]] = []
    for order, records, ends in (
        (0, snap.nodes, lambda n: (n.id,)),
        (2, snap.edges, lambda e: (e.src, e.dst)),
        (3, snap.deliveries, lambda d: (d.recipient_id, d.event_id or d.fact_id or d.recipient_id)),
        (4, snap.beliefs, lambda b: (b.holder, b.target)),
        (5, snap.reader_assertions, lambda r: (r.target,)),
        (6, snap.signals, lambda s: (s.target,)),
    ):
        for rid, rec in records.items():
            if isinstance(rec, ReaderAssertion) and rec.exposure == "withheld":
                continue
            hop = max(hops.get(x, far) for x in ends(rec))
            ranked.append((hop, order, rid, WorldItem(record=rec, secret=pov is None and _is_secret(rec))))
    if pov is not None:
        for nid, n in snap.nodes.items():
            if sign := n.observable_sign if isinstance(n, Fact) else n.visible_sign if isinstance(n, Thread) else "":
                ranked.append((hops.get(nid, far), 1, nid, ObservableTrace(text=sign)))
    ranked.sort(key=lambda r: r[:3])
    kept = [r[3] for r in ranked[:limit]]
    return WorldViewPacket(
        place_id=place,
        char_ids=chars,
        pov_char_id=pov,
        items=tuple(k for k in kept if isinstance(k, WorldItem)),
        traces=tuple(k for k in kept if isinstance(k, ObservableTrace)),
        truncated=len(ranked) > limit,
    )
