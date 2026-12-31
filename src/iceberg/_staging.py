"""Turn one write op into the record it would leave behind, or the reason it may not."""

from __future__ import annotations

from ._store_format import Maps, deserialize_record
from .ops import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SetFormalSpecOp,
    SupersedeOp,
    UpsertNodeOp,
    WriteOp,
)
from .schema import (
    GROUNDED_PROVENANCE,
    BeliefAssertion,
    CommitContext,
    Constraint,
    DeliveryRecord,
    Diagnostic,
    EdgeAssertion,
    ReaderAssertion,
    Record,
    SignalAssertion,
    TransactionValidationResult,
)


def _record_map(rec: Record) -> str:
    match rec:
        case EdgeAssertion():
            return "edges"
        case DeliveryRecord():
            return "deliveries"
        case BeliefAssertion():
            return "beliefs"
        case ReaderAssertion():
            return "reader"
        case SignalAssertion():
            return "signals"
        case _:
            return "nodes"


def _lookup(maps: Maps, rid: str) -> Record | None:
    for name, records in maps.items():
        if rid in records:
            return deserialize_record(name, records[rid])
    return None


def _failure(
    rule: str,
    code: str,
    rid: str,
    message: str,
    advice: str,
    index: int | None = None,
    field: str | None = None,
) -> TransactionValidationResult:
    error = Diagnostic(
        rule_id=rule,
        code=code,
        severity="error",
        subject_id=rid,
        op_index=index,
        field=field,
        message=message,
        advice=advice,
    )
    return TransactionValidationResult(ok=False, new_errors=(error,), all_diagnostics=(error,))


def _frontier_conflict(branch: str, expected: str | None, head: str) -> TransactionValidationResult:
    return _failure(
        "FRONTIER_CONFLICT",
        "frontier-conflict",
        branch,
        "Branch head changed",
        f"Read {branch} again at {head!r} and rebuild the write, which was based on {expected!r}",
        field="expected_frontier",
    )


def _stage_constraint(
    rec: Constraint, prev: Record | None, ctx: CommitContext, index: int
) -> Record | TransactionValidationResult:
    """Carry over what an author confirmed, unless this write may and does change it."""
    old = prev if isinstance(prev, Constraint) else None
    spec = None if old is None else old.formal_spec
    if rec.formal_spec is not None and rec.formal_spec != spec:
        return _failure(
            "E1_TRUST_VIOLATION",
            "author-only-field-changed",
            rec.id,
            "Use SetFormalSpecOp to change formal_spec",
            f"Leave formal_spec out of the upsert of {rec.id}, and have the author use set_formal_spec",
            index,
            "formal_spec",
        )
    locks = {} if old is None else old.locked_hashes
    if ctx.allow_trust_override:
        # A write that never mentioned the hashes (DSL, a model's batch) is no request to clear them.
        if "locked_hashes" in rec.model_fields_set:
            locks = rec.locked_hashes
    elif rec.locked_hashes and rec.locked_hashes != locks:
        return _failure(
            "E1_TRUST_VIOLATION",
            "author-only-field-changed",
            rec.id,
            "Changing locked_hashes requires author permission",
            f"Leave locked_hashes out of the upsert of {rec.id}, and have the author confirm the text",
            index,
            "locked_hashes",
        )
    return rec.model_copy(update={"formal_spec": spec, "locked_hashes": locks})


def _stage(op: WriteOp, maps: Maps, ctx: CommitContext, index: int) -> Record | TransactionValidationResult:
    match op:
        case UpsertNodeOp(node=rec):
            if isinstance(rec, Constraint):
                return _stage_constraint(rec, _lookup(maps, rec.id), ctx, index)
            return rec
        case (
            AssertEdgeOp(edge=rec)
            | RecordDeliveryOp(delivery=rec)
            | AssertBeliefOp(belief=rec)
            | AssertReaderKnowledgeOp(assertion=rec)
            | AssertSignalOp(signal=rec)
        ):
            return rec

    target = _lookup(maps, op.target_id)
    if target is None:
        return _failure(
            "R1_DANGLING_REF",
            "ref-missing",
            op.target_id,
            "Target does not exist",
            f"Create {op.target_id} first, or correct target_id on the {op.op} op",
            index,
            "target_id",
        )
    if isinstance(op, SupersedeOp):
        return op.replacement.model_copy(update={"supersedes": target.id})
    if isinstance(op, SetFormalSpecOp):
        if not ctx.allow_formal_spec_write:
            return _failure(
                "E1_TRUST_VIOLATION",
                "author-only-field-changed",
                target.id,
                "Formal spec write not authorized",
                f"Have the author commit the formal_spec of {target.id} with allow_formal_spec_write",
                index,
                "formal_spec",
            )
        if not isinstance(target, Constraint):
            return _failure(
                "R1_DANGLING_REF",
                "ref-wrong-kind",
                target.id,
                "Target must be a Constraint",
                f"Point target_id on the set_formal_spec op at a Constraint instead of {target.id}",
                index,
                "target_id",
            )
        return target.model_copy(update={"formal_spec": op.formal_spec})
    assert isinstance(op, SetCanonStatusOp)
    provenance = op.provenance
    if target.provenance == "from_memory" and provenance not in GROUNDED_PROVENANCE:
        provenance = "from_memory"
    if provenance == "from_memory" and op.canon_status == "committed":
        advice = (
            f"Set provenance on the set_canon_status op for {target.id} to text_explicit or author_stated"
            if ctx.max_provenance in GROUNDED_PROVENANCE
            else f"Leave {target.id} as tentative until the text or the author confirms it"
        )
        return _failure(
            "E1_TRUST_VIOLATION",
            "memory-committed",
            target.id,
            "Committing memory requires grounded provenance",
            advice,
            index,
            "provenance",
        )
    reason = target.disposition_reason
    if op.reason is not None:
        reason = op.reason
    elif op.canon_status != target.canon_status and op.canon_status not in ("shelved", "rejected"):
        reason = ""
    return target.model_copy(
        update={"canon_status": op.canon_status, "provenance": provenance, "disposition_reason": reason}
    )
