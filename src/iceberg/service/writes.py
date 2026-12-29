"""Typed write verbs, workshop lifecycle, scaffolding teardown, batch apply, and validation."""

from __future__ import annotations

import hashlib
import json
from collections.abc import Mapping, Sequence
from typing import Any, Literal, get_args
from uuid import uuid4

from pydantic import ValidationError

from .. import validator
from .._store_format import NODE_ADAPTER, RECORD_ADAPTERS
from ..dsl import DSLParseError, dsl_to_op_batch
from ..errors import IcebergServiceError, IcebergValidationError, dump_diagnostics, invalid
from ..ids import validate_any_id, validate_assertion_id, validate_node_id
from ..ops import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SupersedeOp,
    UpsertNodeOp,
    WriteOpBatch,
)
from ..schema import (
    AcquisitionKind,
    BeliefAssertion,
    BeliefModality,
    CanonStatus,
    CommitContext,
    ContentRating,
    DeliveryChannel,
    DeliveryRecord,
    EdgeAssertion,
    EdgeRel,
    EpistemicState,
    ExposureKind,
    NodeKind,
    Provenance,
    QueryContext,
    ReaderAssertion,
    Record,
    ReliabilityKind,
    SignalAssertion,
)
from ..store import KBStore, Maps
from ..validator import Pack
from ._common import (
    _EVERY_STATUS,
    _SET_ASIDE,
    _bad_dsl,
    _build_span,
    _commit_or_raise,
    _find_in_maps,
    _kind,
    _label,
    _no_record,
    _pinned,
    build_commit_context,
)


def upsert_node(
    store: KBStore,
    node_id: str,
    *,
    kind: NodeKind | None = None,
    updates: Mapping[str, Any] | None = None,
    doc: str | None = None,
    quote: str | None = None,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    """Patch-style node upsert: merges updates into existing record and preserves `formal_spec`."""
    nid = validate_node_id(node_id)
    if updates and "id" in updates and updates["id"] != nid:
        raise ValueError(f"Cannot change node id from {nid!r} to {updates['id']!r}")
    span = _build_span(doc, quote)
    ctx, head = _pinned(store, branch, commit_ctx)
    maps = store.raw_maps(ctx.branch_id, as_of_frontier=head)
    existing_raw = maps["nodes"].get(nid)

    if existing_raw is not None:
        data: dict[str, Any] = json.loads(existing_raw)
        if kind is not None:
            data["kind"] = kind
        if updates:
            data.update(updates)
    else:
        if kind is None:
            raise IcebergServiceError(
                f"kind is required when creating new node {nid!r}",
                advice=f"Specify kind to create {nid}, or correct the ID if it should exist already",
                valid_options=get_args(NodeKind),
            )
        data = {"id": nid, "kind": kind}
        if updates:
            data.update(updates)

    if span is not None:
        spans = list(data.get("spans") or [])
        spans.append(span.model_dump(mode="json"))
        data["spans"] = spans

    try:
        node = NODE_ADAPTER.validate_json(json.dumps(data, allow_nan=False))
    except ValidationError as exc:
        raise invalid(f"node {nid}", exc) from exc

    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(UpsertNodeOp(node=node),)),
        ctx,
        extra={"id": node.id, "kind": node.kind, "created": existing_raw is None},
    )


def assert_edge(
    store: KBStore,
    src: str,
    rel: EdgeRel,
    dst: str,
    *,
    edge_id: str | None = None,
    props: Mapping[str, Any] | None = None,
    doc: str | None = None,
    quote: str | None = None,
    idempotency_key: str | None = None,
    canon_status: CanonStatus = "committed",
    provenance: Provenance = "model_inferred",
    scaffolding: bool = False,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    span = _build_span(doc, quote)
    if edge_id is not None:
        eid = validate_assertion_id(edge_id)
    elif idempotency_key is not None:
        digest = hashlib.sha256(idempotency_key.encode("utf-8")).hexdigest()[:24]
        eid = f"^e_{digest}"
    else:
        eid = f"^e_{uuid4().hex}"

    payload: dict[str, Any] = {
        "id": eid,
        "src": src,
        "rel": rel,
        "dst": dst,
        "props": dict(props) if props else {},
        "canon_status": canon_status,
        "provenance": provenance,
        "scaffolding": scaffolding,
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        edge = EdgeAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise invalid("edge", exc) from exc

    ctx = commit_ctx or build_commit_context(branch)
    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(AssertEdgeOp(edge=edge),)),
        ctx,
        extra={"id": edge.id, "src": edge.src, "rel": edge.rel, "dst": edge.dst},
    )


def assert_belief(
    store: KBStore,
    holder: str,
    epistemic_state: EpistemicState,
    target: str,
    *,
    acquisition: AcquisitionKind,
    belief_id: str | None = None,
    source_event: str | None = None,
    origin_event_id: str | None = None,
    delivery_id: str | None = None,
    modality: BeliefModality = "factual",
    value: str | bool | int | float | None = None,
    doc: str | None = None,
    quote: str | None = None,
    canon_status: CanonStatus = "committed",
    provenance: Provenance = "model_inferred",
    scaffolding: bool = False,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    span = _build_span(doc, quote)
    bid = validate_assertion_id(belief_id) if belief_id is not None else f"^b_{uuid4().hex}"
    payload: dict[str, Any] = {
        "id": bid,
        "holder": holder,
        "epistemic_state": epistemic_state,
        "target": target,
        "acquisition": acquisition,
        "modality": modality,
        "value": value,
        "source_event": source_event,
        "origin_event_id": origin_event_id,
        "delivery_id": delivery_id,
        "canon_status": canon_status,
        "provenance": provenance,
        "scaffolding": scaffolding,
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        belief = BeliefAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise invalid("belief", exc) from exc

    ctx = commit_ctx or build_commit_context(branch)
    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(AssertBeliefOp(belief=belief),)),
        ctx,
        extra={"id": belief.id, "holder": belief.holder, "target": belief.target},
    )


def record_delivery(
    store: KBStore,
    recipient_id: str,
    channel: DeliveryChannel,
    *,
    summary: str,
    delivery_id: str | None = None,
    speech: str | None = None,
    event_id: str | None = None,
    fact_id: str | None = None,
    t_story: int | None = None,
    seq: int = 0,
    addressed_to: Sequence[str] = (),
    doc: str | None = None,
    quote: str | None = None,
    canon_status: CanonStatus = "committed",
    provenance: Provenance = "model_inferred",
    scaffolding: bool = False,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    span = _build_span(doc, quote)
    did = validate_assertion_id(delivery_id) if delivery_id is not None else f"^d_{uuid4().hex}"
    payload: dict[str, Any] = {
        "id": did,
        "recipient_id": recipient_id,
        "channel": channel,
        "summary": summary,
        "speech": speech,
        "event_id": event_id,
        "fact_id": fact_id,
        "t_story": t_story,
        "seq": seq,
        "addressed_to": list(addressed_to),
        "canon_status": canon_status,
        "provenance": provenance,
        "scaffolding": scaffolding,
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        delivery = DeliveryRecord.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise invalid("delivery", exc) from exc

    ctx = commit_ctx or build_commit_context(branch)
    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(RecordDeliveryOp(delivery=delivery),)),
        ctx,
        extra={"id": delivery.id, "recipient_id": delivery.recipient_id, "channel": delivery.channel},
    )


def assert_reader(
    store: KBStore,
    target: str,
    *,
    reader_id: str | None = None,
    exposure: ExposureKind = "prominent",
    revealed_at_page: int | None = None,
    narrator_id: str | None = None,
    reliability: ReliabilityKind = "reliable",
    framing: str = "",
    omitted_by_narrator: bool = False,
    doc: str | None = None,
    quote: str | None = None,
    canon_status: CanonStatus = "committed",
    provenance: Provenance = "model_inferred",
    scaffolding: bool = False,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    span = _build_span(doc, quote)
    rid = validate_assertion_id(reader_id) if reader_id is not None else f"^r_{uuid4().hex}"
    payload: dict[str, Any] = {
        "id": rid,
        "target": target,
        "exposure": exposure,
        "revealed_at_page": revealed_at_page,
        "narrator_id": narrator_id,
        "reliability": reliability,
        "framing": framing,
        "omitted_by_narrator": omitted_by_narrator,
        "canon_status": canon_status,
        "provenance": provenance,
        "scaffolding": scaffolding,
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        assertion = ReaderAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise invalid("reader assertion", exc) from exc

    ctx = commit_ctx or build_commit_context(branch)
    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(AssertReaderKnowledgeOp(assertion=assertion),)),
        ctx,
        extra={"id": assertion.id, "target": assertion.target, "revealed_at_page": assertion.revealed_at_page},
    )


def assert_signal(
    store: KBStore,
    concept: str,
    value: float,
    *,
    signal_id: str | None = None,
    target: str | None = None,
    t_page: int | None = None,
    t_story: int | None = None,
    phase: float | None = None,
    phase_label: str = "",
    cycle: int | None = None,
    note: str = "",
    secret: bool = False,
    doc: str | None = None,
    quote: str | None = None,
    canon_status: CanonStatus = "committed",
    provenance: Provenance = "model_inferred",
    scaffolding: bool = False,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    span = _build_span(doc, quote)
    sid = validate_assertion_id(signal_id) if signal_id is not None else f"^s_{uuid4().hex}"
    payload: dict[str, Any] = {
        "id": sid,
        "concept": concept,
        "value": float(value),
        "target": target,
        "t_page": t_page,
        "t_story": t_story,
        "phase": phase,
        "phase_label": phase_label,
        "cycle": cycle,
        "note": note,
        "secret": secret,
        "canon_status": canon_status,
        "provenance": provenance,
        "scaffolding": scaffolding,
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        signal = SignalAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise invalid("signal", exc) from exc

    ctx = commit_ctx or build_commit_context(branch)
    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(AssertSignalOp(signal=signal),)),
        ctx,
        extra={"id": signal.id, "concept": signal.concept, "value": signal.value},
    )


def _affected(result: Mapping[str, Any]) -> list[dict[str, Any]]:
    return [w for w in result["warnings"] if w["rule_id"] in ("R7_STALE_DEPENDENCY", "R7_REOPENABLE_BRANCH")]


def _set_aside(
    store: KBStore,
    record_id: str,
    status: Literal["shelved", "rejected"],
    reason: str | None,
    branch: str,
    commit_ctx: CommitContext | None,
) -> dict[str, Any]:
    rid = validate_any_id(record_id)
    ctx = commit_ctx or build_commit_context(branch)
    op = SetCanonStatusOp(target_id=rid, canon_status=status, provenance=ctx.max_provenance, reason=reason)
    res = _commit_or_raise(store, WriteOpBatch(ops=(op,)), ctx)
    return {
        **res,
        "id": rid,
        "canon_status": status,
        **({} if reason is None else {"reason": reason}),
        "affected_dependents": _affected(res),
    }


def retract_record(
    store: KBStore,
    record_id: str,
    *,
    reason: str | None = None,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    """Rule a record out. The reason is saved with it, so nobody pitches it again unknowingly."""
    return _set_aside(store, record_id, "rejected", reason, branch, commit_ctx)


def shelve_record(
    store: KBStore,
    record_id: str,
    *,
    reason: str | None = None,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    """Keep a good idea for another place: out of canon, listed in the workshop."""
    return _set_aside(store, record_id, "shelved", reason, branch, commit_ctx)


def list_workshop(
    store: KBStore,
    *,
    status: Literal["shelved", "rejected"] | None = None,
    tags: Sequence[str] | None = None,
    limit: int = 50,
    branch: str = "main",
    max_content_rating: ContentRating | None = None,
) -> dict[str, Any]:
    """What was set aside and why. With `tags`, only nodes that carry at least one of them."""
    if type(limit) is not int or not 1 <= limit <= 100:
        raise IcebergServiceError(f"limit must be in [1, 100], got {limit}")
    snap = store.snapshot(
        QueryContext(
            branch_id=branch,
            include_shelved=status != "rejected",
            include_rejected=status != "shelved",
            max_content_rating=max_content_rating,
        )
    )
    wanted = None if tags is None else set(tags)
    found = [
        r
        for r in sorted(snap.records.values(), key=lambda r: r.id)
        if r.canon_status in _SET_ASIDE and (wanted is None or wanted & set(getattr(r, "tags", ())))
    ]
    return {
        "branch_id": branch,
        "frontier": snap.frontier,
        "total": len(found),
        "truncated": len(found) > limit,
        "items": [
            {
                "id": r.id,
                "kind": _kind(r),
                "label": _label(r),
                "canon_status": r.canon_status,
                "reason": r.disposition_reason,
                "tags": list(getattr(r, "tags", ())),
                "scaffolding": r.scaffolding,
            }
            for r in found[:limit]
        ],
    }


def revive_record(
    store: KBStore,
    record_id: str,
    *,
    status: Literal["tentative", "hypothetical", "committed"] = "tentative",
    reason: str | None = None,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    """Bring a shelved or rejected record back. What the author set aside, only the author revives."""
    rid = validate_any_id(record_id)
    ctx, head = _pinned(store, branch, commit_ctx)
    snap = store.snapshot(QueryContext(branch_id=ctx.branch_id, as_of_frontier=head, **_EVERY_STATUS))
    rec = snap.records.get(rid)
    if rec is None:
        raise _no_record(rid, ctx.branch_id)
    if rec.canon_status not in _SET_ASIDE:
        raise IcebergServiceError(f"{rid} is {rec.canon_status}, not shelved or rejected")
    op = SetCanonStatusOp(target_id=rid, canon_status=status, provenance=ctx.max_provenance, reason=reason)
    res = _commit_or_raise(store, WriteOpBatch(ops=(op,)), ctx)
    return {**res, "id": rid, "canon_status": status, "was": rec.canon_status, "was_because": rec.disposition_reason}


def dismantle_scaffolding(
    store: KBStore,
    root_id: str,
    *,
    status: Literal["shelved", "rejected"] = "shelved",
    reason: str | None = None,
    dry_run: bool = False,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    """Set aside a scaffolding record and all scaffolding that rests on it, in one commit.

    Anything that rests on it and is not scaffolding stops the whole teardown.
    """
    rid = validate_any_id(root_id)
    ctx, head = _pinned(store, branch, commit_ctx)
    records = store.snapshot(
        QueryContext(branch_id=ctx.branch_id, as_of_frontier=head, **_EVERY_STATUS)
    ).records
    root = records.get(rid)
    if root is None:
        raise _no_record(rid, ctx.branch_id)
    if root.canon_status in _SET_ASIDE:
        raise IcebergServiceError(f"{rid} is already {root.canon_status}")
    if not root.scaffolding:
        raise IcebergServiceError(f"{rid} is not marked scaffolding; use shelve or retract for a single record")

    def removable(x: str | None) -> bool:
        r = records.get(x)
        return r is not None and r.scaffolding and r.canon_status not in _SET_ASIDE

    doomed = {rid}
    while True:
        # Setting a replacement aside puts the version before it back in force.
        stack = list(doomed)
        while stack:
            older = records[stack.pop()].supersedes
            if older not in doomed and removable(older):
                doomed.add(older)
                stack.append(older)
        batch = WriteOpBatch(
            ops=tuple(
                SetCanonStatusOp(
                    target_id=x,
                    canon_status=status,
                    provenance=ctx.max_provenance,
                    reason=f"Dismantled with {rid}" if reason is None else reason,
                )
                for x in sorted(doomed)
            )
        )
        # Ask the validator what a teardown would leave dangling, so this follows every reference it checks.
        trial = store.commit(batch, ctx, dry_run=True)
        resting = {
            d.subject_id
            for d in trial.validation.new_errors
            if d.code in ("ref-inactive", "predecessor-unusable") and doomed & set(d.witness_ids)
        }
        more = {x for x in resting - doomed if removable(x)}
        if not more:
            break
        doomed |= more

    result = _commit_or_raise(
        store,
        batch,
        ctx,
        dry_run=dry_run,
        extra={"root": rid, "dry_run": dry_run, "blocked_by": sorted(resting)},
    )
    left = {x: r for x, r in records.items() if x not in doomed and r.canon_status not in _SET_ASIDE}
    replaced = {r.supersedes for r in left.values()}
    return {
        **{k: v for k, v in result.items() if k != "blocked_by"},
        "canon_status": status,
        "dismantled": sorted(doomed),
        "restored": sorted({records[x].supersedes for x in doomed} & left.keys()),
        "remaining_scaffolding": sorted(x for x, r in left.items() if r.scaffolding and x not in replaced),
        "affected_dependents": _affected(result),
    }


def _mint_successor_id(maps: Maps, old_id: str) -> str:
    all_ids = {rid for entries in maps.values() for rid in entries}
    version = 2
    while True:
        candidate = f"{old_id}_v{version}"
        if candidate not in all_ids:
            return candidate
        version += 1


def supersede_record(
    store: KBStore,
    old_id: str,
    *,
    replacement_json: str | Mapping[str, Any] | None = None,
    new_id: str | None = None,
    updates: Mapping[str, Any] | None = None,
    doc: str | None = None,
    quote: str | None = None,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    oid = validate_any_id(old_id)
    span = _build_span(doc, quote)
    ctx, head = _pinned(store, branch, commit_ctx)
    maps = store.raw_maps(ctx.branch_id, as_of_frontier=head)
    found = _find_in_maps(maps, oid)
    if found is None:
        raise _no_record(oid, ctx.branch_id)
    map_name, existing_raw = found

    if replacement_json is not None:
        if isinstance(replacement_json, str):
            try:
                data = json.loads(replacement_json)
            except json.JSONDecodeError as exc:
                raise IcebergServiceError(f"Invalid replacement JSON: {exc}") from exc
        else:
            data = dict(replacement_json)
        if not isinstance(data, dict):
            raise IcebergServiceError("Replacement JSON must be an object")
        if new_id is not None:
            data["id"] = new_id
        elif "id" not in data:
            data["id"] = _mint_successor_id(maps, oid)
        data.setdefault("supersedes", oid)
    else:
        data = json.loads(existing_raw)
        if map_name == "nodes" and data.get("kind") == "Constraint":
            data["formal_spec"] = None
        if updates:
            data.update(updates)
        data["id"] = new_id or _mint_successor_id(maps, oid)
        data["supersedes"] = oid

    if span is not None:
        spans = list(data.get("spans") or [])
        spans.append(span.model_dump(mode="json"))
        data["spans"] = spans

    try:
        replacement: Record = RECORD_ADAPTERS[map_name].validate_json(json.dumps(data, allow_nan=False))
        op = SupersedeOp(target_id=oid, replacement=replacement)
    except ValidationError as exc:
        raise invalid(f"replacement for {oid}", exc) from exc

    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(op,)),
        ctx,
        extra={"old_id": oid, "new_id": replacement.id},
    )


def apply_batch(
    store: KBStore,
    text: str,
    *,
    fmt: Literal["auto", "json", "dsl"] = "auto",
    branch: str = "main",
    dry_run: bool = False,
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    stripped = text.lstrip()
    if not stripped:
        raise IcebergServiceError("Empty input for apply")
    resolved_fmt = ("json" if stripped.startswith("{") else "dsl") if fmt == "auto" else fmt
    try:
        batch = (
            WriteOpBatch.model_validate_json(text)
            if resolved_fmt == "json"
            else dsl_to_op_batch(text)
        )
    except ValidationError as exc:
        raise invalid("batch", exc) from exc
    except DSLParseError as exc:
        raise _bad_dsl(exc) from exc

    ctx = commit_ctx or build_commit_context(branch)
    return _commit_or_raise(
        store,
        batch,
        ctx,
        dry_run=dry_run,
        extra={"dry_run": dry_run, "format": resolved_fmt, "op_count": len(batch.ops)},
    )


def check_kb(
    store: KBStore,
    *,
    branch: str = "main",
    pack: Pack | None = None,
) -> dict[str, Any]:
    effective_pack = pack or store.pack
    maps = store.raw_maps(branch)
    frontier = store.head_frontier(branch)
    res = validator.validate_raw_maps(maps, pack=effective_pack)
    payload = {
        "ok": res.ok,
        "branch_id": branch,
        "pack": effective_pack,
        "frontier": frontier,
        "error_count": len(res.errors),
        "warning_count": len(res.warnings),
        "diagnostics": dump_diagnostics(res.diagnostics),
    }
    if not res.ok:
        payload = {"ok": False, "advice": res.errors[0].advice, **payload}
        raise IcebergValidationError(payload, f"Validation failed with {len(res.errors)} error(s)")
    return payload
