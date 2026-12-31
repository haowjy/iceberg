"""What the `iceberg`/`ikb` CLI and the MCP server share: every read, and the checks on a text project."""

from __future__ import annotations

from ..dsl import Detail
from ..errors import IcebergServiceError, IcebergValidationError
from ..mermaid import Direction, View
from ..projection_types import ProjectionMode
from ..schema import CommitmentTier, ContentRating, NodeKind
from ..validator import Pack
from ._common import (
    BRANCH_POSITION,
    McpProfile,
    ScopeArgs,
    build_commit_context,
    discover_project_root,
    open_project,
    open_reader,
    open_store,
    resolve_kb,
)
from .reads import (
    SLICE_NAMES,
    check_kb,
    export_mermaid,
    find_in_kb,
    get_pov,
    recall_record,
    run_slice,
    verify_spans,
)
from .text import check_project, export_project, format_files, list_warnings, stamp_chapter

__all__ = [
    "BRANCH_POSITION",
    "SLICE_NAMES",
    "CommitmentTier",
    "ContentRating",
    "Detail",
    "Direction",
    "IcebergServiceError",
    "IcebergValidationError",
    "McpProfile",
    "NodeKind",
    "Pack",
    "ProjectionMode",
    "ScopeArgs",
    "View",
    "build_commit_context",
    "check_kb",
    "check_project",
    "discover_project_root",
    "export_mermaid",
    "export_project",
    "find_in_kb",
    "format_files",
    "get_pov",
    "list_warnings",
    "open_project",
    "open_reader",
    "open_store",
    "recall_record",
    "resolve_kb",
    "run_slice",
    "stamp_chapter",
    "verify_spans",
]
