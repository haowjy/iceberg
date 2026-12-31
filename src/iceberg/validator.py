"""Layer 4: Deterministic Iceberg v0.7 validator and merge planner backed by `iceberg_core`."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from typing import Literal

import iceberg_core
from pydantic import TypeAdapter

from .schema import (
    AllowDirective,
    AllowResult,
    CommitContext,
    Diagnostic,
    MergePlanResult,
    Snapshot,
    TransactionValidationResult,
    ValidationResult,
    ValidationSnapshot,
)

ABI_VERSION: int = iceberg_core.abi_version()
Pack = Literal["core", "fiction"]

_DIAGNOSTICS = TypeAdapter(tuple[Diagnostic, ...])
_ALLOWS = TypeAdapter(tuple[AllowDirective, ...])
_MAP_KEYS = ("nodes", "edges", "deliveries", "beliefs", "reader", "signals")


def _normalize_maps(maps: Mapping[str, Mapping[str, str]]) -> dict[str, dict[str, str]]:
    unknown = set(maps) - set(_MAP_KEYS)
    if unknown:
        raise ValueError(f"Unknown map: {sorted(unknown)[0]}")
    return {k: dict(maps.get(k, ())) for k in _MAP_KEYS}


def validate_raw_maps(
    maps: Mapping[str, Mapping[str, str]],
    *,
    pack: Pack = "fiction",
    source_texts: Mapping[str, str] | None = None,
    historical_status: Mapping[str, str] | None = None,
    changed_seeds: Sequence[str] | None = None,
) -> ValidationResult:
    """Validate raw flat JSON maps directly in `iceberg_core` without Python record serde."""
    norm = _normalize_maps(maps)
    raw = iceberg_core.validate_raw_maps(
        norm["nodes"],
        norm["edges"],
        norm["deliveries"],
        norm["beliefs"],
        norm["reader"],
        norm["signals"],
        pack=pack,
        source_texts=None if source_texts is None else dict(source_texts),
        historical_status=None if historical_status is None else dict(historical_status),
        changed_seeds=None if changed_seeds is None else list(changed_seeds),
    )
    return ValidationResult.model_validate_json(raw)


def validate(
    snapshot: Snapshot,
    *,
    pack: Pack = "fiction",
    source_texts: Mapping[str, str] | None = None,
    changed_seeds: Sequence[str] | None = None,
) -> ValidationResult:
    """Serialize a typed `Snapshot` to flat JSON maps and validate via `iceberg_core`."""
    maps = {
        "nodes": {k: v.model_dump_json() for k, v in snapshot.nodes.items()},
        "edges": {k: v.model_dump_json() for k, v in snapshot.edges.items()},
        "deliveries": {k: v.model_dump_json() for k, v in snapshot.deliveries.items()},
        "beliefs": {k: v.model_dump_json() for k, v in snapshot.beliefs.items()},
        "reader": {k: v.model_dump_json() for k, v in snapshot.reader_assertions.items()},
        "signals": {k: v.model_dump_json() for k, v in snapshot.signals.items()},
    }
    history = snapshot.historical_status if isinstance(snapshot, ValidationSnapshot) else None
    return validate_raw_maps(
        maps,
        pack=pack,
        source_texts=source_texts,
        historical_status=history,
        changed_seeds=changed_seeds,
    )


def validate_transaction(
    before: Mapping[str, Mapping[str, str]],
    after: Mapping[str, Mapping[str, str]],
    commit_ctx: CommitContext,
    *,
    pack: Pack = "fiction",
    source_texts: Mapping[str, str] | None = None,
    op_indices: Mapping[str, int] | None = None,
    historical_status: Mapping[str, str] | None = None,
) -> TransactionValidationResult:
    """Validate a staged mutation transaction with trust checks and error-delta gating."""
    raw = iceberg_core.validate_transaction(
        _normalize_maps(before),
        _normalize_maps(after),
        commit_ctx.model_dump_json(exclude={"expected_frontier", "now_iso"}),
        pack=pack,
        source_texts=None if source_texts is None else dict(source_texts),
        op_indices=None if op_indices is None else dict(op_indices),
        historical_status=None if historical_status is None else dict(historical_status),
    )
    return TransactionValidationResult.model_validate_json(raw)


def plan_merge(
    base: Mapping[str, Mapping[str, str]],
    target: Mapping[str, Mapping[str, str]],
    branch: Mapping[str, Mapping[str, str]],
    commit_ctx: CommitContext,
    *,
    pack: Pack = "fiction",
    source_texts: Mapping[str, str] | None = None,
) -> MergePlanResult:
    """Compute a deterministic 3-way semantic merge plan and validate the merged state."""
    raw = iceberg_core.plan_merge(
        _normalize_maps(base),
        _normalize_maps(target),
        _normalize_maps(branch),
        commit_ctx.model_dump_json(exclude={"expected_frontier", "now_iso"}),
        pack=pack,
        source_texts=None if source_texts is None else dict(source_texts),
    )
    return MergePlanResult.model_validate_json(raw)


def apply_allows(
    diagnostics: Sequence[Diagnostic],
    maps: Mapping[str, Mapping[str, str]],
    allows: Sequence[AllowDirective],
) -> AllowResult:
    """Set aside the warnings a current `@allow` covers, and report each `@allow` that is stale or names an error."""
    raw = iceberg_core.apply_allows(
        _DIAGNOSTICS.dump_json(tuple(diagnostics)).decode(),
        _normalize_maps(maps),
        _ALLOWS.dump_json(tuple(allows)).decode(),
    )
    return AllowResult.model_validate_json(raw)
