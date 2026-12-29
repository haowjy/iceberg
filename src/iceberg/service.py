"""Shared Iceberg v0.6 service layer backing the `iceberg`/`ikb` CLI, `ikb apply`, and `fastmcp`."""

from __future__ import annotations

import hashlib
import json
import math
import os
import shutil
from collections.abc import Callable, Mapping, Sequence
from pathlib import Path
from typing import Any, Literal, TypedDict, Unpack, get_args
from uuid import uuid4

import loro
from pydantic import TypeAdapter, ValidationError

from . import slices, spans, validator
from .clusters.index import ClusterError, Lens
from .clusters.tools import (
    ViewQuery,
    expand_cluster,
    find_nodes,
    list_clusters,
)
from .dsl import Detail, DSLParseError, dsl_to_op_batch, node_label, render_brief, render_dsl, render_record
from .errors import IcebergServiceError, IcebergValidationError, dump_diagnostics, invalid
from .ids import validate_any_id, validate_assertion_id, validate_node_id
from .ops import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SupersedeOp,
    UpsertNodeOp,
    WriteOp,
    WriteOpBatch,
)
from .projection_types import ProjectionKey, ProjectionMode
from .projections import NOT_FOUND_OR_HIDDEN, build_world_packet, project_snapshot
from .schema import (
    NODE_TYPES,
    AcquisitionKind,
    BeliefAssertion,
    BeliefModality,
    CanonStatus,
    CommitContext,
    CommitmentTier,
    ContentRating,
    DeliveryChannel,
    DeliveryRecord,
    Diagnostic,
    EdgeAssertion,
    EdgeRel,
    EpistemicState,
    ExposureKind,
    Node,
    NodeKind,
    Provenance,
    QueryContext,
    ReaderAssertion,
    Record,
    ReliabilityKind,
    SignalAssertion,
    Snapshot,
    SourceSpan,
    Thread,
    TransactionValidationResult,
)
from .store import (
    MAP_NAMES,
    KBStore,
    LoroKBStore,
    Maps,
    _branch_directory,
    decoding,
)
from .validator import Pack
from .viz_api import (
    ACHMatrixDTO,
    diff_projections,
    get_ach_matrix,
    get_dynamics_curves,
    to_mermaid,
)

McpProfile = Literal["compact", "pov-read", "author", "full"]
DEFAULT_KB_REL_PATH = Path(".iceberg/main.loro")
_NODE_ADAPTER: TypeAdapter[Node] = TypeAdapter(Node)
_RECORD_ADAPTERS: dict[str, TypeAdapter[Any]] = {
    "nodes": _NODE_ADAPTER,
    "edges": TypeAdapter(EdgeAssertion),
    "deliveries": TypeAdapter(DeliveryRecord),
    "beliefs": TypeAdapter(BeliefAssertion),
    "reader": TypeAdapter(ReaderAssertion),
    "signals": TypeAdapter(SignalAssertion),
}


def resolve_kb_path(kb_path: str | Path | None = None) -> Path:
    """Resolve the `.loro` KB path: explicit arg -> `IKB_PATH` env var -> `./.iceberg/main.loro`."""
    if kb_path is not None and str(kb_path).strip():
        return Path(kb_path)
    env_path = os.environ.get("IKB_PATH")
    if env_path and env_path.strip():
        return Path(env_path)
    return Path.cwd() / DEFAULT_KB_REL_PATH


def _detect_pack(path: Path) -> Pack:
    doc = loro.LoroDoc()
    with decoding(path):
        doc.import_(path.read_bytes())
    meta = doc.get_map("meta").get_value()
    pack = meta.get("pack", "fiction")
    if pack not in ("core", "fiction"):
        raise IcebergServiceError(f"Unsupported pack in {path}: {pack!r}")
    return pack


def open_store(kb_path: str | Path | None = None, *, pack: Pack | None = None) -> LoroKBStore:
    """Open an existing `LoroKBStore`; refuses to silently create a missing file."""
    path = resolve_kb_path(kb_path)
    if not path.exists():
        raise IcebergServiceError(
            f"KB not found at {path}. Run 'ikb init --kb {path}' first.",
            advice=f"Run 'ikb init --kb {path}', or pass --kb (or set IKB_PATH) to an existing KB",
        )
    detected = pack or _detect_pack(path)
    return LoroKBStore(path, pack=detected)


def build_commit_context(
    branch_id: str = "main",
    *,
    force_agent_restricted: bool = False,
    expected_frontier: str | None = None,
) -> CommitContext:
    """Construct a caller-owned `CommitContext`.

    Author override is enabled ONLY when `IKB_TRUST_MODE=author` AND `force_agent_restricted=False`.
    MCP servers must always pass `force_agent_restricted=True`.
    """
    if not force_agent_restricted and os.environ.get("IKB_TRUST_MODE") == "author":
        return CommitContext(
            branch_id=branch_id,
            max_provenance="author_stated",
            allow_trust_override=True,
            allow_formal_spec_write=True,
            allow_anachrony_exemption=True,
            expected_frontier=expected_frontier,
        )
    return CommitContext(
        branch_id=branch_id,
        max_provenance="model_inferred",
        allow_trust_override=False,
        allow_formal_spec_write=False,
        allow_anachrony_exemption=False,
        expected_frontier=expected_frontier,
    )


def parse_set_value(raw: str) -> Any:
    """Parse a `--set key=val` value: JSON when valid (arrays/objects/bools/ints/null), else string."""
    try:
        return json.loads(raw)
    except json.JSONDecodeError:
        return raw


def parse_set_pairs(pairs: Sequence[str]) -> dict[str, Any]:
    """Parse `key=val` CLI arguments into a patch dict."""
    out: dict[str, Any] = {}
    for item in pairs:
        if "=" not in item:
            raise IcebergServiceError(f"Invalid --set argument {item!r}; expected key=value")
        key, raw_val = item.split("=", 1)
        key = key.strip()
        if not key:
            raise IcebergServiceError(f"Empty key in --set argument {item!r}")
        out[key] = parse_set_value(raw_val)
    return out


def _validation_error_payload(
    validation: TransactionValidationResult,
    *,
    branch_id: str,
    frontier: str,
    conflict: bool = False,
    extra: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    payload: dict[str, Any] = {
        "ok": False,
        "advice": validation.new_errors[0].advice if validation.new_errors else None,
        "branch_id": branch_id,
        "frontier": frontier,
        "conflict": conflict,
        "new_errors": dump_diagnostics(validation.new_errors),
        "pre_existing_errors": dump_diagnostics(validation.pre_existing_errors),
        "warnings": dump_diagnostics(validation.warnings),
        "diagnostics": dump_diagnostics(validation.all_diagnostics),
    }
    if extra:
        payload.update(extra)
    return payload


def _build_span(doc: str | None, quote: str | None) -> SourceSpan | None:
    if quote is not None:
        if not doc or not doc.strip():
            raise IcebergServiceError(
                "doc is required whenever quote is provided",
                advice="Provide doc with the file the quote is from, relative to the manuscript folder",
            )
        return SourceSpan(doc_id=doc.strip(), quote=quote)
    return None


class ScopeArgs(TypedDict, total=False):
    """Who is looking, and from where. Every read that goes through a projection takes these."""

    branch: str
    mode: ProjectionMode
    pov: str | None
    page: int | None
    story: int | None
    include_tentative: bool
    include_undated_reveals: bool
    include_quotes: bool
    max_content_rating: ContentRating | None


def _projection(store: KBStore, **scope: Unpack[ScopeArgs]) -> ProjectionKey:
    branch = scope.get("branch", "main")
    try:
        return ProjectionKey(
            branch_id=branch,
            frontier=store.head_frontier(branch),
            projection_mode=scope.get("mode", "author"),
            pov_char_id=scope.get("pov"),
            as_of_syuzhet_page=scope.get("page"),
            as_of_fabula_story=scope.get("story"),
            include_tentative=scope.get("include_tentative", False),
            include_undated_reveals=scope.get("include_undated_reveals", False),
            include_quotes=scope.get("include_quotes", False),
            max_content_rating=scope.get("max_content_rating"),
        )
    except ValidationError as exc:
        raise IcebergServiceError("; ".join(e["msg"].removeprefix("Value error, ") for e in exc.errors())) from exc


# These grow with the whole branch, so their size would say something about hidden records.
BRANCH_POSITION = {"frontier", "pinned_frontier", "next_cursor"}


def _with_budget(payload: dict[str, Any], *, returned: int, truncated: bool) -> dict[str, Any]:
    """Add what the response costs to read. It counts only what the response itself holds."""

    def content(value: Any) -> Any:
        if isinstance(value, dict):
            return {k: content(v) for k, v in value.items() if k not in BRANCH_POSITION}
        return value

    text = json.dumps(content(payload), ensure_ascii=False)
    size = len(text.encode("utf-8"))
    budget = {
        "chars": len(text),
        "utf8_bytes": size,
        "est_tokens": math.ceil(size / 4),
        "returned_records": returned,
        "truncated": truncated,
    }
    return {**payload, "budget": budget}


def _no_record(record_id: str, branch: str) -> IcebergServiceError:
    return IcebergServiceError(
        f"Record {record_id!r} not found on branch {branch!r}",
        advice=f"Correct the ID (search with 'ikb find'), or name the branch that has {record_id}",
    )


def _find_in_maps(maps: Maps, record_id: str) -> tuple[str, str] | None:
    for name in MAP_NAMES:
        if record_id in maps[name]:
            return name, maps[name][record_id]
    return None


def _pinned(store: KBStore, branch: str, commit_ctx: CommitContext | None) -> tuple[CommitContext, str]:
    """A context that refuses the write if the branch moves after it was read at the returned head."""
    ctx = commit_ctx or build_commit_context(branch)
    head = store.head_frontier(ctx.branch_id)
    if ctx.expected_frontier is None:
        ctx = ctx.model_copy(update={"expected_frontier": head})
    return ctx, head


def _commit_or_raise(
    store: KBStore,
    batch: WriteOpBatch,
    ctx: CommitContext,
    *,
    dry_run: bool = False,
    extra: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    res = store.commit(batch, ctx, dry_run=dry_run)
    if not res.ok:
        raise IcebergValidationError(
            _validation_error_payload(
                res.validation,
                branch_id=res.branch_id,
                frontier=res.frontier,
                conflict=res.conflict,
                extra=extra,
            )
        )
    out: dict[str, Any] = {
        "ok": True,
        "branch_id": res.branch_id,
        "frontier": res.frontier,
        "warnings": dump_diagnostics(res.validation.warnings),
        "pre_existing_errors": dump_diagnostics(res.validation.pre_existing_errors),
    }
    if extra:
        out.update(extra)
    return out


# ---------------------------------------------------------------------------
# Init / Store
# ---------------------------------------------------------------------------
def init_kb(
    kb_path: str | Path | None = None,
    *,
    pack: Pack = "fiction",
    force: bool = False,
) -> dict[str, Any]:
    path = resolve_kb_path(kb_path)
    if path.exists():
        if not force:
            raise IcebergServiceError(f"KB already exists at {path} (pass --force to overwrite)")
        path.unlink()
        branches_dir = _branch_directory(path)
        if branches_dir.is_dir():
            shutil.rmtree(branches_dir)
    store = LoroKBStore(path, pack=pack)
    return {
        "ok": True,
        "kb_path": str(path),
        "pack": pack,
        "frontier": store.head_frontier("main"),
    }


# ---------------------------------------------------------------------------
# Typed Write Verbs
# ---------------------------------------------------------------------------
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
        node = _NODE_ADAPTER.validate_json(json.dumps(data, allow_nan=False))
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
        replacement: Record = _RECORD_ADAPTERS[map_name].validate_json(json.dumps(data, allow_nan=False))
        op = SupersedeOp(target_id=oid, replacement=replacement)
    except ValidationError as exc:
        raise invalid(f"replacement for {oid}", exc) from exc

    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(op,)),
        ctx,
        extra={"old_id": oid, "new_id": replacement.id},
    )


# ---------------------------------------------------------------------------
# Batch Apply & Check
# ---------------------------------------------------------------------------
def _bad_dsl(exc: DSLParseError) -> IcebergServiceError:
    line = str(exc).partition(":")[0]
    if isinstance(exc.__cause__, ValidationError):
        return invalid(f"record on {line.lower()}", exc.__cause__)
    return IcebergServiceError(
        str(exc), advice=f"Correct {line.lower()}; 'iceberg skill show schema' has the form of every DSL line"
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


# ---------------------------------------------------------------------------
# Read / Scope / Cluster-Zoom / Slices / ACH / Mermaid
# ---------------------------------------------------------------------------
def get_pov(
    store: KBStore,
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
    limit: int = slices.DEFAULT_LIMIT,
    known_scene_only: bool = False,
) -> dict[str, Any]:
    """What one character may see. Below `full` detail only the rendered text comes back.

    `place_id` and `char_ids` put the character in front of things they may never have met. Pass
    `known_scene_only` when the caller is not trusted to choose those.
    """
    cid = validate_node_id(char_id)
    if place_id is not None or char_ids:
        qctx = QueryContext(
            branch_id=branch,
            as_of_page=as_of_page,
            as_of_story=as_of_story,
            include_tentative=include_tentative,
            include_undated_reveals=include_undated_reveals,
            max_content_rating=max_content_rating,
        )
        resolved_place = place_id
        if resolved_place is None:
            snap = store.snapshot(qctx)
            for e in sorted(snap.edges.values(), key=lambda x: x.id):
                if e.rel == "located_at" and e.src == cid:
                    resolved_place = e.dst
                    break
            if resolved_place is None:
                raise IcebergServiceError(
                    f"place_id is required with char_ids when {cid!r} has no located_at place",
                    advice=f"Provide a place for {cid}, or add a located_at edge for it first",
                )
        try:
            packet = build_world_packet(
                store,
                resolved_place,
                char_ids or (),
                ctx=qctx,
                pov_char_id=cid,
                limit=limit,
                known_scene_only=known_scene_only,
            )
        except (LookupError, ValueError) as exc:
            raise IcebergServiceError(str(exc)) from exc
        payload = {
            "mode": "world_packet",
            **({"packet": packet.model_dump(mode="json")} if detail == "full" else {}),
            "rendered": packet.render(detail),
        }
        return _with_budget(payload, returned=len(packet.items), truncated=packet.truncated)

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
    try:
        snap = project_snapshot(store, key)
    except LookupError as exc:
        raise IcebergServiceError(str(exc)) from exc
    payload = {
        "mode": "snapshot",
        **({"snapshot": snap.model_dump(mode="json")} if detail == "full" else {}),
        "rendered": render_dsl(snap, detail),
    }
    return _with_budget(payload, returned=len(snap.records), truncated=False)


def _check_kinds(kinds: Sequence[str] | None) -> None:
    valid = get_args(NodeKind)
    if unknown := [k for k in kinds or () if k not in valid]:
        raise IcebergServiceError(
            f"Unknown node kind: {', '.join(unknown)}", advice="Use the valid kinds only", valid_options=valid
        )


def find_in_kb(
    store: KBStore,
    query_text: str,
    *,
    kinds: Sequence[NodeKind] | None = None,
    limit: int = 15,
    **scope: Unpack[ScopeArgs],
) -> dict[str, Any]:
    key = _projection(store, **scope)
    _check_kinds(kinds)
    try:
        res = find_nodes(store, ViewQuery(projection=key), query_text, kinds=kinds, limit=limit)
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    return res.model_dump(mode="json")


def list_kb_clusters(
    store: KBStore,
    *,
    lens: Lens = "place",
    page_size: int = 25,
    **scope: Unpack[ScopeArgs],
) -> dict[str, Any]:
    key = _projection(store, **scope)
    try:
        res = list_clusters(store, ViewQuery(projection=key), lens=lens, page_size=page_size)
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    return res.model_dump(mode="json")


def expand_kb_cluster(
    store: KBStore,
    cluster_id: str,
    *,
    kinds: Sequence[NodeKind] | None = None,
    limit: int = 50,
    detail: Detail = "full",
    **scope: Unpack[ScopeArgs],
) -> dict[str, Any]:
    key = _projection(store, **scope)
    _check_kinds(kinds)
    try:
        res = expand_cluster(store, ViewQuery(projection=key), cluster_id, kinds=kinds, limit=limit)
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    lists = ("nodes", "constraints", "open_threads")
    payload = res.model_dump(mode="json")
    if detail != "full":
        del payload["edge_attrs"], payload["ports"]
    if detail == "names_only":
        del payload["relations"]
        for name in lists:
            payload[name] = [{k: c[k] for k in ("node_id", "kind", "label", "flags")} for c in payload[name]]
    return _with_budget(payload, returned=sum(len(payload[x]) for x in lists), truncated=res.truncated)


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
    store: KBStore,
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
    limit: int = slices.DEFAULT_LIMIT,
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


_EVERY_STATUS = {
    "include_tentative": True,
    "include_hypothetical": True,
    "include_superseded": True,
    "include_shelved": True,
    "include_rejected": True,
}
_SET_ASIDE = ("shelved", "rejected")


def _kind(rec: Record) -> str:
    return rec.kind if isinstance(rec, NODE_TYPES) else type(rec).__name__


def _label(rec: Record) -> str:
    return node_label(rec) if isinstance(rec, NODE_TYPES) else render_brief(rec, names_only=True)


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
    store: KBStore,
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
                    as_of_page=key.as_of_syuzhet_page,
                    as_of_story=key.as_of_fabula_story,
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
            advice=f"Correct the ID (search with 'ikb find'), or ask for a view that may show {rid}",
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


def get_ach(
    store: KBStore,
    hypotheses: Sequence[str],
    *,
    diagnostic_only: bool = False,
    **scope: Unpack[ScopeArgs],
) -> ACHMatrixDTO:
    key = _projection(store, **scope)
    try:
        return get_ach_matrix(store, ViewQuery(projection=key), hypotheses, diagnostic_only=diagnostic_only)
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc


def format_ach_table(matrix: ACHMatrixDTO) -> str:
    """Render an `ACHMatrixDTO` as a clean Markdown table."""
    if not matrix.hypotheses:
        return "(no hypotheses)"
    headers = ["Evidence", "Diag", *(f"{h.hypothesis_id} (C:{h.contradicts_count})" for h in matrix.hypotheses)]
    lines = [
        "| " + " | ".join(headers) + " |",
        "| " + " | ".join("---" for _ in headers) + " |",
    ]
    for row in matrix.rows:
        cells = []
        for c in row.cells:
            cell_txt = c.state
            if c.warrant_ids:
                cell_txt += f" [W:{len(c.warrant_ids)}]"
            cells.append(cell_txt)
        diag_mark = "yes" if row.diagnostic else "no"
        ev_label = f"{row.evidence_id}: {row.label[:40]}"
        lines.append("| " + " | ".join([ev_label, diag_mark, *cells]) + " |")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# Branching, Diff & 3-Way Semantic Merge
# ---------------------------------------------------------------------------
def list_kb_branches(store: KBStore) -> dict[str, Any]:
    return {"branches": store.list_branches()}


def create_kb_branch(store: KBStore, name: str, *, from_branch: str = "main") -> dict[str, Any]:
    try:
        frontier = store.create_branch(name, from_branch=from_branch)
    except ValueError as exc:
        raise IcebergServiceError(str(exc)) from exc
    return {"ok": True, "branch_id": name, "from_branch": from_branch, "fork_frontier": frontier}


def diff_branches(
    store: KBStore,
    branch_a: str,
    branch_b: str,
    *,
    curves: bool = False,
    epistemic: bool = False,
    max_content_rating: ContentRating | None = None,
) -> dict[str, Any]:
    try:
        key_a, key_b = (
            _projection(store, branch=b, include_tentative=True, max_content_rating=max_content_rating)
            for b in (branch_a, branch_b)
        )
        diff_dto = diff_projections(store, key_a, key_b)
    except (ValueError, ClusterError) as exc:
        raise IcebergServiceError(str(exc)) from exc

    out: dict[str, Any] = {
        "branch_a": branch_a,
        "branch_b": branch_b,
        "frontier_a": key_a.frontier,
        "frontier_b": key_b.frontier,
        "added_ids": list(diff_dto.added_ids),
        "removed_ids": list(diff_dto.removed_ids),
        "changed_ids": list(diff_dto.changed_ids),
        "truncated": diff_dto.truncated,
    }

    if curves:
        def _curves_map(key: ProjectionKey) -> dict[tuple[str, str | None], list[dict[str, Any]]]:
            try:
                dto = get_dynamics_curves(store, ViewQuery(projection=key))
            except ClusterError:
                return {}
            return {
                (s.concept, s.target_id): [p.model_dump(mode="json") for p in s.points]
                for s in dto.series
            }

        ca, cb = _curves_map(key_a), _curves_map(key_b)
        curve_diffs: list[dict[str, Any]] = []
        for k in sorted(ca.keys() | cb.keys(), key=lambda x: (x[0], x[1] is None, x[1] or "")):
            if ca.get(k) != cb.get(k):
                curve_diffs.append(
                    {
                        "concept": k[0],
                        "target_id": k[1],
                        "branch_a_points": ca.get(k, []),
                        "branch_b_points": cb.get(k, []),
                    }
                )
        out["curves_diff"] = curve_diffs

    if epistemic:
        snap_a = store.snapshot(
            QueryContext(
                branch_id=branch_a,
                as_of_frontier=key_a.frontier,
                include_tentative=True,
                max_content_rating=key_a.max_content_rating,
            )
        )
        snap_b = store.snapshot(
            QueryContext(
                branch_id=branch_b,
                as_of_frontier=key_b.frontier,
                include_tentative=True,
                max_content_rating=key_b.max_content_rating,
            )
        )
        all_bids = sorted(snap_a.beliefs.keys() | snap_b.beliefs.keys())
        belief_diffs: list[dict[str, Any]] = []
        for bid in all_bids:
            ba, bb = snap_a.beliefs.get(bid), snap_b.beliefs.get(bid)
            if ba != bb:
                belief_diffs.append(
                    {
                        "belief_id": bid,
                        "branch_a": None if ba is None else ba.model_dump(mode="json"),
                        "branch_b": None if bb is None else bb.model_dump(mode="json"),
                    }
                )
        out["epistemic_diff"] = belief_diffs

    return out


def merge_kb_branch(
    store: KBStore,
    source_branch: str,
    *,
    into_branch: str = "main",
    dry_run: bool = False,
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    ctx = commit_ctx or build_commit_context(into_branch)
    try:
        res = store.merge_branch(source_branch, into_branch=into_branch, commit_ctx=ctx, dry_run=dry_run)
    except ValueError as exc:
        raise IcebergServiceError(str(exc)) from exc

    payload: dict[str, Any] = {
        "ok": res.ok,
        "dry_run": dry_run,
        "source_branch": res.source_branch,
        "target_branch": res.target_branch,
        "base_frontier": res.base_frontier,
        "source_frontier": res.source_frontier,
        "target_frontier": res.target_frontier,
        "conflicts": [c.model_dump(mode="json") for c in res.conflicts],
        "new_errors": dump_diagnostics(res.validation.new_errors) if res.validation else [],
        "pre_existing_errors": dump_diagnostics(res.validation.pre_existing_errors) if res.validation else [],
        "warnings": dump_diagnostics(res.validation.warnings) if res.validation else [],
        "diagnostics": dump_diagnostics(res.validation.all_diagnostics) if res.validation else [],
    }
    if not res.ok:
        if res.conflicts:
            first = res.conflicts[0]
            fix = (
                f"Edit {first.record_id} so it reads the same on {source_branch} and {into_branch}"
                if first.kind == "key_conflict"
                else f"Reject or shelve all but one of the records that supersede {first.record_id}"
            )
            payload = {"ok": False, "advice": f"{fix}, then merge again", **payload}
        elif payload["new_errors"]:
            payload = {"ok": False, "advice": payload["new_errors"][0]["advice"], **payload}
        raise IcebergValidationError(payload, f"Merge of {source_branch!r} into {into_branch!r} failed")
    return payload


# ---------------------------------------------------------------------------
# Mermaid & Interop (Export / Import)
# ---------------------------------------------------------------------------
def export_mermaid(
    store: KBStore,
    *,
    view: Literal["cluster", "causal", "dynamics"] = "cluster",
    cluster_id: str | None = None,
    center_id: str | None = None,
    hops: int = 2,
    max_nodes: int = 35,
    direction: Literal["LR", "TD"] = "LR",
    **scope: Unpack[ScopeArgs],
) -> str:
    key = _projection(store, **scope)
    try:
        return to_mermaid(
            store,
            ViewQuery(projection=key),
            view=view,
            cluster_id=cluster_id,
            center_id=center_id,
            hops=hops,
            max_nodes=max_nodes,
            direction=direction,
        )
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc


def export_kb(
    store: KBStore,
    *,
    fmt: Literal["jsonl", "dsl", "loro"] = "jsonl",
    branch: str = "main",
    shallow: bool = False,
) -> str | bytes:
    if fmt == "jsonl":
        return store.export_jsonl(branch)
    if fmt == "dsl":
        snap = store.snapshot(
            QueryContext(branch_id=branch, include_tentative=True, include_hypothetical=True)
        )
        return render_dsl(snap)
    if fmt == "loro":
        return store.export_loro_bytes(branch, shallow=shallow)
    raise IcebergServiceError(f"Unsupported export format: {fmt!r}")


def _jsonl_to_op_batch(text: str) -> WriteOpBatch:
    ops: list[WriteOp] = []
    for line_no, raw_line in enumerate(text.splitlines(), start=1):
        line = raw_line.strip()
        if not line:
            continue
        try:
            obj = json.loads(line)
        except json.JSONDecodeError as exc:
            raise IcebergServiceError(f"Line {line_no}: invalid JSON: {exc}") from exc
        if not isinstance(obj, dict):
            raise IcebergServiceError(f"Line {line_no}: expected JSON object")
        try:
            if "kind" in obj:
                ops.append(UpsertNodeOp(node=_NODE_ADAPTER.validate_json(line)))
            elif "rel" in obj:
                ops.append(AssertEdgeOp(edge=EdgeAssertion.model_validate_json(line)))
            elif "channel" in obj:
                ops.append(RecordDeliveryOp(delivery=DeliveryRecord.model_validate_json(line)))
            elif "epistemic_state" in obj:
                ops.append(AssertBeliefOp(belief=BeliefAssertion.model_validate_json(line)))
            elif "exposure" in obj or "reliability" in obj:
                ops.append(AssertReaderKnowledgeOp(assertion=ReaderAssertion.model_validate_json(line)))
            elif "concept" in obj:
                ops.append(AssertSignalOp(signal=SignalAssertion.model_validate_json(line)))
            else:
                raise IcebergServiceError(f"Line {line_no}: cannot infer record type from keys {sorted(obj)}")
        except ValidationError as exc:
            raise invalid(f"record on line {line_no}", exc) from exc
    return WriteOpBatch(ops=tuple(ops))


def import_kb(
    store: KBStore,
    file_path: str | Path,
    *,
    fmt: Literal["auto", "loro", "jsonl", "dsl"] = "auto",
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    path = Path(file_path)
    if not path.exists():
        raise IcebergServiceError(f"Import file not found: {path}")
    raw_bytes = path.read_bytes()

    resolved_fmt = fmt
    if resolved_fmt == "auto":
        if path.suffix.lower() == ".loro" or raw_bytes.startswith(b"loro"):
            resolved_fmt = "loro"
        else:
            try:
                decoded = raw_bytes.decode("utf-8").lstrip()
            except UnicodeDecodeError:
                resolved_fmt = "loro"
            else:
                resolved_fmt = "jsonl" if decoded.startswith("{") else "dsl"

    ctx = commit_ctx or build_commit_context(branch)
    if resolved_fmt == "loro":
        if not ctx.allow_trust_override:
            diag = Diagnostic(
                rule_id="E1_TRUST_VIOLATION",
                code="binary-import-untrusted",
                severity="error",
                subject_id=branch,
                message="Binary .loro import requires author trust mode (IKB_TRUST_MODE=author)",
                advice=f"Import into {branch} as JSONL or DSL, or have the author run the import "
                "with IKB_TRUST_MODE=author",
            )
            val = TransactionValidationResult(ok=False, new_errors=(diag,), all_diagnostics=(diag,))
            raise IcebergValidationError(
                _validation_error_payload(
                    val,
                    branch_id=branch,
                    frontier=store.head_frontier(branch),
                    extra={"format": "loro"},
                ),
                diag.message,
            )
        try:
            frontier = store.import_loro_bytes(branch, raw_bytes)
        except ValueError as exc:
            raise IcebergServiceError(f"Loro import failed: {exc}") from exc
        return {"ok": True, "format": "loro", "branch_id": branch, "frontier": frontier}

    text = raw_bytes.decode("utf-8")
    if resolved_fmt == "jsonl":
        batch = _jsonl_to_op_batch(text)
    elif resolved_fmt == "dsl":
        try:
            batch = dsl_to_op_batch(text)
        except DSLParseError as exc:
            raise _bad_dsl(exc) from exc
    else:
        raise IcebergServiceError(f"Unsupported import format: {resolved_fmt!r}")

    return _commit_or_raise(
        store,
        batch,
        ctx,
        extra={"format": resolved_fmt, "op_count": len(batch.ops)},
    )


# ---------------------------------------------------------------------------
# Prose <-> KB links (`spans.py`)
# ---------------------------------------------------------------------------
def verify_spans(
    store: KBStore,
    *,
    root: str | Path | None = None,
    texts: Mapping[str, str] | None = None,
    doc_ids: Sequence[str] | None = None,
    branch: str = "main",
    report_untracked: bool = False,
    update_stamps: bool = False,
    check_coverage: bool = False,
    stamps_path: str | Path | None = None,
) -> dict[str, Any]:
    """Check span links against live prose. Drift comes back as `ok: False`, not as an exception."""
    try:
        return spans.verify_spans(
            store,
            spans.ProseSource(root=root, texts=texts),
            branch=branch,
            doc_ids=doc_ids,
            report_untracked=report_untracked,
            update_stamps=update_stamps,
            check_coverage=check_coverage,
            stamps_path=stamps_path,
        )
    except spans.SpanError as exc:
        raise IcebergServiceError(str(exc)) from exc


def verify_agency(
    store: KBStore,
    *,
    root: str | Path | None = None,
    texts: Mapping[str, str] | None = None,
    branch: str = "main",
) -> dict[str, Any]:
    """Check author confirmations of locked speech. A failed gate comes back as `ok: False`."""
    try:
        return spans.verify_agency(store, spans.ProseSource(root=root, texts=texts), branch=branch)
    except spans.SpanError as exc:
        raise IcebergServiceError(str(exc)) from exc


def splice_prose(
    edits: Sequence[Mapping[str, Any]],
    *,
    root: str | Path | None = None,
    texts: Mapping[str, str] | None = None,
    dry_run: bool = False,
) -> dict[str, Any]:
    """Apply all edits or none; refused edits raise `IcebergValidationError` with one entry each."""
    try:
        return spans.apply_splices(spans.ProseSource(root=root, texts=texts), edits, dry_run=dry_run)
    except spans.SpliceError as exc:
        raise IcebergValidationError(
            {
                "ok": False,
                "advice": "Read the prose again and rebuild the refused edits from its current text",
                "error": str(exc),
                "errors": exc.errors,
            },
            str(exc),
        ) from exc
    except spans.SpanError as exc:
        raise IcebergServiceError(str(exc)) from exc


def preview_rename(
    old_name: str,
    new_name: str,
    *,
    root: str | Path | None = None,
    texts: Mapping[str, str] | None = None,
) -> dict[str, Any]:
    """Preview a whole-word rename across the prose; `edits` feeds `splice_prose`."""
    try:
        source = spans.ProseSource(root=root, texts=texts)
        return spans.preview_entity_rename(source.flat_texts(), old_name, new_name)
    except spans.SpanError as exc:
        raise IcebergServiceError(str(exc)) from exc
