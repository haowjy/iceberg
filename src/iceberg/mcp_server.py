"""Read-only FastMCP servers over `iceberg.service`.

`read` serves the author's tools. `pov-read` serves one view, fixed when it starts: its callers are the
ones it hides things from, so nothing they can see or send names the lock.
"""

from __future__ import annotations

from collections.abc import Callable
from pathlib import Path
from typing import Any, Literal, get_args

try:
    from fastmcp import FastMCP
except ModuleNotFoundError as exc:
    if exc.name == "fastmcp":
        raise ImportError(
            "iceberg MCP server requires the optional [mcp] extra: install with `pip install 'meridian-iceberg[mcp]'`"
        ) from exc
    raise

from . import service, spans
from .errors import IcebergServiceError, describe
from .store import KBReader

SliceName = Literal[*service.SLICE_NAMES]


def create_mcp_server(
    kb_path: str | Path | None = None,
    *,
    profile: service.McpProfile = "read",
    branch: str = "main",
    lock_mode: Literal["pov", "reader"] | None = None,
    lock_pov: str | None = None,
    lock_page: int | None = None,
    lock_story: int | None = None,
    include_quotes: bool = False,
    max_content_rating: service.ContentRating | None = None,
    root_dir: str | Path | None = None,
) -> FastMCP:
    """Create a FastMCP server bound to `kb_path`: a `.loro` file, or the folder of a text project.

    Without `kb_path` it is the text project at `root_dir`, or the one around the current folder.

    `branch` is the default branch, and the only one a `pov-read` server reads. The locks,
    `include_quotes` and `max_content_rating` belong to `pov-read` alone. For a `.loro` file `root_dir` is the
    only folder `ikb_verify_spans` reads; without it that tool takes texts.
    """
    resolved = service.resolve_kb(kb_path, root_dir)
    is_text = resolved.is_dir()
    if is_text:
        root_dir = None
    if profile == "pov-read":
        if root_dir is not None:
            raise IcebergServiceError("profile pov-read reads no prose", advice="Leave out --root")
        lock = _view_lock(lock_mode, lock_pov, lock_page, lock_story, include_quotes, max_content_rating)
        return _locked_server(resolved, {"branch": branch, **lock})
    if profile != "read":
        raise IcebergServiceError(
            f"Unknown profile: {profile!r}",
            advice="Name one of the valid profiles",
            valid_options=get_args(service.McpProfile),
        )
    if include_quotes or any(x is not None for x in (lock_mode, lock_pov, lock_page, lock_story, max_content_rating)):
        raise IcebergServiceError(
            "profile read shows everything, so a lock on it would not hold",
            advice="Use --profile pov-read with locks, or leave the lock options out",
        )
    # Fail now if this is no project, or no folder of prose.
    if is_text:
        service.open_project(resolved)
        root_dir = resolved
    elif root_dir is not None:
        spans.ProseSource(root=root_dir)
    return _open_server(resolved, branch, root_dir)


def _view_lock(
    mode: str | None,
    pov: str | None,
    page: int | None,
    story: int | None,
    quotes: bool,
    rating: service.ContentRating | None,
) -> service.ScopeArgs:
    if mode not in ("pov", "reader"):
        raise IcebergServiceError(
            "profile pov-read needs a lock mode",
            advice="Add --lock-mode pov --lock-pov CHAR_ID, or --lock-mode reader --lock-page N",
            valid_options=("pov", "reader"),
        )
    if mode == "pov" and (pov is None or quotes):
        raise IcebergServiceError(
            "a pov lock needs a character and never quotes", advice="Add --lock-pov CHAR_ID, without --include-quotes"
        )
    if mode == "reader" and (page is None or pov is not None):
        raise IcebergServiceError(
            "a reader lock needs a page and no character", advice="Add --lock-page N, without --lock-pov"
        )
    if mode == "reader" and story is not None:
        raise IcebergServiceError(
            "a reader follows the pages, not story time", advice="Leave out --lock-story, or use --lock-mode pov"
        )
    return {
        "mode": mode, "pov": pov, "page": page, "story": story, "include_quotes": quotes,
        "max_content_rating": rating,
    }


def _locked_server(path: Path, view: service.ScopeArgs) -> FastMCP:
    """Read-only tools over one fixed view, which take only what may be chosen within it."""
    char = view["pov"]
    # Fail now, where the operator sees why. Callers get no reason.
    try:
        service.find_in_kb(service.open_reader(path), "x", **view)
    except IcebergServiceError as exc:
        if char is not None and "NOT_FOUND_OR_HIDDEN" in str(exc):
            raise IcebergServiceError(
                f"No committed character {char} on branch {view['branch']}", advice="Correct --lock-pov"
            ) from exc
        raise
    whose = "a reader has it so far" if char is None else f"{char} knows it"
    mcp = FastMCP("iceberg", instructions=f"The story as {whose}. Read-only.", mask_error_details=True)

    def _answer(read: Callable[[KBReader], dict[str, Any]]) -> dict[str, Any]:
        try:
            store = service.open_reader(path)
            store.head_frontier(view["branch"])
        except Exception:
            return {"ok": False, "error": "The story cannot be read right now"}
        try:
            result = read(store)
        except IcebergServiceError as exc:
            return exc.payload
        except ValueError:
            return {"ok": False, "error": "That is not a valid request"}
        # How far the branch has come would tell a caller that something they cannot see was written.
        return {k: v for k, v in result.items() if k not in service.BRANCH_POSITION}

    @mcp.tool()
    def ikb_find(
        query: str,
        kinds: list[service.NodeKind] | None = None,
        limit: int = 15,
        offset: int = 0,
    ) -> dict[str, Any]:
        """Search the story by words; returns IDs. `limit` is at most 15; `offset` skips the first matches."""
        return _answer(lambda store: service.find_in_kb(store, query, kinds=kinds, limit=limit, offset=offset, **view))

    if char is None:

        @mcp.tool()
        def ikb_recall(record_id: str) -> dict[str, Any]:
            """One record with its source quotes, and what planted it."""
            return _answer(lambda store: service.recall_record(store, record_id, **view))

        return mcp

    @mcp.tool()
    def ikb_pov(
        place_id: str | None = None,
        char_ids: list[str] | None = None,
        # `full` would add source spans, which name the files a record comes up in later.
        detail: Literal["compact", "names_only"] = "compact",
        limit: int = 15,
    ) -> dict[str, Any]:
        """Everything the character knows, or with a place or people, the `limit` (at most 15) things nearest them."""
        return _answer(
            lambda store: service.get_pov(
                store,
                char,
                place_id=place_id,
                char_ids=char_ids,
                branch=view["branch"],
                as_of_page=view["page"],
                as_of_story=view["story"],
                max_content_rating=view["max_content_rating"],
                detail=detail,
                limit=limit,
                known_scene_only=True,
            )
        )

    return mcp


def _open_server(resolved: Path, default_branch: str, root_dir: str | Path | None) -> FastMCP:
    mcp = FastMCP(
        "iceberg",
        instructions="A story knowledge base in .ikb files and the ikb blocks of .md files. Edit those files to change "
        "it, and run ikb_check when you finish. Never weaken a rule or a secret to get past an error."
        if resolved.is_dir()
        else "A story knowledge base. These tools only read it.",
    )

    def _run(fn: Callable[[], Any]) -> Any:
        try:
            return fn()
        except Exception as exc:
            return describe(exc)[1]

    @mcp.tool()
    def ikb_check(branch: str = default_branch, pack: service.Pack | None = None) -> dict[str, Any]:
        """Check the whole story for contradictions. A text project is also compared with its last commit."""
        if resolved.is_dir():
            return _run(lambda: service.check_project(service.open_project(resolved), pack=pack, as_author=False))
        return _run(lambda: service.check_kb(service.open_store(resolved), branch=branch, pack=pack))

    @mcp.tool()
    def ikb_pov(
        char_id: str,
        place_id: str | None = None,
        char_ids: list[str] | None = None,
        as_of_page: int | None = None,
        as_of_story: int | None = None,
        include_tentative: bool = False,
        include_undated_reveals: bool = False,
        max_content_rating: service.ContentRating | None = None,
        detail: service.Detail = "compact",
        limit: int = 15,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """What one character may know, for writing from their view. With place_id or char_ids, the scene around them.

        `as_of_page` (syuzhet) and `as_of_story` (fabula) stop at a page or story time. `full` detail adds the raw records.
        """
        return _run(
            lambda: service.get_pov(
                service.open_reader(resolved),
                char_id,
                place_id=place_id,
                char_ids=char_ids,
                branch=branch,
                as_of_page=as_of_page,
                as_of_story=as_of_story,
                include_tentative=include_tentative,
                include_undated_reveals=include_undated_reveals,
                max_content_rating=max_content_rating,
                detail=detail,
                limit=limit,
            )
        )

    @mcp.tool()
    def ikb_find(
        query: str,
        kinds: list[service.NodeKind] | None = None,
        limit: int = 15,
        offset: int = 0,
        mode: service.ProjectionMode = "author",
        pov: str | None = None,
        page: int | None = None,
        story: int | None = None,
        include_tentative: bool = False,
        include_undated_reveals: bool = False,
        max_content_rating: service.ContentRating | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Search nodes by words. Look here before creating one.

        `mode` "pov" (with `pov`) or "reader" (with `page`) shows only what they know. `page` (syuzhet) and
        `story` (fabula) stop at a page or story time. `offset` skips the first matches.
        """
        return _run(
            lambda: service.find_in_kb(
                service.open_reader(resolved),
                query,
                kinds=kinds,
                limit=limit,
                offset=offset,
                mode=mode,
                pov=pov,
                page=page,
                story=story,
                include_tentative=include_tentative,
                include_undated_reveals=include_undated_reveals,
                max_content_rating=max_content_rating,
                branch=branch,
            )
        )

    @mcp.tool()
    def ikb_recall(
        record_id: str,
        include_quotes: bool = False,
        mode: service.ProjectionMode = "author",
        pov: str | None = None,
        page: int | None = None,
        story: int | None = None,
        include_tentative: bool = False,
        include_undated_reveals: bool = False,
        max_content_rating: service.ContentRating | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """One record of any status with its source quotes, and the quotes that planted it.

        `include_quotes` is for mode "reader"; the author view always quotes.
        """
        return _run(
            lambda: service.recall_record(
                service.open_reader(resolved),
                record_id,
                include_quotes=include_quotes,
                mode=mode,
                pov=pov,
                page=page,
                story=story,
                include_tentative=include_tentative,
                include_undated_reveals=include_undated_reveals,
                max_content_rating=max_content_rating,
                branch=branch,
            )
        )

    @mcp.tool()
    def ikb_slice(
        slice_name: SliceName,
        target_id: str | None = None,
        as_of_page: int | None = None,
        as_of_story: int | None = None,
        include_tentative: bool = False,
        include_undated_reveals: bool = False,
        max_content_rating: service.ContentRating | None = None,
        max_hops: int | None = None,
        kind: str | None = None,
        commitment: service.CommitmentTier | Literal["all"] | None = None,
        before_page: int | None = None,
        detail: service.Detail = "compact",
        limit: int = 15,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Answer one question about the story, with at most 15 records.

        Planning: open_setups (promises not yet paid off; `commitment` for other tiers), needs_plant
        (`before_page`), readiness (planned scenes that are not ready; `as_of_page` is where the draft
        stands), reader_knows. About `target_id`: what_knows (a character), sightlines (a place),
        trace_back and trace_forward (what it rests on, what rests on it), relations (`kind`).
        """
        return _run(
            lambda: service.run_slice(
                service.open_reader(resolved),
                slice_name,
                target_id,
                branch=branch,
                as_of_page=as_of_page,
                as_of_story=as_of_story,
                include_tentative=include_tentative,
                include_undated_reveals=include_undated_reveals,
                max_content_rating=max_content_rating,
                max_hops=max_hops,
                kind=kind,
                commitment=commitment,
                before_page=before_page,
                detail=detail,
                limit=limit,
            )
        )

    @mcp.tool()
    def ikb_verify_spans(
        texts: dict[str, str] | None = None,
        doc_ids: list[str] | None = None,
        report_untracked: bool = False,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Check that every recorded quote still matches the prose, and list what depends on those that do not.

        Pass `texts` as {doc_id: text} to check those instead of the manuscript folder.
        """

        def run() -> dict[str, Any]:
            if texts is None and root_dir is None:
                raise IcebergServiceError(
                    "This server was started without a manuscript folder", advice="Pass the prose in texts"
                )
            return service.verify_spans(
                service.open_reader(resolved),
                root=root_dir if texts is None else None,
                texts=texts,
                doc_ids=doc_ids,
                branch=branch,
                report_untracked=report_untracked,
            )

        return _run(run)

    @mcp.tool()
    def ikb_mermaid(
        view: service.View = "cluster",
        center_id: str | None = None,
        hops: int = 2,
        max_nodes: int = 35,
        mode: service.ProjectionMode = "author",
        pov: str | None = None,
        page: int | None = None,
        story: int | None = None,
        include_tentative: bool = False,
        include_undated_reveals: bool = False,
        max_content_rating: service.ContentRating | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Export a lossy zero-leak Mermaid diagram."""
        return _run(
            lambda: {
                "ok": True,
                "view": view,
                "mermaid": service.export_mermaid(
                    service.open_reader(resolved),
                    view=view,
                    center_id=center_id,
                    hops=hops,
                    max_nodes=max_nodes,
                    mode=mode,
                    pov=pov,
                    page=page,
                    story=story,
                    include_tentative=include_tentative,
                    include_undated_reveals=include_undated_reveals,
                    max_content_rating=max_content_rating,
                    branch=branch,
                ),
            }
        )

    return mcp
