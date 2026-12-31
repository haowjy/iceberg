"""Reads that work on a text project and on a `.loro` store alike."""

from __future__ import annotations

import unicodedata
from collections.abc import Callable, Iterable, Mapping, Sequence
from pathlib import Path
from typing import Any, Literal, Unpack, get_args

from .. import slices, spans, validator
from ..dsl import Detail, node_label, render_dsl, render_record
from ..errors import IcebergServiceError, IcebergValidationError, dump_diagnostics
from ..ids import validate_any_id, validate_node_id
from ..markdown import records_brief
from ..mermaid import Direction, View, to_mermaid
from ..projection_types import ProjectionKey
from ..projections import DEFAULT_LIMIT, NOT_FOUND_OR_HIDDEN, build_world_packet, check_limit, project_snapshot
from ..schema import (
    CommitmentTier,
    ContentRating,
    Node,
    NodeKind,
    QueryContext,
    Record,
    Snapshot,
    SourceSpan,
    Thread,
)
from ..store import KBReader
from ..validator import Pack
from ._common import (
    _EVERY_STATUS,
    _SET_ASIDE,
    ScopeArgs,
    _kind,
    _label,
    _projection,
    _with_budget,
)


def _pov_snapshot(store: KBReader, key: ProjectionKey) -> Snapshot:
    try:
        return project_snapshot(store, key)
    except LookupError as exc:
        raise IcebergServiceError(str(exc)) from exc


def _pov_brief(
    records: Iterable[Record], cid: str, key: ProjectionKey, detail: Detail, traces: Sequence[str] = ()
) -> str:
    records = list(records)
    who = next((_label(r) for r in records if r.id == cid), cid)
    cuts = {"page": key.as_of_page, "story time": key.as_of_story}
    when = ", ".join(f"{clock} {at}" for clock, at in cuts.items() if at is not None)
    title = f"What {who} may know{f', as of {when}' if when else ''}"
    return records_brief(title, records, notes=traces, names_only=detail == "names_only")


def get_pov(
    store: KBReader,
    char_id: str,
    *,
    place_id: str | None = None,
    char_ids: Sequence[str] | None = None,
    branch: str = "main",
    as_of_page: int | None = None,
    as_of_story: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
    max_content_rating: ContentRating | None = None,
    detail: Detail = "full",
    limit: int = DEFAULT_LIMIT,
    known_scene_only: bool = False,
    markdown: bool = False,
) -> dict[str, Any]:
    """What one character may see. Below `full` detail only the rendered text comes back.

    `markdown` renders a brief instead of Line-DSL. It holds nothing the Line-DSL does not.

    `place_id` and `char_ids` put the character in front of things they may never have met. Pass
    `known_scene_only` when the caller is not trusted to choose those.
    """
    cid = validate_node_id(char_id)
    key = _projection(
        store,
        branch=branch,
        mode="pov",
        pov=cid,
        page=as_of_page,
        story=as_of_story,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
        max_content_rating=max_content_rating,
    )
    if place_id is not None or char_ids:
        resolved_place = place_id
        if resolved_place is None:
            # Their own view: a place it leaves out must be neither used nor hinted at.
            edges = _pov_snapshot(store, key).edges.values()
            resolved_place = min(
                ((e.id, e.dst) for e in edges if e.rel == "located_at" and e.src == cid), default=(None, None)
            )[1]
            if resolved_place is None:
                raise IcebergServiceError(
                    f"place_id is required with char_ids when {cid!r} has no located_at place in this view",
                    advice=f"Provide a place for {cid}, or add a located_at edge for it first, "
                    "dated if the view has a cutoff",
                )
        try:
            packet = build_world_packet(
                store,
                resolved_place,
                char_ids or (),
                ctx=QueryContext(
                    branch_id=branch,
                    as_of_frontier=key.frontier,
                    as_of_page=as_of_page,
                    as_of_story=as_of_story,
                    include_tentative=include_tentative,
                    include_undated_reveals=include_undated_reveals,
                    max_content_rating=max_content_rating,
                ),
                pov_char_id=cid,
                limit=limit,
                known_scene_only=known_scene_only,
            )
        except (LookupError, ValueError) as exc:
            raise IcebergServiceError(str(exc)) from exc
        payload = {
            "mode": "world_packet",
            **({"packet": packet.model_dump(mode="json")} if detail == "full" else {}),
            "rendered": _pov_brief([i.record for i in packet.items], cid, key, detail, [t.text for t in packet.traces])
            if markdown
            else packet.render(detail),
        }
        return _with_budget(payload, returned=len(packet.items), truncated=packet.truncated)

    snap = _pov_snapshot(store, key)
    payload = {
        "mode": "snapshot",
        **({"snapshot": snap.model_dump(mode="json")} if detail == "full" else {}),
        "rendered": _pov_brief(snap.records.values(), cid, key, detail)
        if markdown
        else render_dsl(snap, detail, stance=True),
    }
    return _with_budget(payload, returned=len(snap.records), truncated=False)


def _check_kinds(kinds: Sequence[str] | None) -> None:
    valid = get_args(NodeKind)
    if unknown := [k for k in kinds or () if k not in valid]:
        raise IcebergServiceError(
            f"Unknown node kind: {', '.join(unknown)}", advice="Use the valid kinds only", valid_options=valid
        )


def _folded(*texts: str | None) -> str:
    return unicodedata.normalize("NFC", "\n".join(t for t in texts if t)).casefold()


def _searchable(n: Node) -> str:
    fields = ("name", "public_name", "summary", "text", "description", "statement")
    return _folded(n.id, *(getattr(n, f, None) for f in fields), *getattr(n, "aliases", ()), *n.tags)


def find_in_kb(
    store: KBReader,
    query_text: str,
    *,
    kinds: Sequence[NodeKind] | None = None,
    limit: int = DEFAULT_LIMIT,
    offset: int = 0,
    **scope: Unpack[ScopeArgs],
) -> dict[str, Any]:
    """The nodes whose visible text holds the most words of the query, each word matched anywhere in it."""
    key = _projection(store, **scope)
    _check_kinds(kinds)
    try:
        check_limit(limit)
    except ValueError as exc:
        raise IcebergServiceError(str(exc)) from exc
    if type(offset) is not int or offset < 0:
        raise IcebergServiceError(f"offset must be a non-negative integer, got {offset}")
    terms = set(_folded(query_text).split())
    # Only the projected nodes are read, so a hidden one cannot change a match, the order, pagination or `truncated`.
    ranked = []
    for nid, n in _pov_snapshot(store, key).nodes.items():
        text = _searchable(n)
        if (kinds is None or n.kind in kinds) and (hits := sum(term in text for term in terms)):
            ranked.append((-hits, nid, n))
    ranked.sort(key=lambda r: r[:2])
    page = ranked[offset : offset + limit]
    return {
        "frontier": key.frontier,
        "truncated": len(ranked) > offset + limit,
        "nodes": [{"node_id": nid, "kind": n.kind, "label": node_label(n)} for _, nid, n in page],
    }


# Each slice, the ID it starts from if it needs one, and the options only it takes.
_SLICES: dict[str, tuple[Callable[..., slices.SliceResult], str | None, tuple[str, ...]]] = {
    "what_knows": (slices.what_knows, "char_id", ()),
    "sightlines": (slices.sightlines, "place_id", ("max_hops",)),
    "open_setups": (slices.open_setups, None, ("commitment",)),
    "needs_plant": (slices.needs_plant, None, ("before_page",)),
    "readiness": (slices.readiness, None, ()),
    "reader_knows": (slices.reader_knows, None, ()),
    "trace_back": (slices.trace_back, "target_id", ("max_hops",)),
    "trace_forward": (slices.trace_forward, "target_id", ("max_hops",)),
    "relations": (slices.relations, "entity_id", ("kind",)),
}
SLICE_NAMES = tuple(_SLICES)


def run_slice(
    store: KBReader,
    slice_name: str,
    target_id: str | None = None,
    *,
    branch: str = "main",
    as_of_page: int | None = None,
    as_of_story: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
    max_content_rating: ContentRating | None = None,
    max_hops: int | None = None,
    kind: str | None = None,
    commitment: CommitmentTier | Literal["all"] | None = None,
    before_page: int | None = None,
    detail: Detail = "full",
    limit: int = DEFAULT_LIMIT,
) -> dict[str, Any]:
    """Run one author-side slice. For `readiness`, `as_of_page` is where the draft stands."""
    if slice_name not in _SLICES:
        raise IcebergServiceError(
            f"Unknown slice: {slice_name!r}", advice="Name one of the valid slices", valid_options=SLICE_NAMES
        )
    run, target, takes = _SLICES[slice_name]
    if target is not None and not target_id:
        raise IcebergServiceError(
            f"slice {slice_name!r} requires a {target} argument",
            advice=f"Name the record to start from, as in 'ikb slice {slice_name} ID'",
        )
    tiers = None
    if commitment is not None:
        tiers = ("promised", "ambient", "dropped") if commitment == "all" else (commitment,)
    given = {"max_hops": max_hops, "kind": kind, "commitment": tiers, "before_page": before_page}
    options = {k: v for k, v in given.items() if v is not None}
    if unused := sorted(options.keys() - set(takes)):
        raise IcebergServiceError(f"slice {slice_name!r} does not take {', '.join(unused)}")
    qctx = QueryContext(
        branch_id=branch,
        as_of_page=as_of_page,
        as_of_story=as_of_story,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
        max_content_rating=max_content_rating,
    )
    try:
        res = run(store, *([] if target is None else [target_id]), qctx, limit=limit, **options)
    except ValueError as exc:
        raise IcebergServiceError(str(exc)) from exc

    counts = {
        "nodes": len(res.nodes),
        "edges": len(res.edges),
        "deliveries": len(res.deliveries),
        "beliefs": len(res.beliefs),
        "reader_assertions": len(res.reader_assertions),
        "signals": len(res.signals),
    }
    payload = {
        "slice": slice_name,
        "frontier": res.ctx.as_of_frontier,
        "truncated": res.truncated,
        "counts": counts,
        **({"totals": res.totals} if res.totals else {}),
        "notes": res.notes,
        "dsl": res.to_dsl(detail),
    }
    return _with_budget(payload, returned=sum(counts.values()), truncated=res.truncated)


def _plants(snap: Snapshot, rec: Record) -> list[dict[str, Any]]:
    """What sets a record up: a Thread's setup, and whatever foreshadows it or its payoff."""
    via: dict[str, list[str]] = {}
    ends = [rec.id]
    if isinstance(rec, Thread):
        if rec.setup_event_id is not None:
            via.setdefault(rec.setup_event_id, []).append("setup_event_id")
        if rec.payoff_event_id is not None:
            ends.append(rec.payoff_event_id)
    for e in sorted(snap.edges.values(), key=lambda e: e.id):
        if e.rel == "foreshadows" and e.dst in ends:
            via.setdefault(e.src, []).append(e.id)
    records = snap.records
    replaced = {r.supersedes for r in records.values() if r.canon_status == "committed"}

    def current(rid: str) -> bool:
        # An idea that was set aside was often set aside with its plants.
        found = records.get(rid)
        return found is not None and rid not in replaced and (
            found.canon_status not in _SET_ASIDE or rec.canon_status in _SET_ASIDE
        )

    out = []
    for rid, links in via.items():
        links = [x for x in links if x == "setup_event_id" or current(x)]
        if not links or not current(rid):
            continue
        plant = records[rid]
        quoted = [plant, *(records[x] for x in links if x in records)]
        out.append(
            {
                "id": rid,
                "kind": _kind(plant),
                "label": _label(plant),
                "canon_status": plant.canon_status,
                "page": getattr(plant, "t_page", None),
                "via": links,
                "spans": [span for r in quoted for span in r.spans],
            }
        )
    return sorted(out, key=lambda p: (p["page"] is None, p["page"] or 0, p["id"]))


def recall_record(
    store: KBReader,
    record_id: str,
    *,
    root: str | Path | None = None,
    texts: Mapping[str, str] | None = None,
    **scope: Unpack[ScopeArgs],
) -> dict[str, Any]:
    """One record with its source quotes, and the quotes that planted it.

    The author view finds records of every status, the cutting-room floor included. `root` or
    `texts` also looks each quote up in the live prose.
    """
    rid = validate_any_id(record_id)
    key = _projection(store, **scope)
    try:
        if key.projection_mode == "author":
            snap = store.snapshot(
                QueryContext(
                    branch_id=key.branch_id,
                    as_of_frontier=key.frontier,
                    as_of_page=key.as_of_page,
                    as_of_story=key.as_of_story,
                    include_undated_reveals=key.include_undated_reveals,
                    max_content_rating=key.max_content_rating,
                    **_EVERY_STATUS,
                )
            )
        else:
            snap = project_snapshot(store, key)
        source = None if root is None and texts is None else spans.ProseSource(root=root, texts=texts)
    except (LookupError, spans.SpanError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    rec = snap.records.get(rid)
    if rec is None:
        raise IcebergServiceError(
            f"{NOT_FOUND_OR_HIDDEN}: {rid}",
            advice="Correct the ID, or search for it with 'ikb find'",
        )

    def shown(span: SourceSpan) -> dict[str, Any]:
        out = span.model_dump(mode="json", exclude_none=True)
        return out if source is None else {**out, "live": spans.locate(source, span)}

    plants = [{**p, "spans": [shown(s) for s in p["spans"]]} for p in _plants(snap, rec)]
    return {
        "id": rid,
        "kind": _kind(rec),
        "label": _label(rec),
        "canon_status": rec.canon_status,
        "rendered": render_record(rec),
        "spans": [shown(s) for s in rec.spans],
        "plants": plants,
    }


def export_mermaid(
    store: KBReader,
    *,
    view: View = "cluster",
    center_id: str | None = None,
    hops: int = 2,
    max_nodes: int = 35,
    direction: Direction = "LR",
    **scope: Unpack[ScopeArgs],
) -> str:
    key = _projection(store, **scope)
    try:
        return to_mermaid(
            store,
            key,
            view=view,
            center_id=center_id,
            hops=hops,
            max_nodes=max_nodes,
            direction=direction,
        )
    except (LookupError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc


def check_kb(store: KBReader, *, branch: str = "main", pack: Pack | None = None) -> dict[str, Any]:
    """Validate one branch of a store. Errors are raised; a text project is checked by `check_project`."""
    pack = pack or store.pack
    res = validator.validate_raw_maps(store.raw_maps(branch), pack=pack)
    payload = {
        "ok": res.ok,
        "branch_id": branch,
        "pack": pack,
        "frontier": store.head_frontier(branch),
        "error_count": len(res.errors),
        "warning_count": len(res.warnings),
        "diagnostics": dump_diagnostics(res.diagnostics),
    }
    if not res.ok:
        payload["advice"] = res.errors[0].advice
        raise IcebergValidationError(payload, f"Validation failed with {len(res.errors)} error(s)")
    return payload


def verify_spans(
    store: KBReader,
    *,
    root: str | Path | None = None,
    texts: Mapping[str, str] | None = None,
    doc_ids: Sequence[str] | None = None,
    branch: str = "main",
    report_untracked: bool = False,
) -> dict[str, Any]:
    """Check span links against live prose. Drift comes back as `ok: False`, not as an exception."""
    try:
        return spans.verify_spans(
            store,
            spans.ProseSource(root=root, texts=texts),
            branch=branch,
            doc_ids=doc_ids,
            report_untracked=report_untracked,
        )
    except spans.SpanError as exc:
        raise IcebergServiceError(str(exc)) from exc
