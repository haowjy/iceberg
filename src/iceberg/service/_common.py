"""Opening a project or store, trust, and projections for `iceberg.service`."""

from __future__ import annotations

import json
import math
import os
from collections.abc import Sequence
from pathlib import Path
from types import ModuleType
from typing import TYPE_CHECKING, Any, Literal, TypedDict, Unpack

from pydantic import ValidationError

from ..dsl import node_label, render_brief
from ..errors import IcebergServiceError, IcebergValidationError
from ..project import find_root
from ..projection_types import ProjectionKey, ProjectionMode
from ..schema import (
    NODE_TYPES,
    CommitContext,
    ContentRating,
    ParseDiagnostic,
    Record,
)
from ..store import KBReader, TextKBStore, store_path
from ..validator import Pack

if TYPE_CHECKING:
    from ..store_loro import LoroKBStore

McpProfile = Literal["read", "pov-read"]

# These grow with the whole branch, so their size would say something about hidden records.
BRANCH_POSITION = {"frontier"}

_EVERY_STATUS = {
    "include_tentative": True,
    "include_hypothetical": True,
    "include_superseded": True,
    "include_shelved": True,
    "include_rejected": True,
}
_SET_ASIDE = ("shelved", "rejected")


def discover_project_root(root: str | Path | None = None) -> Path:
    """The folder of a plain-text project: `root`, or the nearest one up from here with `iceberg.toml` or `.git`."""
    if root is not None:
        if not Path(root).is_dir():
            raise IcebergServiceError(f"Not a folder: {root}", advice="Name the project folder in --root")
        return Path(root).resolve()
    if (found := find_root(Path.cwd())) is None:
        raise IcebergServiceError(
            f"No project folder at or above {Path.cwd()}",
            advice="Run inside a git repo, add an iceberg.toml at the project root, or pass --root DIR",
        )
    return found


def resolve_kb(kb_path: str | Path | None = None, root: str | Path | None = None) -> Path:
    """What to read: the `.loro` file that `kb_path` or `IKB_PATH` names, else the folder of a text project."""
    named = str(kb_path or os.environ.get("IKB_PATH") or "").strip()
    if not named:
        return discover_project_root(root)
    return Path(named).resolve() if Path(named).is_dir() else store_path(named)


def _loro() -> ModuleType:
    try:
        from .. import store_loro
    except ImportError as exc:
        raise IcebergServiceError(str(exc), advice="Run pip install 'meridian-iceberg[loro]'") from exc
    return store_loro


def _detect_pack(path: Path) -> Pack:
    pack = _loro().read_meta(path).get("pack", "fiction")
    if pack not in ("core", "fiction"):
        raise IcebergServiceError(f"Unsupported pack in {path}: {pack!r}")
    return pack


def open_store(path: str | Path, *, pack: Pack | None = None) -> LoroKBStore:
    """Open an existing `.loro` file; a missing one is refused, not created."""
    path = store_path(path)
    if not path.exists():
        raise IcebergServiceError(f"KB not found at {path}", advice="Name an existing .loro file")
    return _loro().LoroKBStore(path, pack=pack or _detect_pack(path))


def open_project(root: str | Path | None = None, *, pack: Pack | None = None) -> TextKBStore:
    """Open a text project. Lines that cannot be read are in `parse_errors`; `open_reader` refuses them."""
    return TextKBStore(discover_project_root(root), pack=pack)


def refuse_unread(errors: Sequence[ParseDiagnostic]) -> None:
    """A line that was dropped may be the one that hides or corrects a record, so nothing is answered without it."""
    if errors:
        raise IcebergValidationError({
            "ok": False,
            "advice": errors[0].advice,
            "error": f"{len(errors)} line(s) cannot be read",
            "diagnostics": [{"severity": "error", "subject_id": None, **e.model_dump(mode="json")} for e in errors],
        })


def open_reader(
    kb_path: str | Path | None = None, *, root: str | Path | None = None, pack: Pack | None = None
) -> KBReader:
    """Open what `resolve_kb` finds for reading. Refuses a text project with a line that cannot be read."""
    source = resolve_kb(kb_path, root)
    if not source.is_dir():
        return open_store(source, pack=pack)
    store = open_project(source, pack=pack)
    refuse_unread(store.parse_errors)
    return store


def build_commit_context(
    branch_id: str = "main",
    *,
    as_author: bool | None = None,
    expected_frontier: str | None = None,
) -> CommitContext:
    """What this caller may change. Without `as_author`, `IKB_TRUST_MODE=author` decides.

    A server, whose callers are agents, must always pass `as_author=False`.
    """
    if as_author is None:
        as_author = os.environ.get("IKB_TRUST_MODE") == "author"
    return CommitContext(
        branch_id=branch_id,
        max_provenance="author_stated" if as_author else "model_inferred",
        allow_trust_override=as_author,
        allow_anachrony_exemption=as_author,
        expected_frontier=expected_frontier,
    )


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


def _projection(store: KBReader, **scope: Unpack[ScopeArgs]) -> ProjectionKey:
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


def _kind(rec: Record) -> str:
    return rec.kind if isinstance(rec, NODE_TYPES) else type(rec).__name__


def _label(rec: Record) -> str:
    return node_label(rec) if isinstance(rec, NODE_TYPES) else render_brief(rec, names_only=True)
