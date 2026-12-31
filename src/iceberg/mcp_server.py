"""FastMCP server over `iceberg.service`, always under restricted agent trust.

A profile picks the tools. `pov-read` is a separate read-only server whose view is fixed when it
starts: its callers are the ones it hides things from, so nothing they can see or send names the lock.
"""

from __future__ import annotations

from collections.abc import Callable
from pathlib import Path
from typing import Any, Literal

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

COMPACT = (
    "ikb_find",
    "ikb_pov",
    "ikb_slice",
    "ikb_node",
    "ikb_apply",
    "ikb_check",
    "ikb_verify_spans",
    "ikb_retract",
)
AUTHOR = (
    *COMPACT,
    "ikb_edge",
    "ikb_belief",
    "ikb_delivery",
    "ikb_reader",
    "ikb_supersede",
    "ikb_branch",
    "ikb_shelve",
    "ikb_workshop",
    "ikb_dismantle",
    "ikb_recall",
)
FULL = (*AUTHOR, "ikb_signal", "ikb_clusters", "ikb_expand", "ikb_ach", "ikb_diff", "ikb_merge", "ikb_mermaid")
_OPEN_PROFILES = {"compact": COMPACT, "author": AUTHOR, "full": FULL}
# Text files are edited as files, so a server over them only reads.
_READS = {
    "ikb_find", "ikb_pov", "ikb_slice", "ikb_check", "ikb_verify_spans", "ikb_recall", "ikb_clusters", "ikb_expand",
    "ikb_ach", "ikb_mermaid",
}


def create_mcp_server(
    kb_path: str | Path | None = None,
    *,
    profile: service.McpProfile = "compact",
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
    if profile not in _OPEN_PROFILES:
        raise IcebergServiceError(
            f"Unknown profile: {profile!r}",
            advice="Name one of the valid profiles",
            valid_options=(*_OPEN_PROFILES, "pov-read"),
        )
    if include_quotes or any(x is not None for x in (lock_mode, lock_pov, lock_page, lock_story, max_content_rating)):
        # Anyone who can write can lower a record's rating or reveal a secret, and then read it.
        raise IcebergServiceError(
            f"profile {profile} can write, so a lock on it would not hold",
            advice="Use --profile pov-read with locks, or leave the lock options out",
        )
    tools = _OPEN_PROFILES[profile]
    if is_text:
        # Fail now if this is no project.
        service.open_project(resolved)
        return _open_server(resolved, tuple(t for t in tools if t in _READS), branch, resolved)
    if root_dir is not None:
        spans.ProseSource(root=root_dir)
    return _open_server(resolved, tools, branch, root_dir)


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
    def ikb_find(query: str, kinds: list[service.NodeKind] | None = None, limit: int = 15) -> dict[str, Any]:
        """Search the story by words; returns IDs and the clusters they are in. `limit` is at most 15."""
        return _answer(lambda store: service.find_in_kb(store, query, kinds=kinds, limit=limit, **view))

    @mcp.tool()
    def ikb_clusters(lens: service.Lens = "place", page_size: int = 25) -> dict[str, Any]:
        """List the story's clusters by place, group or arc. Open one with ikb_expand."""
        return _answer(lambda store: service.list_kb_clusters(store, lens=lens, page_size=page_size, **view))

    @mcp.tool()
    def ikb_expand(
        cluster_id: str,
        kinds: list[service.NodeKind] | None = None,
        detail: service.Detail = "compact",
        limit: int = 50,
    ) -> dict[str, Any]:
        """Open one cluster: its members and how they relate. `limit` is at most 100."""
        return _answer(
            lambda store: service.expand_kb_cluster(store, cluster_id, kinds=kinds, detail=detail, limit=limit, **view)
        )

    if char is None:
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


def _open_server(
    resolved: Path, tools: tuple[str, ...], default_branch: str, root_dir: str | Path | None
) -> FastMCP:
    mcp = FastMCP(
        "iceberg",
        instructions="A story knowledge base in .ikb files and the ikb blocks of .md files. Edit those files to change "
        "it, and run ikb_check when you finish. Never weaken a rule or a secret to get past an error."
        if resolved.is_dir()
        else "A story knowledge base. Find records before you write, and run ikb_check when you finish. "
        "A refused write returns `advice`: do that, and never weaken a rule or a secret to get past it.",
    )

    def tool[F: Callable[..., Any]](fn: F) -> F:
        if fn.__name__ in tools:
            mcp.tool()(fn)
        return fn

    def _ctx(branch: str) -> service.CommitContext:
        return service.build_commit_context(branch, as_author=False)

    def _run(fn: Callable[[], Any]) -> Any:
        try:
            return fn()
        except Exception as exc:
            return describe(exc)[1]

    @tool
    def ikb_node(
        node_id: str,
        kind: service.NodeKind | None = None,
        updates: dict[str, Any] | None = None,
        doc: str | None = None,
        quote: str | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Create a node, or change only the given fields of one. `kind` is required to create."""
        return _run(
            lambda: service.upsert_node(
                service.open_store(resolved),
                node_id,
                kind=kind,
                updates=updates,
                doc=doc,
                quote=quote,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_edge(
        src: str,
        rel: service.EdgeRel,
        dst: str,
        edge_id: str | None = None,
        props: dict[str, Any] | None = None,
        doc: str | None = None,
        quote: str | None = None,
        idempotency_key: str | None = None,
        canon_status: service.CanonStatus = "committed",
        provenance: service.Provenance = "model_inferred",
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Assert an edge between records (auto-mints ^e_... ID if omitted)."""
        return _run(
            lambda: service.assert_edge(
                service.open_store(resolved),
                src,
                rel,
                dst,
                edge_id=edge_id,
                props=props,
                doc=doc,
                quote=quote,
                idempotency_key=idempotency_key,
                canon_status=canon_status,
                provenance=provenance,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_belief(
        holder: str,
        epistemic_state: service.EpistemicState,
        target: str,
        acquisition: service.AcquisitionKind,
        belief_id: str | None = None,
        source_event: str | None = None,
        origin_event_id: str | None = None,
        delivery_id: str | None = None,
        modality: service.BeliefModality = "factual",
        value: str | bool | int | float | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Assert a character belief with distinct source_event and origin_event_id."""
        return _run(
            lambda: service.assert_belief(
                service.open_store(resolved),
                holder,
                epistemic_state,
                target,
                acquisition=acquisition,
                belief_id=belief_id,
                source_event=source_event,
                origin_event_id=origin_event_id,
                delivery_id=delivery_id,
                modality=modality,
                value=value,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_delivery(
        recipient_id: str,
        channel: service.DeliveryChannel,
        summary: str,
        delivery_id: str | None = None,
        speech: str | None = None,
        event_id: str | None = None,
        fact_id: str | None = None,
        t_story: int | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Record an information delivery to a character."""
        return _run(
            lambda: service.record_delivery(
                service.open_store(resolved),
                recipient_id,
                channel,
                summary=summary,
                delivery_id=delivery_id,
                speech=speech,
                event_id=event_id,
                fact_id=fact_id,
                t_story=t_story,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_reader(
        target: str,
        reader_id: str | None = None,
        exposure: service.ExposureKind = "prominent",
        revealed_at_page: int | None = None,
        narrator_id: str | None = None,
        reliability: service.ReliabilityKind = "reliable",
        framing: str = "",
        omitted_by_narrator: bool = False,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Assert reader knowledge of a target record."""
        return _run(
            lambda: service.assert_reader(
                service.open_store(resolved),
                target,
                reader_id=reader_id,
                exposure=exposure,
                revealed_at_page=revealed_at_page,
                narrator_id=narrator_id,
                reliability=reliability,
                framing=framing,
                omitted_by_narrator=omitted_by_narrator,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_signal(
        concept: str,
        value: float,
        signal_id: str | None = None,
        target: str | None = None,
        t_page: int | None = None,
        t_story: int | None = None,
        phase: float | None = None,
        cycle: int | None = None,
        note: str = "",
        secret: bool = False,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Assert a dynamics signal point."""
        return _run(
            lambda: service.assert_signal(
                service.open_store(resolved),
                concept,
                value,
                signal_id=signal_id,
                target=target,
                t_page=t_page,
                t_story=t_story,
                phase=phase,
                cycle=cycle,
                note=note,
                secret=secret,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_retract(record_id: str, reason: str | None = None, branch: str = default_branch) -> dict[str, Any]:
        """Rule a record out and list what depended on it. Give the reason: it stops the idea being pitched again."""
        return _run(
            lambda: service.retract_record(
                service.open_store(resolved), record_id, reason=reason, branch=branch, commit_ctx=_ctx(branch)
            )
        )

    @tool
    def ikb_shelve(record_id: str, reason: str | None = None, branch: str = default_branch) -> dict[str, Any]:
        """Take a good idea out of canon and keep it in the workshop for another place."""
        return _run(
            lambda: service.shelve_record(
                service.open_store(resolved), record_id, reason=reason, branch=branch, commit_ctx=_ctx(branch)
            )
        )

    @tool
    def ikb_workshop(
        action: Literal["list", "revive"] = "list",
        record_id: str | None = None,
        reason: str | None = None,
        status: Literal["shelved", "rejected"] | None = None,
        tags: list[str] | None = None,
        limit: int = 50,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """List shelved and rejected ideas with their reasons (filter by status and tags), or revive one as tentative."""

        def run() -> dict[str, Any]:
            store = service.open_store(resolved)
            if action == "list":
                return service.list_workshop(store, status=status, tags=tags, limit=limit, branch=branch)
            if record_id is None:
                raise IcebergServiceError("record_id is required to revive", advice="Pass the record_id to revive")
            return service.revive_record(store, record_id, reason=reason, branch=branch, commit_ctx=_ctx(branch))

        return _run(run)

    @tool
    def ikb_dismantle(
        record_id: str,
        reason: str | None = None,
        status: Literal["shelved", "rejected"] = "shelved",
        dry_run: bool = False,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Set aside a scaffolding record and all scaffolding that rests on it, or nothing if canon rests on it."""
        return _run(
            lambda: service.dismantle_scaffolding(
                service.open_store(resolved),
                record_id,
                status=status,
                reason=reason,
                dry_run=dry_run,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_supersede(
        old_id: str,
        replacement: dict[str, Any] | None = None,
        new_id: str | None = None,
        updates: dict[str, Any] | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Supersede an existing record with a replacement."""
        return _run(
            lambda: service.supersede_record(
                service.open_store(resolved),
                old_id,
                replacement_json=replacement,
                new_id=new_id,
                updates=updates,
                branch=branch,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_apply(
        payload: str,
        fmt: Literal["auto", "json", "dsl"] = "auto",
        branch: str = default_branch,
        dry_run: bool = False,
    ) -> dict[str, Any]:
        """Write many records at once, all or none, as Line-DSL (one record per line) or a JSON WriteOpBatch.

        :: c:ann [Char committed] {"name":"Ann"}
        :: f:key [Fact committed] {"text":"The key is under the stone","visibility":"secret"}
        c:ann -located_at-> p:hall ^at1 [committed] {}
        delivery(c:ann, private_speech) ^d1 [committed] {"fact_id":"f:key","speech":"Look under it.","summary":"Told"}
        believes(c:ann, f:key, knows_true) ^b1 [committed] {"acquisition":"told_by","delivery_id":"^d1"}
        reader_knows(f:key, 12, reliable) ^r1 [committed] {}
        signal(tension, c:ann, 0.8) ^s1 [committed] {"t_page":12}

        A node line replaces the whole node; use ikb_node to change some fields.
        """
        return _run(
            lambda: service.apply_batch(
                service.open_store(resolved),
                payload,
                fmt=fmt,
                branch=branch,
                dry_run=dry_run,
                commit_ctx=_ctx(branch),
            )
        )

    @tool
    def ikb_check(branch: str = default_branch, pack: service.Pack | None = None) -> dict[str, Any]:
        """Check the whole story for contradictions. A text project is also compared with its last commit."""
        if resolved.is_dir():
            return _run(lambda: service.check_project(service.open_project(resolved), pack=pack, as_author=False))
        return _run(lambda: service.check_kb(service.open_store(resolved), branch=branch, pack=pack))

    @tool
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

        `as_of_page` and `as_of_story` stop at a page or story time. `full` detail adds the raw records.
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

    @tool
    def ikb_find(
        query: str,
        kinds: list[service.NodeKind] | None = None,
        limit: int = 15,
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

        `mode` "pov" (with `pov`) or "reader" (with `page`) shows only what they know. `page` and
        `story` stop at a page or story time.
        """
        return _run(
            lambda: service.find_in_kb(
                service.open_reader(resolved),
                query,
                kinds=kinds,
                limit=limit,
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

    @tool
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

    @tool
    def ikb_clusters(
        lens: service.Lens = "place",
        page_size: int = 25,
        mode: service.ProjectionMode = "author",
        pov: str | None = None,
        page: int | None = None,
        story: int | None = None,
        include_tentative: bool = False,
        include_undated_reveals: bool = False,
        max_content_rating: service.ContentRating | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """List clusters through a lens (place, group, arc)."""
        return _run(
            lambda: service.list_kb_clusters(
                service.open_reader(resolved),
                lens=lens,
                page_size=page_size,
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

    @tool
    def ikb_expand(
        cluster_id: str,
        kinds: list[service.NodeKind] | None = None,
        detail: service.Detail = "compact",
        limit: int = 50,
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
        """Expand one cluster into its member cards and relations."""
        return _run(
            lambda: service.expand_kb_cluster(
                service.open_reader(resolved),
                cluster_id,
                kinds=kinds,
                detail=detail,
                limit=limit,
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

    @tool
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

    @tool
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

    @tool
    def ikb_ach(
        hypotheses: list[str],
        diagnostic_only: bool = False,
        mode: service.ProjectionMode = "author",
        pov: str | None = None,
        page: int | None = None,
        story: int | None = None,
        include_tentative: bool = False,
        include_undated_reveals: bool = False,
        max_content_rating: service.ContentRating | None = None,
        branch: str = default_branch,
    ) -> dict[str, Any]:
        """Compute the Heuer ACH diagnosticity matrix."""
        return _run(
            lambda: service.get_ach(
                service.open_reader(resolved),
                hypotheses,
                diagnostic_only=diagnostic_only,
                mode=mode,
                pov=pov,
                page=page,
                story=story,
                include_tentative=include_tentative,
                include_undated_reveals=include_undated_reveals,
                max_content_rating=max_content_rating,
                branch=branch,
            ).model_dump(mode="json")
        )

    @tool
    def ikb_branch(
        action: Literal["list", "create"],
        name: str | None = None,
        from_branch: str = default_branch,
    ) -> dict[str, Any]:
        """List or create KB branches."""

        def run() -> dict[str, Any]:
            store = service.open_store(resolved)
            if action == "list":
                return service.list_kb_branches(store)
            if not name:
                raise IcebergServiceError("name is required for branch create", advice="Pass the new branch name")
            return service.create_kb_branch(store, name, from_branch=from_branch)

        return _run(run)

    @tool
    def ikb_diff(
        branch_a: str,
        branch_b: str,
        curves: bool = False,
        epistemic: bool = False,
        max_content_rating: service.ContentRating | None = None,
    ) -> dict[str, Any]:
        """Diff two branches (optionally including curves and epistemic diffs)."""
        return _run(
            lambda: service.diff_branches(
                service.open_store(resolved),
                branch_a,
                branch_b,
                curves=curves,
                epistemic=epistemic,
                max_content_rating=max_content_rating,
            )
        )

    @tool
    def ikb_merge(source_branch: str, into_branch: str = default_branch, dry_run: bool = False) -> dict[str, Any]:
        """Strict 3-way semantic branch merge under restricted agent trust."""
        return _run(
            lambda: service.merge_kb_branch(
                service.open_store(resolved),
                source_branch,
                into_branch=into_branch,
                dry_run=dry_run,
                commit_ctx=_ctx(into_branch),
            )
        )

    @tool
    def ikb_mermaid(
        view: Literal["cluster", "causal", "dynamics"] = "cluster",
        cluster_id: str | None = None,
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
                    cluster_id=cluster_id,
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
