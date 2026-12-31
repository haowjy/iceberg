"""Prose <-> KB link wrappers (`spans.py`)."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

from .. import spans
from ..errors import IcebergServiceError, IcebergValidationError
from ..store import KBReader


def verify_spans(
    store: KBReader,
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
    store: KBReader,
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
    except spans.PartialSpliceError as exc:
        raise IcebergServiceError(
            str(exc), advice="Move each old text back over its file, then splice again"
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
