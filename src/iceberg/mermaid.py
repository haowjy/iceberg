"""A Mermaid diagram of one projected view. It keeps names and links and drops the rest."""

from __future__ import annotations

import hashlib
import re
from collections import defaultdict
from typing import Literal, get_args

from .dsl import node_label
from .ids import normalize_id
from .projection_types import ProjectionKey
from .projections import NOT_FOUND_OR_HIDDEN, distances, node_links, project_snapshot
from .schema import Char, EdgeAssertion, Event, Object, Place, Snapshot, Thread
from .store import KBReader
from .validator import Pack, validate

type Direction = Literal["LR", "TD"]
type View = Literal["cluster", "causal", "dynamics"]

_HTML_TAG = re.compile(r"<[^>]*>")
_NOT_ID = re.compile(r"[^A-Za-z0-9_]+")


def _id(raw_id: str, prefix: str = "n") -> str:
    slug = _NOT_ID.sub("_", raw_id).strip("_")[:24] or "id"
    return f"{prefix}_{slug}_{hashlib.sha256(raw_id.encode()).hexdigest()[:6]}"


def _label(text: str, max_len: int = 64) -> str:
    text = " ".join(_HTML_TAG.sub("", text).split()).replace('"', "'")
    return (text if len(text) <= max_len else text[: max_len - 3].rstrip() + "...") or "unnamed"


def to_mermaid(
    store: KBReader,
    projection: ProjectionKey,
    *,
    view: View = "cluster",
    center_id: str | None = None,
    hops: int = 2,
    max_nodes: int = 35,
    direction: Direction = "LR",
) -> str:
    """Draw what `projection` may see, or what lies within `hops` of `center_id`.

    `cluster` boxes nodes by place and marks validator errors in red, `causal` draws an `implies` edge that
    backs another edge as a warrant on it, and `dynamics` charts signals.
    """
    for name, value, allowed in (("view", view, get_args(View.__value__)), ("direction", direction, get_args(Direction.__value__))):
        if value not in allowed:
            raise ValueError(f"{name} must be one of {', '.join(allowed)}, got {value!r}")
    if type(hops) is not int or hops < 0:
        raise ValueError(f"hops must be an integer >= 0, got {hops!r}")
    if type(max_nodes) is not int or max_nodes < 1:
        raise ValueError(f"max_nodes must be an integer >= 1, got {max_nodes!r}")
    snap = project_snapshot(store, projection)
    near = None if center_id is None else _near(snap, normalize_id(center_id), hops)
    if view == "dynamics":
        return _dynamics(snap, near)
    selected = sorted(snap.nodes if near is None else near)
    lines = [f"flowchart {direction}"]
    if len(selected) > max_nodes:
        lines.append(f"%% Truncated: showing {max_nodes} of {len(selected)} nodes; pass --center --hops to narrow")
    kept = selected[:max_nodes]
    draw = _causal if view == "causal" else _by_place
    return "\n".join(lines + draw(snap, kept, store.pack))


def _near(snap: Snapshot, center: str, hops: int) -> set[str]:
    if center not in snap.nodes:
        raise LookupError(NOT_FOUND_OR_HIDDEN)
    links = node_links(snap)
    for n in snap.nodes.values():
        extra = n.closed_by if isinstance(n, Thread) else (n.referenced_event_id,) if isinstance(n, Event) else ()
        for other in extra:
            if other is not None:
                links[n.id].add(other)
                links[other].add(n.id)
    for e in snap.edges.values():
        # A warrant concerns whatever the edge it backs connects.
        target = snap.edges.get(e.dst)
        seen = {e.id}
        while target is not None and target.id not in seen:
            seen.add(target.id)
            for end in (target.src, target.dst):
                links[e.src].add(end)
                links[end].add(e.src)
            target = snap.edges.get(target.dst)
    return {nid for nid, hop in distances((center,), links).items() if hop <= hops and nid in snap.nodes}


def _node(snap: Snapshot, nid: str) -> str:
    return f'{_id(nid)}["{_label(node_label(snap.nodes[nid]))}"]'


def _edges(snap: Snapshot, kept: list[str]) -> list[EdgeAssertion]:
    shown = set(kept)
    return [e for _, e in sorted(snap.edges.items()) if e.src in shown and e.dst in shown]


def _arrow(e: EdgeAssertion) -> str:
    return f"  {_id(e.src)} -->|{_label(e.rel, 32)}| {_id(e.dst)}"


def _homes(snap: Snapshot) -> dict[str, str]:
    """The place each node is boxed under: where it is, else where what it concerns is."""
    homes = {nid: nid for nid, n in snap.nodes.items() if isinstance(n, Place)}
    homes |= {n.id: n.location_id for n in snap.nodes.values() if isinstance(n, Event) and n.location_id in homes}
    # Without a cutoff the snapshot holds every past location, so the latest wins.
    at = [
        (e.valid_from_story is not None, e.valid_from_story or 0, e.valid_from_page is not None, e.valid_from_page or 0, e.id)
        for e in snap.edges.values()
        if e.rel == "located_at" and isinstance(snap.nodes.get(e.src), (Char, Object)) and e.dst in homes
    ]
    homes |= {e.src: e.dst for *_, eid in sorted(at) for e in (snap.edges[eid],)}
    # A fact may be about a rule, so rules are placed first.
    for rel in ("bound_by", "about"):
        ends = [(e.src, e.dst) if rel == "bound_by" else (e.dst, e.src) for e in snap.edges.values() if e.rel == rel]
        found = sorted((homes[known], new) for known, new in ends if known in homes)
        for place, new in found:
            homes.setdefault(new, place)
    return homes


def _by_place(snap: Snapshot, kept: list[str], pack: Pack) -> list[str]:
    homes = _homes(snap)
    boxes: dict[str, list[str]] = defaultdict(list)
    for nid in kept:
        boxes[homes.get(nid, "")].append(nid)
    lines = []
    for place, members in sorted(boxes.items()):
        title = node_label(snap.nodes[place]) if place else "Unassigned"
        lines.append(f'  subgraph {_id(place or "unassigned", "sg")}["{_label(title)}"]')
        lines += [f"    {_node(snap, nid)}" for nid in members]
        lines.append("  end")
    edges = _edges(snap, kept)
    lines += map(_arrow, edges)
    # Mermaid styles a link by its position among the links.
    position = len(edges)
    styles = []
    shown = set(kept)
    # Validating only what is visible, so an error cannot point to a hidden record.
    for d in validate(snap, pack=pack).errors:
        edge = snap.edges.get(d.subject_id)
        ends = (edge.src, edge.dst) if edge else (d.subject_id, *(w for w in d.witness_ids if w != d.subject_id and w in shown))
        if len(ends) < 2 or not shown.issuperset(ends[:2]):
            continue
        lines.append(f"  {_id(ends[0])} -.->|{_label(d.rule_id, 32)}| {_id(ends[1])}")
        styles.append(f"  linkStyle {position} stroke:#dc2626,stroke-width:2px,stroke-dasharray:5 5")
        position += 1
    return lines + styles


def _causal(snap: Snapshot, kept: list[str], _pack: Pack) -> list[str]:
    edges = _edges(snap, kept)
    lines = [f"  {_node(snap, nid)}" for nid in kept] + [_arrow(e) for e in edges]
    drawn = {e.id: (_id(e.src), _id(e.dst)) for e in edges}
    warrants = [
        e for _, e in sorted(snap.edges.items()) if e.rel == "implies" and e.dst in snap.edges and e.src in kept
    ]
    # A warrant can back another warrant, so each is drawn once its target is.
    while ready := [w for w in warrants if w.id not in drawn and w.dst in drawn]:
        for w in ready:
            mark = _id(w.id, "w")
            lines.append(f'  {mark}{{"{_label(f"warrant: {node_label(snap.nodes[w.src])}", 48)}"}}')
            lines.append(f"  {_id(w.src)} -.->|warrants| {mark}")
            *on, supported = drawn[w.dst]
            lines += [f"  {mark} -.->|on| {src}" for src in on]
            lines.append(f"  {mark} -.->|supports| {supported}")
            drawn[w.id] = (mark,)
    return lines


def _dynamics(snap: Snapshot, near: set[str] | None) -> str:
    signals = [s for s in snap.signals.values() if near is None or s.target is None or s.target in near]
    if not signals:
        raise ValueError("No signals to chart in this view")
    use_page = any(s.t_page is not None for s in signals)
    ordered = sorted(
        signals, key=lambda s: (s.t_page is None, s.t_page or 0, s.t_story is None, s.t_story or 0, s.id)
    )
    series: dict[tuple[str, str], dict[int, float]] = defaultdict(dict)
    for i, s in enumerate(ordered, 1):
        tick = s.t_page if use_page and s.t_page is not None else s.t_story if s.t_story is not None else i
        series[s.concept, s.target or ""][tick] = s.value
    ticks = sorted({tick for points in series.values() for tick in points})
    lines = ["xychart-beta", '    title "Story Dynamics"', f"    x-axis [{', '.join(map(str, ticks))}]"]
    for (concept, target), points in sorted(series.items()):
        value = next(iter(points.values()))
        values = [f"{(value := points.get(tick, value)):g}" for tick in ticks]
        about = node_label(snap.nodes[target]) if target in snap.nodes else target
        lines.append(f'    line "{_label(f"{concept} ({about})" if about else concept, 48)}" [{", ".join(values)}]')
    return "\n".join(lines)
