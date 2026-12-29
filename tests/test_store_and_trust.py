"""Tests for GraphKB frontier-based store, branch forks, trust lattice, and active-read filters."""

from __future__ import annotations

from iceberg import (
    Char,
    CommitContext,
    Event,
    Fact,
    MemoryKBStore,
    QueryContext,
    ReaderAssertion,
    SetCanonStatusOp,
    SourceSpan,
    SupersedeOp,
    UpsertNodeOp,
    WriteOpBatch,
    AssertReaderKnowledgeOp,
)


def test_immutable_revisions_retcon_contamination_zero_and_branch_fork_isolation():
    store = MemoryKBStore(project_id="retcon-test")
    try:
        author_ctx = CommitContext(max_provenance="author_stated", now_iso="2026-12-26T00:00:00+00:00")

        # Rev 1 (Ch. 3): original canon fact
        original = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Fact(
                            id="f:ch3_murderer",
                            text="The butler poisoned the tea.",
                            provenance="author_stated",
                        )
                    ),
                )
            ),
            author_ctx,
        )

        # Rev 2 (Ch. 18): retcon supersedes Ch. 3 fact
        assert store.commit(
            WriteOpBatch(
                ops=(
                    SupersedeOp(
                        target_id="f:ch3_murderer",
                        replacement=Fact(
                            id="f:ch18_murderer",
                            text="The doctor poisoned the tea.",
                            provenance="author_stated",
                        ),
                    ),
                )
            ),
            author_ctx,
        ).ok

        # Default active-read filter: Contamination == 0 (old fact excluded!)
        active_snap = store.snapshot(QueryContext())
        assert "f:ch18_murderer" in active_snap.nodes
        assert "f:ch3_murderer" not in active_snap.nodes
        assert active_snap.nodes["f:ch18_murderer"].supersedes == "f:ch3_murderer"

        # Immutable historical read at rev 1 still sees Ch. 3 fact unmodified
        rev1_snap = store.snapshot(QueryContext(as_of_frontier=original.frontier))
        assert "f:ch3_murderer" in rev1_snap.nodes
        assert "f:ch18_murderer" not in rev1_snap.nodes

        # Explicit include_superseded=True shows both
        with_sup = store.snapshot(QueryContext(include_superseded=True))
        assert {"f:ch3_murderer", "f:ch18_murderer"} <= set(with_sup.nodes)

        # Branch fork isolation at rev 1
        fork_rev = store.create_branch("alt_ending", from_branch="main", at_frontier=original.frontier)
        assert fork_rev == original.frontier
        assert store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Fact(id="f:alt_only", text="The heiress fled.", provenance="author_stated")
                    ),
                )
            ),
            CommitContext(branch_id="alt_ending", max_provenance="author_stated", now_iso="2026-12-26T00:02:00+00:00"),
        ).ok
        assert "f:alt_only" in store.snapshot(QueryContext(branch_id="alt_ending")).nodes
        assert "f:ch3_murderer" in store.snapshot(QueryContext(branch_id="alt_ending")).nodes
        assert "f:ch18_murderer" not in store.snapshot(QueryContext(branch_id="alt_ending")).nodes
        assert "f:alt_only" not in store.snapshot(QueryContext(branch_id="main")).nodes

        with MemoryKBStore(project_id="retcon-test") as reloaded:
            reloaded.create_branch("alt_ending")
            for branch in ("main", "alt_ending"):
                reloaded.import_loro_bytes(branch, store.export_loro_bytes(branch))
                assert reloaded.export_jsonl(branch) == store.export_jsonl(branch)
                query = QueryContext(branch_id=branch)
                assert reloaded.snapshot(query).nodes == store.snapshot(query).nodes
    finally:
        store.close()


def test_trust_boundary_spans_and_intervals():
    store = MemoryKBStore()
    try:
        # Author commits authoritative fact
        assert store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Fact(id="f:canon", text="Tower is stone.", provenance="author_stated")
                    ),
                )
            ),
            CommitContext(max_provenance="author_stated"),
        ).ok

        # E1: Model trying to claim author_stated under default max_provenance="model_inferred" -> rejected
        res_elevate = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Fact(id="f:fake", text="Tower is glass.", provenance="author_stated")
                    ),
                )
            ),
            CommitContext(max_provenance="model_inferred"),
        )
        assert not res_elevate.ok
        assert any(d.rule_id == "E1_TRUST_VIOLATION" for d in res_elevate.validation.new_errors)

        # E1: Model trying to overwrite author_stated fact with model_inferred -> rejected
        res_overwrite = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Fact(id="f:canon", text="Tower is wood.", provenance="model_inferred")
                    ),
                )
            ),
            CommitContext(max_provenance="model_inferred", allow_trust_override=False),
        )
        assert not res_overwrite.ok
        assert any(d.rule_id == "E1_TRUST_VIOLATION" for d in res_overwrite.validation.new_errors)

        # E1: Model trying to reject author_stated fact via SetCanonStatusOp -> rejected
        res_status = store.commit(
            WriteOpBatch(
                ops=(SetCanonStatusOp(target_id="f:canon", canon_status="rejected", provenance="model_inferred"),)
            ),
            CommitContext(max_provenance="model_inferred", allow_trust_override=False),
        )
        assert not res_status.ok
        assert any(d.rule_id == "E1_TRUST_VIOLATION" for d in res_status.validation.new_errors)

        # Trusted caller with allow_trust_override=True succeeds
        res_override = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Fact(id="f:canon", text="Tower is granite.", provenance="model_inferred")
                    ),
                )
            ),
            CommitContext(max_provenance="model_inferred", allow_trust_override=True),
        )
        assert res_override.ok

        # E2_INVALID_SPAN: end > len(doc_text) and start >= end
        res_span = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Fact(
                            id="f:span_bad",
                            text="Snippet",
                            spans=(SourceSpan(doc_id="ch1", start=0, end=50),),
                        )
                    ),
                )
            ),
            CommitContext(max_provenance="model_inferred"),
            source_texts={"ch1": "Short text."},
        )
        assert not res_span.ok
        assert any(d.rule_id == "E2_INVALID_SPAN" for d in res_span.validation.new_errors)

        # E3_INVALID_INTERVAL: valid_from >= valid_until
        res_interval = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(
                        node=Char(
                            id="c:bad_int",
                            name="Bad",
                            valid_from_story=10,
                            valid_until_story=5,
                        )
                    ),
                )
            ),
            CommitContext(max_provenance="model_inferred"),
        )
        assert not res_interval.ok
        assert any(d.rule_id == "E3_INVALID_INTERVAL" for d in res_interval.validation.new_errors)
    finally:
        store.close()


def test_view_status_and_temporal_query_gates():
    store = MemoryKBStore()
    try:
        assert store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Fact(id="f:comm", text="Committed", canon_status="committed")),
                    UpsertNodeOp(node=Fact(id="f:tent", text="Tentative", canon_status="tentative")),
                    UpsertNodeOp(
                        node=Fact(id="f:hyp", text="What if?", canon_status="hypothetical")
                    ),
                    UpsertNodeOp(node=Fact(id="f:rej", text="Rejected", canon_status="rejected")),
                    UpsertNodeOp(node=Event(id="e:p2", summary="Page 2 event", t_story=2, t_page=2)),
                    UpsertNodeOp(node=Event(id="e:p8", summary="Page 8 event", t_story=8, t_page=8)),
                    AssertReaderKnowledgeOp(
                        assertion=ReaderAssertion(id="^r2", target="f:comm", revealed_at_page=2)
                    ),
                    AssertReaderKnowledgeOp(
                        assertion=ReaderAssertion(id="^r8", target="f:comm", revealed_at_page=8)
                    ),
                )
            ),
            CommitContext(max_provenance="model_inferred"),
        ).ok

        # Default: committed only
        s0 = store.snapshot(QueryContext())
        assert "f:comm" in s0.nodes
        assert "f:tent" not in s0.nodes
        assert "f:hyp" not in s0.nodes
        assert "f:rej" not in s0.nodes

        # View/status toggles
        assert "f:tent" in store.snapshot(QueryContext(include_tentative=True)).nodes
        assert "f:hyp" in store.snapshot(QueryContext(include_hypothetical=True)).nodes
        assert "f:rej" in store.snapshot(QueryContext(include_rejected=True)).nodes

        # as_of_page cutoff
        s_p5 = store.snapshot(QueryContext(as_of_page=5))
        assert "e:p2" in s_p5.nodes and "e:p8" not in s_p5.nodes
        assert "^r2" in s_p5.reader_assertions and "^r8" not in s_p5.reader_assertions

        # as_of_story cutoff
        s_t5 = store.snapshot(QueryContext(as_of_story=5))
        assert "e:p2" in s_t5.nodes and "e:p8" not in s_t5.nodes
    finally:
        store.close()
