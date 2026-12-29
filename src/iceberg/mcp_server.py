"""Thin `fastmcp` server wrapping `iceberg.service` under restricted agent trust."""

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

from . import service


def create_mcp_server(kb_path: str | Path | None = None) -> FastMCP:
    """Create a FastMCP server bound to `kb_path` with restricted agent `CommitContext` enforced."""
    resolved = service.resolve_kb_path(kb_path)
    mcp = FastMCP("iceberg")

    def _ctx(branch: str = "main") -> service.CommitContext:
        return service.build_commit_context(branch, force_agent_restricted=True)

    def _run(fn: Callable[[], Any]) -> Any:
        try:
            return fn()
        except service.IcebergValidationError as exc:
            return exc.payload
        except service.IcebergServiceError as exc:
            return {"ok": False, "error": str(exc)}

    @mcp.tool()
    def ikb_node(
        node_id: str,
        kind: service.NodeKind | None = None,
        updates: dict[str, Any] | None = None,
        doc: str | None = None,
        quote: str | None = None,
        branch: str = "main",
    ) -> dict[str, Any]:
        """Patch-style upsert of a node (preserves omitted fields and existing formal_spec)."""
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

    @mcp.tool()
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
        branch: str = "main",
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

    @mcp.tool()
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
        branch: str = "main",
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

    @mcp.tool()
    def ikb_delivery(
        recipient_id: str,
        channel: service.DeliveryChannel,
        summary: str,
        delivery_id: str | None = None,
        speech: str | None = None,
        event_id: str | None = None,
        fact_id: str | None = None,
        t_story: int | None = None,
        branch: str = "main",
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

    @mcp.tool()
    def ikb_reader(
        target: str,
        reader_id: str | None = None,
        exposure: service.ExposureKind = "prominent",
        revealed_at_page: int | None = None,
        narrator_id: str | None = None,
        reliability: service.ReliabilityKind = "reliable",
        framing: str = "",
        omitted_by_narrator: bool = False,
        branch: str = "main",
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

    @mcp.tool()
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
        branch: str = "main",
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

    @mcp.tool()
    def ikb_retract(record_id: str, reason: str | None = None, branch: str = "main") -> dict[str, Any]:
        """Mark a record rejected and return dependent R7 warnings."""
        return _run(
            lambda: service.retract_record(
                service.open_store(resolved), record_id, reason=reason, branch=branch, commit_ctx=_ctx(branch)
            )
        )

    @mcp.tool()
    def ikb_supersede(
        old_id: str,
        replacement: dict[str, Any] | None = None,
        new_id: str | None = None,
        updates: dict[str, Any] | None = None,
        branch: str = "main",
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

    @mcp.tool()
    def ikb_apply(
        payload: str,
        fmt: Literal["auto", "json", "dsl"] = "auto",
        branch: str = "main",
        dry_run: bool = False,
    ) -> dict[str, Any]:
        """Apply a JSON WriteOpBatch or Line-DSL batch atomically."""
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

    @mcp.tool()
    def ikb_check(branch: str = "main", pack: service.Pack | None = None) -> dict[str, Any]:
        """Validate the KB branch via iceberg-core."""
        return _run(lambda: service.check_kb(service.open_store(resolved), branch=branch, pack=pack))

    @mcp.tool()
    def ikb_pov(
        char_id: str,
        place_id: str | None = None,
        char_ids: list[str] | None = None,
        branch: str = "main",
        as_of_page: int | None = None,
        as_of_story: int | None = None,
        include_undated_reveals: bool = False,
    ) -> dict[str, Any]:
        """Return a zero-leak POV snapshot or scene WorldViewPacket."""
        return _run(
            lambda: service.get_pov(
                service.open_store(resolved),
                char_id,
                place_id=place_id,
                char_ids=char_ids,
                branch=branch,
                as_of_page=as_of_page,
                as_of_story=as_of_story,
                include_undated_reveals=include_undated_reveals,
            )
        )

    @mcp.tool()
    def ikb_find(query: str, limit: int = 15, branch: str = "main") -> dict[str, Any]:
        """Search visible nodes in the KB."""
        return _run(lambda: service.find_in_kb(service.open_store(resolved), query, branch=branch, limit=limit))

    @mcp.tool()
    def ikb_clusters(lens: service.Lens = "place", branch: str = "main") -> dict[str, Any]:
        """List clusters through a lens (place, group, arc)."""
        return _run(lambda: service.list_kb_clusters(service.open_store(resolved), lens=lens, branch=branch))

    @mcp.tool()
    def ikb_expand(cluster_id: str, branch: str = "main") -> dict[str, Any]:
        """Expand one cluster into its member cards and relations."""
        return _run(lambda: service.expand_kb_cluster(service.open_store(resolved), cluster_id, branch=branch))

    @mcp.tool()
    def ikb_slice(
        slice_name: str,
        target_id: str | None = None,
        branch: str = "main",
        limit: int = 15,
    ) -> dict[str, Any]:
        """Run a bounded typed graph slice."""
        return _run(
            lambda: service.run_slice(
                service.open_store(resolved), slice_name, target_id, branch=branch, limit=limit
            )
        )

    @mcp.tool()
    def ikb_ach(
        hypotheses: list[str],
        diagnostic_only: bool = False,
        branch: str = "main",
    ) -> dict[str, Any]:
        """Compute the Heuer ACH diagnosticity matrix."""
        return _run(
            lambda: service.get_ach(
                service.open_store(resolved), hypotheses, diagnostic_only=diagnostic_only, branch=branch
            ).model_dump(mode="json")
        )

    @mcp.tool()
    def ikb_branch(
        action: Literal["list", "create"],
        name: str | None = None,
        from_branch: str = "main",
    ) -> dict[str, Any]:
        """List or create KB branches."""
        if action == "list":
            return _run(lambda: service.list_kb_branches(service.open_store(resolved)))
        if not name:
            return {"ok": False, "error": "name is required for branch create"}
        return _run(lambda: service.create_kb_branch(service.open_store(resolved), name, from_branch=from_branch))

    @mcp.tool()
    def ikb_diff(
        branch_a: str,
        branch_b: str,
        curves: bool = False,
        epistemic: bool = False,
    ) -> dict[str, Any]:
        """Diff two branches (optionally including curves and epistemic diffs)."""
        return _run(
            lambda: service.diff_branches(
                service.open_store(resolved), branch_a, branch_b, curves=curves, epistemic=epistemic
            )
        )

    @mcp.tool()
    def ikb_merge(source_branch: str, into_branch: str = "main", dry_run: bool = False) -> dict[str, Any]:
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

    @mcp.tool()
    def ikb_mermaid(
        view: Literal["cluster", "causal", "dynamics"] = "cluster",
        cluster_id: str | None = None,
        center_id: str | None = None,
        hops: int = 2,
        max_nodes: int = 35,
        branch: str = "main",
    ) -> dict[str, Any]:
        """Export a lossy zero-leak Mermaid diagram."""
        return _run(
            lambda: {
                "ok": True,
                "view": view,
                "mermaid": service.export_mermaid(
                    service.open_store(resolved),
                    view=view,
                    cluster_id=cluster_id,
                    center_id=center_id,
                    hops=hops,
                    max_nodes=max_nodes,
                    branch=branch,
                ),
            }
        )

    return mcp
