"""Shared Iceberg v0.6 service layer backing the `iceberg`/`ikb` CLI, `ikb apply`, and `fastmcp`."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any, Literal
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
from .dsl import DSLParseError, dsl_to_op_batch, render_dsl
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
from .projections import build_world_packet, project_snapshot
from .schema import (
    AcquisitionKind,
    BeliefAssertion,
    BeliefModality,
    CanonStatus,
    CommitContext,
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
    SourceSpan,
    TransactionValidationResult,
)
from .store import (
    MAP_NAMES,
    KBStore,
    LoroKBStore,
    Maps,
)
from .validator import Pack
from .viz_api import (
    ACHMatrixDTO,
    diff_projections,
    get_ach_matrix,
    get_dynamics_curves,
    to_mermaid,
)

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


class IcebergServiceError(Exception):
    """Usage, IO, or lookup error (CLI exit code 1)."""


class IcebergValidationError(Exception):
    """Validation or merge-conflict failure carrying structured repair JSON (CLI exit code 2)."""

    def __init__(self, payload: dict[str, Any], message: str = "Validation failed") -> None:
        super().__init__(message)
        self.payload = payload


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
        raise IcebergServiceError(f"KB not found at {path}. Run 'ikb init --kb {path}' first.")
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


def _dump_diags(diags: Sequence[Diagnostic]) -> list[dict[str, Any]]:
    return [d.model_dump(mode="json") for d in diags]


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
        "branch_id": branch_id,
        "frontier": frontier,
        "conflict": conflict,
        "new_errors": _dump_diags(validation.new_errors),
        "pre_existing_errors": _dump_diags(validation.pre_existing_errors),
        "warnings": _dump_diags(validation.warnings),
        "diagnostics": _dump_diags(validation.all_diagnostics),
    }
    if extra:
        payload.update(extra)
    return payload


def _build_span(doc: str | None, quote: str | None) -> SourceSpan | None:
    if quote is not None:
        if not doc or not doc.strip():
            raise IcebergServiceError("--doc is required whenever --quote is provided")
        return SourceSpan(doc_id=doc.strip(), quote=quote)
    return None


def _make_projection_key(
    store: KBStore,
    *,
    branch: str = "main",
    mode: ProjectionMode = "author",
    pov: str | None = None,
    page: int | None = None,
    story: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
) -> ProjectionKey:
    return ProjectionKey(
        branch_id=branch,
        frontier=store.head_frontier(branch),
        projection_mode=mode,
        pov_char_id=pov,
        as_of_syuzhet_page=page,
        as_of_fabula_story=story,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )


def _find_in_maps(maps: Maps, record_id: str) -> tuple[str, str] | None:
    for name in MAP_NAMES:
        if record_id in maps[name]:
            return name, maps[name][record_id]
    return None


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
        "warnings": _dump_diags(res.validation.warnings),
        "pre_existing_errors": _dump_diags(res.validation.pre_existing_errors),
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
        branches_dir = path.parent / "branches"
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
    ctx = commit_ctx or build_commit_context(branch)
    head = store.head_frontier(ctx.branch_id)
    maps = store.raw_maps(ctx.branch_id, as_of_frontier=head)
    if ctx.expected_frontier is None:
        ctx = ctx.model_copy(update={"expected_frontier": head})
    existing_raw = maps["nodes"].get(nid)

    if existing_raw is not None:
        data: dict[str, Any] = json.loads(existing_raw)
        if kind is not None:
            data["kind"] = kind
        if updates:
            data.update(updates)
    else:
        if kind is None:
            raise IcebergServiceError(f"--kind is required when creating new node {nid!r}")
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
        raise IcebergServiceError(f"Invalid node payload for {nid!r}: {exc}") from exc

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
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        edge = EdgeAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise IcebergServiceError(f"Invalid edge payload: {exc}") from exc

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
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        belief = BeliefAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise IcebergServiceError(f"Invalid belief payload: {exc}") from exc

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
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        delivery = DeliveryRecord.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise IcebergServiceError(f"Invalid delivery payload: {exc}") from exc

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
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        assertion = ReaderAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise IcebergServiceError(f"Invalid reader assertion payload: {exc}") from exc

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
        "spans": [span.model_dump(mode="json")] if span is not None else [],
    }
    try:
        signal = SignalAssertion.model_validate_json(json.dumps(payload, allow_nan=False))
    except ValidationError as exc:
        raise IcebergServiceError(f"Invalid signal payload: {exc}") from exc

    ctx = commit_ctx or build_commit_context(branch)
    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(AssertSignalOp(signal=signal),)),
        ctx,
        extra={"id": signal.id, "concept": signal.concept, "value": signal.value},
    )


def retract_record(
    store: KBStore,
    record_id: str,
    *,
    reason: str | None = None,
    branch: str = "main",
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    rid = validate_any_id(record_id)
    ctx = commit_ctx or build_commit_context(branch)
    op = SetCanonStatusOp(target_id=rid, canon_status="rejected", provenance=ctx.max_provenance)
    res = _commit_or_raise(store, WriteOpBatch(ops=(op,)), ctx)
    affected = [
        w for w in res["warnings"] if w.get("rule_id") in ("R7_STALE_DEPENDENCY", "R7_REOPENABLE_BRANCH")
    ]
    res["id"] = rid
    res["canon_status"] = "rejected"
    if reason is not None:
        res["reason"] = reason
    res["affected_dependents"] = affected
    return res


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
    ctx = commit_ctx or build_commit_context(branch)
    head = store.head_frontier(ctx.branch_id)
    maps = store.raw_maps(ctx.branch_id, as_of_frontier=head)
    if ctx.expected_frontier is None:
        ctx = ctx.model_copy(update={"expected_frontier": head})
    found = _find_in_maps(maps, oid)
    if found is None:
        raise IcebergServiceError(f"Record {oid!r} not found on branch {ctx.branch_id!r}")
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
        raise IcebergServiceError(f"Invalid replacement record: {exc}") from exc

    return _commit_or_raise(
        store,
        WriteOpBatch(ops=(op,)),
        ctx,
        extra={"old_id": oid, "new_id": replacement.id},
    )


# ---------------------------------------------------------------------------
# Batch Apply & Check
# ---------------------------------------------------------------------------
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
    except (ValidationError, DSLParseError, ValueError) as exc:
        raise IcebergServiceError(f"Failed to parse {resolved_fmt} batch: {exc}") from exc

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
        "diagnostics": _dump_diags(res.diagnostics),
    }
    if not res.ok:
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
    limit: int = slices.DEFAULT_LIMIT,
) -> dict[str, Any]:
    cid = validate_node_id(char_id)
    if place_id is not None or char_ids:
        qctx = QueryContext(
            branch_id=branch,
            as_of_page=as_of_page,
            as_of_story=as_of_story,
            include_tentative=include_tentative,
            include_undated_reveals=include_undated_reveals,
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
                    f"--place is required with --chars when {cid!r} has no located_at place"
                )
        try:
            packet = build_world_packet(
                store,
                resolved_place,
                char_ids or (),
                ctx=qctx,
                pov_char_id=cid,
                limit=limit,
            )
        except (LookupError, ValueError) as exc:
            raise IcebergServiceError(str(exc)) from exc
        return {
            "mode": "world_packet",
            "packet": packet.model_dump(mode="json"),
            "rendered": packet.render(),
        }

    key = _make_projection_key(
        store,
        branch=branch,
        mode="pov",
        pov=cid,
        page=as_of_page,
        story=as_of_story,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )
    try:
        snap = project_snapshot(store, key)
    except LookupError as exc:
        raise IcebergServiceError(str(exc)) from exc
    return {
        "mode": "snapshot",
        "snapshot": snap.model_dump(mode="json"),
        "rendered": render_dsl(snap),
    }


def find_in_kb(
    store: KBStore,
    query_text: str,
    *,
    branch: str = "main",
    kinds: Sequence[NodeKind] | None = None,
    limit: int = 15,
    mode: ProjectionMode = "author",
    pov: str | None = None,
    page: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
) -> dict[str, Any]:
    key = _make_projection_key(
        store,
        branch=branch,
        mode=mode,
        pov=pov,
        page=page,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )
    try:
        res = find_nodes(store, ViewQuery(projection=key), query_text, kinds=kinds, limit=limit)
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    return res.model_dump(mode="json")


def list_kb_clusters(
    store: KBStore,
    *,
    lens: Lens = "place",
    branch: str = "main",
    page_size: int = 25,
    mode: ProjectionMode = "author",
    pov: str | None = None,
    page: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
) -> dict[str, Any]:
    key = _make_projection_key(
        store,
        branch=branch,
        mode=mode,
        pov=pov,
        page=page,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )
    try:
        res = list_clusters(store, ViewQuery(projection=key), lens=lens, page_size=page_size)
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    return res.model_dump(mode="json")


def expand_kb_cluster(
    store: KBStore,
    cluster_id: str,
    *,
    branch: str = "main",
    kinds: Sequence[NodeKind] | None = None,
    limit: int = 50,
    mode: ProjectionMode = "author",
    pov: str | None = None,
    page: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
) -> dict[str, Any]:
    key = _make_projection_key(
        store,
        branch=branch,
        mode=mode,
        pov=pov,
        page=page,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )
    try:
        res = expand_cluster(store, ViewQuery(projection=key), cluster_id, kinds=kinds, limit=limit)
    except (ClusterError, ValueError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    return res.model_dump(mode="json")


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
    max_hops: int | None = None,
    kind: str | None = None,
    limit: int = slices.DEFAULT_LIMIT,
) -> dict[str, Any]:
    qctx = QueryContext(
        branch_id=branch,
        as_of_page=as_of_page,
        as_of_story=as_of_story,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )
    try:
        if slice_name == "what_knows":
            if not target_id:
                raise IcebergServiceError("slice 'what_knows' requires a char_id argument")
            res = slices.what_knows(store, target_id, qctx, limit=limit)
        elif slice_name == "sightlines":
            if not target_id:
                raise IcebergServiceError("slice 'sightlines' requires a place_id argument")
            res = slices.sightlines(
                store, target_id, qctx, max_hops=2 if max_hops is None else max_hops, limit=limit
            )
        elif slice_name == "open_setups":
            res = slices.open_setups(store, qctx, limit=limit)
        elif slice_name == "reader_knows":
            res = slices.reader_knows(store, qctx, limit=limit)
        elif slice_name == "trace_back":
            if not target_id:
                raise IcebergServiceError("slice 'trace_back' requires a target_id argument")
            res = slices.trace_back(
                store,
                target_id,
                qctx,
                max_hops=slices.MAX_HOPS_CAP if max_hops is None else max_hops,
                limit=limit,
            )
        elif slice_name == "trace_forward":
            if not target_id:
                raise IcebergServiceError("slice 'trace_forward' requires a target_id argument")
            res = slices.trace_forward(
                store,
                target_id,
                qctx,
                max_hops=slices.MAX_HOPS_CAP if max_hops is None else max_hops,
                limit=limit,
            )
        elif slice_name == "relations":
            if not target_id:
                raise IcebergServiceError("slice 'relations' requires an entity_id argument")
            res = slices.relations(store, target_id, qctx, kind=kind, limit=limit)
        else:
            raise IcebergServiceError(f"Unknown slice: {slice_name!r}")
    except ValueError as exc:
        raise IcebergServiceError(str(exc)) from exc

    return {
        "slice": slice_name,
        "frontier": res.ctx.as_of_frontier,
        "truncated": res.truncated,
        "counts": {
            "nodes": len(res.nodes),
            "edges": len(res.edges),
            "deliveries": len(res.deliveries),
            "beliefs": len(res.beliefs),
            "reader_assertions": len(res.reader_assertions),
            "signals": len(res.signals),
        },
        "dsl": res.to_dsl(),
    }


def get_ach(
    store: KBStore,
    hypotheses: Sequence[str],
    *,
    diagnostic_only: bool = False,
    branch: str = "main",
    mode: ProjectionMode = "author",
    pov: str | None = None,
    page: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
) -> ACHMatrixDTO:
    key = _make_projection_key(
        store,
        branch=branch,
        mode=mode,
        pov=pov,
        page=page,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )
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
    except (ValueError, KeyError) as exc:
        raise IcebergServiceError(str(exc)) from exc
    return {"ok": True, "branch_id": name, "from_branch": from_branch, "fork_frontier": frontier}


def diff_branches(
    store: KBStore,
    branch_a: str,
    branch_b: str,
    *,
    curves: bool = False,
    epistemic: bool = False,
) -> dict[str, Any]:
    try:
        key_a = _make_projection_key(store, branch=branch_a, include_tentative=True)
        key_b = _make_projection_key(store, branch=branch_b, include_tentative=True)
        diff_dto = diff_projections(store, key_a, key_b)
    except (ValueError, KeyError, ClusterError) as exc:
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
    except (ValueError, KeyError) as exc:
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
        "new_errors": _dump_diags(res.validation.new_errors) if res.validation else [],
        "pre_existing_errors": _dump_diags(res.validation.pre_existing_errors) if res.validation else [],
        "warnings": _dump_diags(res.validation.warnings) if res.validation else [],
        "diagnostics": _dump_diags(res.validation.all_diagnostics) if res.validation else [],
    }
    if not res.ok:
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
    branch: str = "main",
    mode: ProjectionMode = "author",
    pov: str | None = None,
    page: int | None = None,
    include_tentative: bool = False,
    include_undated_reveals: bool = False,
) -> str:
    key = _make_projection_key(
        store,
        branch=branch,
        mode=mode,
        pov=pov,
        page=page,
        include_tentative=include_tentative,
        include_undated_reveals=include_undated_reveals,
    )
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
            raise IcebergServiceError(f"Line {line_no}: record validation failed: {exc}") from exc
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
            raise IcebergServiceError(f"DSL import failed: {exc}") from exc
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
    except (spans.SpanError, KeyError) as exc:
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
    except (spans.SpanError, KeyError) as exc:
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
        raise IcebergValidationError({"ok": False, "error": str(exc), "errors": exc.errors}, str(exc)) from exc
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
