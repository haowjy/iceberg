"""Tests for Iceberg v0.5 ACH matrix, lossy Mermaid export, Warrant-on-Edge visibility, and anachrony."""

from __future__ import annotations

import pytest

from iceberg import (
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    Char,
    CommitContext,
    Constraint,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    MemoryKBStore,
    Object,
    Place,
    ProjectionKey,
    ReaderAssertion,
    SetFormalSpecOp,
    SignalAssertion,
    TransactionValidationResult,
    UpsertNodeOp,
    WriteOpBatch,
    project_snapshot,
)
from iceberg import validator as validator_module
from iceberg.clusters import ClusterError, ViewQuery
from iceberg.formal.runner import (
    SEMANTIC_HASH_VERSION,
    build_confirmed_formal_spec,
    verify,
)
from iceberg.formal.schema import ScenarioSpec
from iceberg.viz_api import (
    get_ach_matrix,
    get_timeline_projection,
    to_mermaid,
)

TRUSTED = CommitContext(
    max_provenance="author_stated",
    allow_trust_override=True,
    allow_formal_spec_write=True,
    allow_anachrony_exemption=True,
)


def _node(node):
    return UpsertNodeOp(node=node)


def _edge(eid, src, rel, dst, **props):
    return AssertEdgeOp(edge=EdgeAssertion(id=eid, src=src, rel=rel, dst=dst, props=props, valid_from_page=1))


def _shown(rid, target, page=None, exposure="prominent"):
    return AssertReaderKnowledgeOp(
        assertion=ReaderAssertion(id=rid, target=target, revealed_at_page=page, exposure=exposure)
    )


def _signal(sid, concept, value, **kw):
    return AssertSignalOp(signal=SignalAssertion(id=sid, concept=concept, value=value, **kw))


def _commit(store, *ops):
    res = store.commit(WriteOpBatch(ops=ops), TRUSTED)
    assert res.ok, res.diagnostics
    return res


def _query(store, mode="author", **kw):
    return ViewQuery(
        projection=ProjectionKey(
            branch_id="main",
            frontier=store.head_frontier(),
            projection_mode=mode,
            **kw,
        )
    )


def test_ach_matrix_states_diagnosticity_ranking_and_warrants():
    with MemoryKBStore(pack="core") as store:
        _commit(
            store,
            _node(Fact(id="f:h1", text="Hypothesis A: Operator error", role="claim")),
            _node(Fact(id="f:h2", text="Hypothesis B: Design flaw", role="claim")),
            _node(Fact(id="f:ev_diag", text="Graphite-tipped control rods", role="evidence")),
            _node(Fact(id="f:ev_both", text="Power surged before scram", role="evidence")),
            _node(Fact(id="f:ev_unlinked", text="Unrelated shift roster", role="evidence")),
            _node(Fact(id="f:ev_conflict", text="Disputed log entry")),
            _node(Fact(id="f:warrant1", text="Positive void coefficient amplifies reactivity")),
            _node(Fact(id="f:warrant2", text="Physics review confirms warrant1")),
            _node(Object(id="o:tape", name="Telemetry tape")),
            _node(Event(id="e:scram", summary="AZ-5 pressed", t_page=2, t_story=2)),
            # f:ev_diag refutes h1 and supports h2 -> diagnostic!
            _edge("^e1", "f:ev_diag", "refutes", "f:h1"),
            _edge("^e2", "f:ev_diag", "implies", "f:h2"),
            # Chained Warrant-on-Edge targeting ^e2
            _edge("^w1", "f:warrant1", "implies", "^e2"),
            _edge("^w2", "f:warrant2", "implies", "^w1"),
            # f:ev_both supports both h1 and h2 -> non-diagnostic
            _edge("^e3", "f:ev_both", "implies", "f:h1"),
            _edge("^e4", "f:ev_both", "implies", "f:h2"),
            # f:ev_conflict both implies and refutes h1 -> conflicted (diagnostic)
            _edge("^e5", "f:ev_conflict", "implies", "f:h1"),
            _edge("^e6", "f:ev_conflict", "refutes", "f:h1"),
            # Object and Event incident to refutes enter rows
            _edge("^e7", "o:tape", "refutes", "f:h1"),
            _edge("^e8", "e:scram", "refutes", "f:h1"),
        )

        matrix = get_ach_matrix(store, _query(store), ["f:h1", "f:h2"])
        # h2 has 0 contradicts, h1 has 3 contradicts (f:ev_diag, o:tape, e:scram; f:ev_conflict is conflicted)
        assert [h.hypothesis_id for h in matrix.hypotheses] == ["f:h2", "f:h1"]
        assert matrix.hypotheses[0].contradicts_count == 0
        assert matrix.hypotheses[1].contradicts_count == 3
        assert matrix.hypotheses[1].conflicted_count == 1

        by_ev = {r.evidence_id: r for r in matrix.rows}
        assert set(by_ev) == {"e:scram", "f:ev_both", "f:ev_conflict", "f:ev_diag", "f:ev_unlinked", "o:tape"}
        assert by_ev["f:ev_diag"].diagnostic is True
        assert by_ev["f:ev_both"].diagnostic is False
        assert by_ev["f:ev_unlinked"].diagnostic is False
        assert by_ev["f:ev_conflict"].diagnostic is True

        diag_cells = {c.hypothesis_id: c for c in by_ev["f:ev_diag"].cells}
        assert diag_cells["f:h1"].state == "contradicts"
        assert diag_cells["f:h2"].state == "supports"
        assert diag_cells["f:h2"].warrant_ids == ("^w1", "^w2")

        conflict_cells = {c.hypothesis_id: c for c in by_ev["f:ev_conflict"].cells}
        assert conflict_cells["f:h1"].state == "conflicted"
        assert conflict_cells["f:h2"].state == "unlinked"

        # diagnostic_only filters out non-diagnostic rows
        filtered = get_ach_matrix(store, _query(store), ["f:h1", "f:h2"], diagnostic_only=True)
        assert {r.evidence_id for r in filtered.rows} == {"e:scram", "f:ev_conflict", "f:ev_diag", "o:tape"}


def test_ach_matrix_zero_leak_in_reader_mode():
    with MemoryKBStore(pack="core") as store:
        _commit(
            store,
            _node(Fact(id="f:h1", text="Public hypothesis", role="claim")),
            _node(Fact(id="f:h_secret", text="UNSEEN hypothesis", visibility="secret", role="claim")),
            _node(Fact(id="f:pub_ev", text="Public clue", role="evidence")),
            _node(Fact(id="f:sec_ev", text="UNSEEN clue", visibility="secret", role="evidence")),
            _node(Fact(id="f:sec_warrant", text="UNSEEN warrant", visibility="secret")),
            _edge("^e_pub", "f:pub_ev", "implies", "f:h1"),
            _edge("^e_sec", "f:sec_ev", "refutes", "f:h1"),
            _edge("^w_sec", "f:sec_warrant", "implies", "^e_pub"),
            _shown("^r_h1", "f:h1", 1),
            _shown("^r_ev", "f:pub_ev", 1),
        )
        reader_q = _query(store, mode="reader", as_of_syuzhet_page=2)
        matrix = get_ach_matrix(store, reader_q, ["f:h1", "f:h_secret"])
        dumped = matrix.model_dump_json()
        assert "UNSEEN" not in dumped
        assert [h.hypothesis_id for h in matrix.hypotheses] == ["f:h1"]
        assert [r.evidence_id for r in matrix.rows] == ["f:pub_ev"]
        assert matrix.rows[0].cells[0].warrant_ids == ()

        with pytest.raises(ClusterError, match="NOT_FOUND_OR_HIDDEN"):
            get_ach_matrix(store, reader_q, ["f:h_secret"])


def test_to_mermaid_cluster_causal_dynamics_truncation_and_sanitization():
    with MemoryKBStore() as store:
        _commit(
            store,
            _node(Place(id="p:港-1", name='<b>Harbor</b>\n"North"')),
            _node(Char(id="c:林渊", name="Lin Yuan")),
            _node(Fact(id="f:ev", text="Oil slick")),
            _node(Fact(id="f:claim", text="Arson")),
            _node(Fact(id="f:warrant", text="Lamp oil burns <hot>")),
            _node(Fact(id="f:secret", text="UNSEEN secret", visibility="secret")),
            _edge("^at", "c:林渊", "located_at", "p:港-1"),
            _edge("^imp", "f:ev", "implies", "f:claim"),
            _edge("^war", "f:warrant", "implies", "^imp"),
            _edge("^sec", "f:secret", "implies", "f:claim"),
            _signal("^s1", "tension", 0.3, t_page=1),
            _signal("^s2", "tension", 0.9, t_page=3),
            _shown("^r1", "f:ev", 1),
            _shown("^r2", "f:claim", 1),
        )

        # Cluster view: subgraphs, HTML stripped, quotes escaped, newlines collapsed
        cluster_mmd = to_mermaid(store, _query(store), view="cluster", direction="LR")
        assert cluster_mmd.startswith("flowchart LR\n")
        assert "subgraph " in cluster_mmd
        assert "<b>" not in cluster_mmd
        assert "Harbor 'North'" in cluster_mmd

        # Causal view: Warrant-on-Edge rendered as diamond {"..."} linked to target endpoints
        causal_mmd = to_mermaid(store, _query(store), view="causal", direction="TD")
        assert causal_mmd.startswith("flowchart TD\n")
        assert '{"warrant: Lamp oil burns"}' in causal_mmd
        assert "-.->|warrants|" in causal_mmd
        assert "-.->|on|" in causal_mmd
        assert "-.->|supports|" in causal_mmd

        # Dynamics view: xychart-beta
        dyn_mmd = to_mermaid(store, _query(store), view="dynamics")
        assert dyn_mmd.startswith("xychart-beta\n")
        assert "x-axis [1, 3]" in dyn_mmd
        assert 'line "tension" [0.3, 0.9]' in dyn_mmd

        # Truncation cap comment
        trunc_mmd = to_mermaid(store, _query(store), view="causal", max_nodes=2)
        assert "%% Truncated: showing 2 of 6 nodes; pass --cluster or --center --hops to narrow" in trunc_mmd

        # Zero-leak in reader view
        reader_q = _query(store, mode="reader", as_of_syuzhet_page=2)
        reader_mmd = to_mermaid(store, reader_q, view="causal")
        assert "UNSEEN" not in reader_mmd
        assert "f:secret" not in reader_mmd


def test_to_mermaid_cluster_renders_error_links(monkeypatch):
    with MemoryKBStore() as store:
        monkeypatch.setattr(
            validator_module, "validate_transaction", lambda *a, **k: TransactionValidationResult(ok=True)
        )
        _commit(
            store,
            _node(Event(id="e:1", summary="First", t_page=1, t_story=5)),
            _node(Event(id="e:2", summary="Second", t_page=2, t_story=4)),
            _edge("^bad", "e:2", "caused_by", "e:1"),
        )
        mmd = to_mermaid(store, _query(store), view="cluster")
        assert "R3_TEMPORAL_PARADOX" in mmd
        assert "linkStyle " in mmd
        assert "stroke:#dc2626" in mmd


def test_undated_reveals_and_covert_violates_zero_leak():
    with MemoryKBStore() as store:
        _commit(
            store,
            _node(Char(id="c:ann", name="Ann")),
            _node(Char(id="c:bob", name="Bob")),
            _node(Group(id="g:guild", name="Guild")),
            _node(Constraint(id="k:law", name="Law", statement="No smuggling.")),
            _node(Event(id="e:undated", summary="Undated scene", actors=("c:ann",))),
            _node(Fact(id="f:undated", text="Undated clue", visibility="secret")),
            _signal("^sig_undated", "tension", 0.5),
            _shown("^r_undated", "f:undated", page=None),
            _edge("^v_char_covert", "c:bob", "violates", "k:law", public=False, cost_paid=True),
            _edge("^v_group_default", "g:guild", "violates", "k:law", cost_paid=True),
            _edge("^v_group_public", "g:guild", "violates", "k:law", public=True, cost_paid=True),
            _edge("^ann_guild", "c:ann", "member_of", "g:guild"),
            _edge("^bob_guild", "c:bob", "member_of", "g:guild"),
        )

        # Default include_undated_reveals=False hides undated event, reader assertion, and signal
        r_default = project_snapshot(
            store,
            ProjectionKey(
                branch_id="main",
                frontier=store.head_frontier(),
                projection_mode="reader",
                as_of_syuzhet_page=1,
            ),
        )
        assert "e:undated" not in r_default.nodes
        assert "f:undated" not in r_default.nodes
        assert "^sig_undated" not in r_default.signals

        # include_undated_reveals=True surfaces undated event, reader assertion, and signal
        r_undated = project_snapshot(
            store,
            ProjectionKey(
                branch_id="main",
                frontier=store.head_frontier(),
                projection_mode="reader",
                as_of_syuzhet_page=1,
                include_undated_reveals=True,
            ),
        )
        assert "e:undated" in r_undated.nodes
        assert "f:undated" in r_undated.nodes
        assert "^sig_undated" in r_undated.signals

        # Covert Char/Group violates edges are hidden from Ann's POV; public Group violates is visible
        ann_pov = project_snapshot(
            store,
            ProjectionKey(
                branch_id="main",
                frontier=store.head_frontier(),
                projection_mode="pov",
                pov_char_id="c:ann",
            ),
        )
        assert "^v_char_covert" not in ann_pov.edges
        assert "^v_group_default" not in ann_pov.edges
        assert "^v_group_public" in ann_pov.edges
        # Bob sees his own covert violation
        bob_pov = project_snapshot(
            store,
            ProjectionKey(
                branch_id="main",
                frontier=store.head_frontier(),
                projection_mode="pov",
                pov_char_id="c:bob",
            ),
        )
        assert "^v_char_covert" in bob_pov.edges


def test_anachrony_exemption_in_z3_and_timeline_and_semantic_hash_version():
    assert SEMANTIC_HASH_VERSION == 2
    with MemoryKBStore() as store:
        _commit(
            store,
            _node(Place(id="p:a", name="A")),
            _node(Place(id="p:b", name="B")),
            _node(Char(id="c:hero", name="Hero")),
            _node(Event(id="e:1", summary="Future cause", t_page=1, t_story=10, location_id="p:a", actors=("c:hero",))),
            _node(Event(id="e:2", summary="Past effect", t_page=2, t_story=2, location_id="p:b", actors=("c:hero",))),
            _edge("^loop", "e:2", "caused_by", "e:1", anachrony=True),
            _node(Constraint(id="k:travel", name="Travel", statement="A to B takes 2.")),
        )
        snap = store.snapshot()
        spec = build_confirmed_formal_spec(
            snap.nodes["k:travel"],
            snap,
            "arith.travel_time_bound",
            {"side_a": "p:a", "side_b": "p:b", "min_time": 2},
        )
        _commit(store, SetFormalSpecOp(target_id="k:travel", formal_spec=spec))

        # Timeline reports the exempt anachrony edge with anachrony=True
        tl = get_timeline_projection(store, _query(store))
        assert len(tl.paradox_arcs) == 1
        assert tl.paradox_arcs[0].anachrony is True
        assert tl.paradox_arcs[0].kind == "causal"

        # Z3 excludes the anachrony-exempt edge from temporal ordering, so the check passes instead of base_inconsistent
        sc = ScenarioSpec(
            scenario_id="anachrony_z3",
            projection=ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode="author"),
            horizon=1,
            allowed_action_schemas=(),
            check_kind="arithmetic_consistency",
            goal_or_violation_id="k:travel",
        )
        res = verify(store, sc)
        assert res.status == "PASS"
