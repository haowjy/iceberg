"""Shared store lifecycle, trust, projection, and commit plumbing for `iceberg.service`."""

from __future__ import annotations

import json
import math
import os
import shutil
from collections.abc import Mapping, Sequence
from pathlib import Path
from types import ModuleType
from typing import TYPE_CHECKING, Any, Literal, TypedDict, Unpack

from pydantic import ValidationError

from .._store_format import MAP_NAMES, Maps
from ..dsl import DSLParseError, node_label, render_brief
from ..errors import IcebergServiceError, IcebergValidationError, dump_diagnostics, invalid
from ..ops import WriteOpBatch
from ..projection_types import ProjectionKey, ProjectionMode
from ..schema import (
    NODE_TYPES,
    CommitContext,
    ContentRating,
    Record,
    SourceSpan,
    TransactionValidationResult,
)
from ..store import CommitResult, KBReader, KBWriter, TextKBStore, _branch_directory, store_path
from ..validator import Pack

if TYPE_CHECKING:
    from ..store_loro import LoroKBStore

McpProfile = Literal["compact", "pov-read", "author", "full"]
DEFAULT_KB_REL_PATH = Path(".iceberg/main.loro")

# These grow with the whole branch, so their size would say something about hidden records.
BRANCH_POSITION = {"frontier", "pinned_frontier", "next_cursor"}

_EVERY_STATUS = {
    "include_tentative": True,
    "include_hypothetical": True,
    "include_superseded": True,
    "include_shelved": True,
    "include_rejected": True,
}
_SET_ASIDE = ("shelved", "rejected")


def resolve_kb_path(kb_path: str | Path | None = None) -> Path:
    """Resolve the `.loro` KB path: explicit arg -> `IKB_PATH` env var -> `./.iceberg/main.loro`."""
    if kb_path is not None and str(kb_path).strip():
        return store_path(kb_path)
    env_path = os.environ.get("IKB_PATH")
    if env_path and env_path.strip():
        return store_path(env_path)
    return Path.cwd() / DEFAULT_KB_REL_PATH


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


def open_store(kb_path: str | Path | None = None, *, pack: Pack | None = None) -> LoroKBStore:
    """Open an existing `LoroKBStore`; refuses to silently create a missing file."""
    path = resolve_kb_path(kb_path)
    if not path.exists():
        raise IcebergServiceError(
            f"KB not found at {path}. Run 'ikb init --kb {path}' first.",
            advice=f"Run 'ikb init --kb {path}', or pass --kb (or set IKB_PATH) to an existing KB",
        )
    detected = pack or _detect_pack(path)
    return _loro().LoroKBStore(path, pack=detected)


def open_reader(path: str | Path | None = None, *, pack: Pack | None = None) -> KBReader:
    """Open a folder of `.ikb` and `.md` files, or a `.loro` store, for reading.

    Without `path`: `IKB_PATH`, then `./.iceberg/main.loro` if there is one, then the current folder.
    """
    named = str(path or os.environ.get("IKB_PATH") or "").strip()
    if not named and not (Path.cwd() / DEFAULT_KB_REL_PATH).exists():
        named = "."
    if named and Path(named).is_dir():
        return TextKBStore(named, pack=pack or "fiction")
    return open_store(named, pack=pack)


def _project_id(path: Path) -> str | None:
    """The project a store file of any version belongs to, or None if it cannot be read as one."""
    try:
        return _loro().read_meta(path).get("project_id")
    except (OSError, ValueError):
        return None


def _check_own_branches(path: Path, branches_dir: Path) -> None:
    """Refuse unless everything in the branch folder is a branch of the store at `path`."""
    own = _project_id(path)
    # A killed write can leave its `.loro.tmp.*` file behind.
    files = [f for f in sorted(branches_dir.iterdir()) if ".loro.tmp." not in f.name]
    if others := [str(f) for f in files if own is None or _project_id(f) != own]:
        raise IcebergServiceError(
            f"Cannot tell that these belong to the KB at {path}, so --force will not delete them: {', '.join(others)}",
            advice=f"Move them out of {branches_dir}, then run init --force again",
        )


def init_kb(
    kb_path: str | Path | None = None,
    *,
    pack: Pack = "fiction",
    force: bool = False,
) -> dict[str, Any]:
    path = resolve_kb_path(kb_path)
    store_loro = _loro()
    if path.exists():
        if not force:
            raise IcebergServiceError(f"KB already exists at {path} (pass --force to overwrite)")
        branches_dir = _branch_directory(path)
        if branches_dir.is_dir():
            _check_own_branches(path, branches_dir)
            shutil.rmtree(branches_dir)
        path.unlink()
    store = store_loro.LoroKBStore(path, pack=pack)
    return {
        "ok": True,
        "kb_path": str(path),
        "pack": pack,
        "frontier": store.head_frontier("main"),
    }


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


def _context(branch: str, commit_ctx: CommitContext | None) -> CommitContext:
    """The caller's context, which must be for the branch the caller named, or a new one."""
    if commit_ctx is None:
        return build_commit_context(branch)
    if commit_ctx.branch_id != branch:
        raise IcebergServiceError(
            f"The commit context is for branch {commit_ctx.branch_id!r}, not {branch!r}",
            advice="Pass the same branch in both",
        )
    return commit_ctx


def _pinned(store: KBWriter, branch: str, commit_ctx: CommitContext | None) -> tuple[CommitContext, str]:
    """A context that refuses the write if the branch moves after it was read at the returned head."""
    ctx = _context(branch, commit_ctx)
    head = store.head_frontier(ctx.branch_id)
    if ctx.expected_frontier is None:
        ctx = ctx.model_copy(update={"expected_frontier": head})
    return ctx, head


def _commit_or_raise(
    store: KBWriter,
    batch: WriteOpBatch,
    ctx: CommitContext,
    *,
    dry_run: bool = False,
    extra: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    return _result_or_raise(store.commit(batch, ctx, dry_run=dry_run), extra)


def _result_or_raise(res: CommitResult, extra: Mapping[str, Any] | None = None) -> dict[str, Any]:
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


def _bad_dsl(exc: DSLParseError) -> IcebergServiceError:
    line = str(exc).partition(":")[0]
    if isinstance(exc.__cause__, ValidationError):
        return invalid(f"record on {line.lower()}", exc.__cause__)
    return IcebergServiceError(
        str(exc), advice=f"Correct {line.lower()}; 'iceberg skill show schema' has the form of every DSL line"
    )


def _kind(rec: Record) -> str:
    return rec.kind if isinstance(rec, NODE_TYPES) else type(rec).__name__


def _label(rec: Record) -> str:
    return node_label(rec) if isinstance(rec, NODE_TYPES) else render_brief(rec, names_only=True)
