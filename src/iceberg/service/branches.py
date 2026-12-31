"""Branch management, diffing, 3-way semantic merge, and KB export/import."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any, Literal

from pydantic import ValidationError

from .._store_format import NODE_ADAPTER
from ..clusters.index import ClusterError
from ..clusters.tools import ViewQuery
from ..dsl import DSLParseError, dsl_to_op_batch, render_dsl
from ..errors import IcebergServiceError, IcebergValidationError, dump_diagnostics, invalid
from ..ops import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    RecordDeliveryOp,
    UpsertNodeOp,
    WriteOp,
    WriteOpBatch,
)
from ..projection_types import ProjectionKey
from ..schema import (
    BeliefAssertion,
    CommitContext,
    ContentRating,
    DeliveryRecord,
    EdgeAssertion,
    QueryContext,
    ReaderAssertion,
    SignalAssertion,
)
from ..store import BranchingStore, KBReader, KBStore
from ..viz_api import diff_projections, get_dynamics_curves
from ._common import (
    _bad_dsl,
    _commit_or_raise,
    _context,
    _projection,
    _result_or_raise,
)


def list_kb_branches(store: BranchingStore) -> dict[str, Any]:
    return {"branches": store.list_branches()}


def create_kb_branch(store: BranchingStore, name: str, *, from_branch: str = "main") -> dict[str, Any]:
    try:
        frontier = store.create_branch(name, from_branch=from_branch)
    except ValueError as exc:
        raise IcebergServiceError(str(exc)) from exc
    return {"ok": True, "branch_id": name, "from_branch": from_branch, "fork_frontier": frontier}


def diff_branches(
    store: KBReader,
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
    store: BranchingStore,
    source_branch: str,
    *,
    into_branch: str = "main",
    dry_run: bool = False,
    commit_ctx: CommitContext | None = None,
) -> dict[str, Any]:
    ctx = _context(into_branch, commit_ctx)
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
                ops.append(UpsertNodeOp(node=NODE_ADAPTER.validate_json(line)))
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
    ctx = _context(branch, commit_ctx)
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

    if resolved_fmt == "loro":
        try:
            res = store.commit_loro_bytes(raw_bytes, ctx)
        except ValueError as exc:
            raise IcebergServiceError(f"Loro import failed: {exc}") from exc
        return _result_or_raise(res, {"format": "loro"})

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
