"""Positive and negative fixture tests for the deterministic validator rules (R1–R8, F1–F3)."""

from __future__ import annotations

import pytest

from iceberg import (
    AssertBeliefOp,
    AssertEdgeOp,
    BeliefAssertion,
    Char,
    CommitContext,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    Object,
    Place,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SupersedeOp,
    Thread,
    UpsertNodeOp,
    ValidationSnapshot,
    WriteOpBatch,
    validate,
    validate_raw_maps,
)
from iceberg.store_loro import LoroKBStore, MemoryKBStore


def _author_ctx() -> CommitContext:
    return CommitContext(max_provenance="author_stated")


def test_r1_dangling_ref_active_vs_historical():
    store = MemoryKBStore()
    try:
        # Missing structural ref -> R1 error
        res_bad = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Event(id="e:1", summary="Meet", location_id="p:missing")),
                )
            ),
            _author_ctx(),
        )
        assert not res_bad.ok
        assert any(d.rule_id == "R1_DANGLING_REF" for d in res_bad.validation.new_errors)

        # Superseded fact may still be referenced by historical DeliveryRecord & BeliefAssertion
        assert store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Char(id="c:a", name="Alice", provenance="author_stated")),
                    UpsertNodeOp(node=Fact(id="f:v1", text="Bridge is open", provenance="author_stated")),
                    RecordDeliveryOp(
                        delivery=DeliveryRecord(
                            id="^d1",
                            recipient_id="c:a",
                            fact_id="f:v1",
                            channel="initial_fact",
                            summary="Bridge is open",
                            t_story=0,
                            provenance="author_stated",
                        )
                    ),
                    AssertBeliefOp(
                        belief=BeliefAssertion(
                            id="^b1",
                            holder="c:a",
                            target="f:v1",
                            epistemic_state="knows_true",
                            acquisition="observed",
                            delivery_id="^d1",
                            provenance="author_stated",
                        )
                    ),
                )
            ),
            _author_ctx(),
        ).ok
        # Superseding f:v1 -> f:v2 commits cleanly with R7 warning (no R1 error!)
        res_sup = store.commit(
            WriteOpBatch(
                ops=(
                    SupersedeOp(
                        target_id="f:v1",
                        replacement=Fact(id="f:v2", text="Bridge collapsed", provenance="author_stated"),
                    ),
                )
            ),
            _author_ctx(),
        )
        assert res_sup.ok
        assert any(
            d.rule_id == "R7_STALE_DEPENDENCY"
            and d.severity == "warning"
            and d.subject_id == "^b1"
            and d.message.startswith("REMEMBERED_SUPERSEDED_FACT:")
            for d in res_sup.validation.warnings
        )
    finally:
        store.close()


def test_r2_causal_cycle():
    store = MemoryKBStore()
    try:
        # Cycle: e1 -> e2 -> e1, plus innocent downstream e3 (e2 enables e3)
        res_cyc = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Event(id="e:1", summary="A")),
                    UpsertNodeOp(node=Event(id="e:2", summary="B")),
                    UpsertNodeOp(node=Event(id="e:3", summary="C")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c1", src="e:2", rel="caused_by", dst="e:1")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c2", src="e:2", rel="enables", dst="e:1")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c3", src="e:2", rel="enables", dst="e:3")),
                )
            ),
            _author_ctx(),
        )
        assert not res_cyc.ok
        r2 = [d for d in res_cyc.validation.new_errors if d.rule_id == "R2_CAUSAL_CYCLE"]
        assert {d.subject_id for d in r2} == {"e:1", "e:2", "e:3"}
        assert all(d.witness_ids == () for d in r2)

        # Acyclic chain passes
        res_ok = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Event(id="e:1", summary="A", t_story=1)),
                    UpsertNodeOp(node=Event(id="e:2", summary="B", t_story=2)),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c1", src="e:2", rel="caused_by", dst="e:1")),
                )
            ),
            _author_ctx(),
        )
        assert res_ok.ok
    finally:
        store.close()


def test_r3_temporal_paradox_phase2_null_rank_and_foreshadow():
    store = MemoryKBStore()
    try:
        # Phase 2 counterexample: 0 -> None -> 0 violates strict '<' across nullable t_story
        res_bad = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Event(id="e:0", summary="Start", t_story=0, t_page=0)),
                    UpsertNodeOp(node=Event(id="e:mid", summary="Unranked bridge", t_story=None, t_page=1)),
                    UpsertNodeOp(node=Event(id="e:end", summary="Same rank", t_story=0, t_page=2)),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c1", src="e:mid", rel="caused_by", dst="e:0")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c2", src="e:end", rel="caused_by", dst="e:mid")),
                )
            ),
            _author_ctx(),
        )
        assert not res_bad.ok
        r3 = [d for d in res_bad.validation.new_errors if d.rule_id == "R3_TEMPORAL_PARADOX"]
        assert any(d.subject_id == "e:end" and "e:0" in d.witness_ids for d in r3)

        # Foreshadowing with setup.t_page >= payoff.t_page -> R3 error
        res_fs_bad = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Event(id="e:s", summary="Setup", t_page=5)),
                    UpsertNodeOp(node=Event(id="e:p", summary="Payoff", t_page=5)),
                    AssertEdgeOp(edge=EdgeAssertion(id="^fs1", src="e:s", rel="foreshadows", dst="e:p")),
                )
            ),
            _author_ctx(),
        )
        assert not res_fs_bad.ok
        assert any(d.rule_id == "R3_TEMPORAL_PARADOX" for d in res_fs_bad.validation.new_errors)

        # Valid 0 -> None -> 1 and setup.t_page < payoff.t_page -> passes
        res_ok = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Event(id="e:0", summary="Start", t_story=0, t_page=0)),
                    UpsertNodeOp(node=Event(id="e:mid", summary="Unranked bridge", t_story=None, t_page=1)),
                    UpsertNodeOp(node=Event(id="e:end", summary="Later", t_story=1, t_page=2)),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c1", src="e:mid", rel="caused_by", dst="e:0")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^c2", src="e:end", rel="caused_by", dst="e:mid")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^fs1", src="e:0", rel="foreshadows", dst="e:end")),
                )
            ),
            _author_ctx(),
        )
        assert res_ok.ok
    finally:
        store.close()


def test_r4_spatial_cycle_and_multi_loc():
    store = MemoryKBStore()
    try:
        # R4a: Spatial containment cycle via parent_place_id + contains
        res_cyc = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Place(id="p:a", name="A", parent_place_id="p:b")),
                    UpsertNodeOp(node=Place(id="p:b", name="B")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^cnt1", src="p:a", rel="contains", dst="p:b")),
                )
            ),
            _author_ctx(),
        )
        assert not res_cyc.ok
        assert any(d.rule_id == "R4_SPATIAL_CYCLE_AND_MULTI_LOC" for d in res_cyc.validation.new_errors)

        # R4b: Overlapping located_at for Char
        res_overlap = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Char(id="c:lin", name="Lin")),
                    UpsertNodeOp(node=Place(id="p:a", name="A")),
                    UpsertNodeOp(node=Place(id="p:b", name="B")),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^l1", src="c:lin", rel="located_at", dst="p:a", valid_from_story=1, valid_until_story=5
                        )
                    ),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^l2", src="c:lin", rel="located_at", dst="p:b", valid_from_story=4, valid_until_story=8
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert not res_overlap.ok
        assert any(d.rule_id == "R4_SPATIAL_CYCLE_AND_MULTI_LOC" for d in res_overlap.validation.new_errors)

        # Half-open adjacent [1, 5) and [5, 8) passes!
        res_adj = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Char(id="c:lin", name="Lin")),
                    UpsertNodeOp(node=Place(id="p:a", name="A")),
                    UpsertNodeOp(node=Place(id="p:b", name="B")),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^l1", src="c:lin", rel="located_at", dst="p:a", valid_from_story=1, valid_until_story=5
                        )
                    ),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^l2", src="c:lin", rel="located_at", dst="p:b", valid_from_story=5, valid_until_story=8
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert res_adj.ok
    finally:
        store.close()


def test_r5_dead_actor_acting_and_posthumous_exception():
    store = MemoryKBStore()
    try:
        # Dead actor acting after death -> R5 error
        res_bad = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Char(id="c:v", name="Victim")),
                    UpsertNodeOp(node=Event(id="e:die", summary="Killed", t_story=3, kills=("c:v",))),
                    UpsertNodeOp(node=Event(id="e:act", summary="Speaks", t_story=4, actors=("c:v",))),
                )
            ),
            _author_ctx(),
        )
        assert not res_bad.ok
        assert any(d.rule_id == "R5_DEAD_ACTOR_ACTING" for d in res_bad.validation.new_errors)

        # Posthumous actor exception -> passes
        res_ok = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Char(id="c:v", name="Victim")),
                    UpsertNodeOp(node=Event(id="e:die", summary="Killed", t_story=3, kills=("c:v",))),
                    UpsertNodeOp(
                        node=Event(
                            id="e:ghost",
                            summary="Ghost appears",
                            t_story=4,
                            actors=("c:v",),
                            posthumous_actors=("c:v",),
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert res_ok.ok
    finally:
        store.close()


def test_r6_epistemic_leak_core4_whisper_muffled_and_door_blocked():
    store = MemoryKBStore()
    try:
        # Base room setup: study and hall separated by a CLOSED door, with sightline & sound bleed
        assert store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Place(id="p:study", name="Study")),
                    UpsertNodeOp(node=Place(id="p:hall", name="Hall")),
                    UpsertNodeOp(node=Char(id="c:a", name="Alice")),
                    UpsertNodeOp(node=Char(id="c:b", name="Bob")),
                    UpsertNodeOp(node=Fact(id="f:secret", text="Code is 42", visibility="secret")),
                    UpsertNodeOp(
                        node=Event(id="e:whisper", summary="Alice whispers", t_story=1, location_id="p:study", actors=("c:a",))
                    ),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^conn", src="p:study", rel="connected_to", dst="p:hall", props={"door": "locked"}
                        )
                    ),
                    AssertEdgeOp(edge=EdgeAssertion(id="^sight", src="p:hall", rel="sightline_to", dst="p:study")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^sound", src="p:study", rel="sound_bleeds_to", dst="p:hall")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^loc_a", src="c:a", rel="located_at", dst="p:study")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^loc_b", src="c:b", rel="located_at", dst="p:hall")),
                    RecordDeliveryOp(
                        delivery=DeliveryRecord(
                            id="^d_muffled",
                            recipient_id="c:b",
                            event_id="e:whisper",
                            channel="sensory_clue",
                            summary="Muffled voices carry through the closed door.",
                            speech=None,
                            t_story=1,
                        )
                    ),
                )
            ),
            _author_ctx(),
        ).ok

        # Core 4 counterexample 1: Bob claims observed belief via sensory_clue (muffled bleed / whisper bystander) -> R6 error
        res_muffled = store.commit(
            WriteOpBatch(
                ops=(
                    AssertBeliefOp(
                        belief=BeliefAssertion(
                            id="^b_leak1",
                            holder="c:b",
                            target="f:secret",
                            epistemic_state="knows_true",
                            acquisition="observed",
                            source_event="e:whisper",
                            delivery_id="^d_muffled",
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert not res_muffled.ok
        r6_muffled = [d for d in res_muffled.validation.new_errors if d.rule_id == "R6_EPISTEMIC_LEAK"]
        assert len(r6_muffled) == 1
        assert "initial_fact" in r6_muffled[0].message
        assert "private_speech" in r6_muffled[0].message
        assert "audible_speech" in r6_muffled[0].message
        assert "fact_id" in r6_muffled[0].message

        # Core 4 counterexample 2: Bob claims observed belief with delivery_id=None through closed door -> R6 error
        res_closed = store.commit(
            WriteOpBatch(
                ops=(
                    AssertBeliefOp(
                        belief=BeliefAssertion(
                            id="^b_leak2",
                            holder="c:b",
                            target="e:whisper",
                            epistemic_state="knows_true",
                            acquisition="observed",
                            source_event="e:whisper",
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert not res_closed.ok
        r6_closed = [d for d in res_closed.validation.new_errors if d.rule_id == "R6_EPISTEMIC_LEAK"]
        assert len(r6_closed) == 1
        assert r6_closed[0].message == "Observation lacks authorized delivery or perception"

        # Authorized private_speech delivery with non-empty speech -> passes!
        res_auth = store.commit(
            WriteOpBatch(
                ops=(
                    RecordDeliveryOp(
                        delivery=DeliveryRecord(
                            id="^d_priv",
                            recipient_id="c:b",
                            event_id="e:whisper",
                            fact_id="f:secret",
                            channel="private_speech",
                            summary="Alice whispers: Code is 42",
                            speech="Code is 42",
                            t_story=1,
                        )
                    ),
                    AssertBeliefOp(
                        belief=BeliefAssertion(
                            id="^b_ok",
                            holder="c:b",
                            target="f:secret",
                            epistemic_state="knows_true",
                            acquisition="observed",
                            source_event="e:whisper",
                            delivery_id="^d_priv",
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert res_auth.ok
    finally:
        store.close()


def test_r7_stale_world_dependency_and_cycle_safety():
    store = MemoryKBStore()
    try:
        assert store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Fact(id="f:base", text="Gate is iron", provenance="author_stated")),
                    UpsertNodeOp(node=Fact(id="f:dep1", text="Magnet sticks to gate", provenance="author_stated")),
                    UpsertNodeOp(node=Fact(id="f:dep2", text="Trap triggers", provenance="author_stated")),
                    UpsertNodeOp(node=Thread(id="t:escape", summary="Escape plan", provenance="author_stated")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^d1", src="f:dep1", rel="depends_on", dst="f:base", provenance="author_stated")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^d2", src="f:dep2", rel="depends_on", dst="f:dep1", provenance="author_stated")),
                    # Dependency cycle between dep1 and dep2 must terminate cleanly
                    AssertEdgeOp(edge=EdgeAssertion(id="^d3", src="f:dep1", rel="depends_on", dst="f:dep2", provenance="author_stated")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^d4", src="t:escape", rel="depends_on", dst="f:dep2", provenance="author_stated")),
                )
            ),
            _author_ctx(),
        ).ok

        res = store.commit(
            WriteOpBatch(
                ops=(
                    SupersedeOp(
                        target_id="f:base",
                        replacement=Fact(id="f:base_v2", text="Gate is oak", provenance="author_stated"),
                    ),
                )
            ),
            _author_ctx(),
        )
        assert res.ok
        r7 = [d for d in res.validation.warnings if d.rule_id == "R7_STALE_DEPENDENCY"]
        assert {"f:dep1", "f:dep2", "t:escape"} <= {d.subject_id for d in r7}
        assert all(d.message.startswith("STALE_WORLD_DEPENDENCY:") for d in r7)
    finally:
        store.close()


def test_r8_duplicate_unique_custody():
    store = MemoryKBStore()
    try:
        res_bad = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Char(id="c:a", name="A")),
                    UpsertNodeOp(node=Char(id="c:b", name="B")),
                    UpsertNodeOp(node=Object(id="o:crown", name="Crown", unique=True)),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^h1", src="c:a", rel="holds", dst="o:crown", valid_from_story=1, valid_until_story=5
                        )
                    ),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^h2", src="c:b", rel="holds", dst="o:crown", valid_from_story=3, valid_until_story=7
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert not res_bad.ok
        assert any(d.rule_id == "R8_DUPLICATE_UNIQUE_CUSTODY" for d in res_bad.validation.new_errors)

        # Adjacent handoff [1, 5) -> [5, 7) passes
        res_ok = store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Char(id="c:a", name="A")),
                    UpsertNodeOp(node=Char(id="c:b", name="B")),
                    UpsertNodeOp(node=Object(id="o:crown", name="Crown", unique=True)),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^h1", src="c:a", rel="holds", dst="o:crown", valid_from_story=1, valid_until_story=5
                        )
                    ),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^h2", src="c:b", rel="holds", dst="o:crown", valid_from_story=5, valid_until_story=7
                        )
                    ),
                )
            ),
            _author_ctx(),
        )
        assert res_ok.ok
    finally:
        store.close()


def _diagnostics(*records, history=None, pack="fiction") -> set[tuple[str, str, tuple[str, ...]]]:
    nodes = {r.id: r for r in records if not r.id.startswith("^")}
    snap = ValidationSnapshot(
        branch_id="main",
        frontier="1:1",
        nodes=nodes,
        edges={r.id: r for r in records if isinstance(r, EdgeAssertion)},
        deliveries={r.id: r for r in records if isinstance(r, DeliveryRecord)},
        beliefs={r.id: r for r in records if isinstance(r, BeliefAssertion)},
        historical_status=history or {},
    )
    return {(d.rule_id, d.subject_id, d.witness_ids) for d in validate(snap, pack=pack).diagnostics}


ANN, BOB = Char(id="c:a", name="Ann"), Char(id="c:b", name="Bob")
KEEP = Place(id="p:keep", name="Keep")


def test_r1_new_reference_fields_and_edge_endpoints():
    found = _diagnostics(
        ANN,
        KEEP,
        Thread(id="t:1", summary="q", parent_id="t:gone"),
        Group(id="g:1", name="G", leader_id="p:keep", home_place_id="c:a"),
        Constraint(id="k:1", name="K", statement="s", enforced_by="p:keep"),
        BeliefAssertion(id="^b", holder="c:a", target="p:keep", epistemic_state="suspects",
                        acquisition="assumed", origin_event_id="e:gone"),
        EdgeAssertion(id="^m", src="p:keep", rel="member_of", dst="g:1"),
        Thread(id="t:2", summary="q", status="blocked",
               closed_by=("e:lost", "e:rejected")),
        history={"e:rejected": "rejected"},
    )
    assert {(s, w) for r, s, w in found if r == "R1_DANGLING_REF"} == {
        ("t:1", ("t:gone",)),
        ("g:1", ("p:keep",)),
        ("g:1", ("c:a",)),
        ("k:1", ("p:keep",)),
        ("^b", ("e:gone",)),
        ("^m", ("p:keep",)),
        ("t:2", ("e:lost",)),
    }


def test_r2_thread_parent_cycle():
    assert _diagnostics(
        Thread(id="t:1", summary="q", parent_id="t:2"), Thread(id="t:2", summary="q", parent_id="t:1")
    ) == {("R2_CAUSAL_CYCLE", "t:1", ()), ("R2_CAUSAL_CYCLE", "t:2", ())}


@pytest.mark.parametrize(
    ("belief", "delivery", "leaks"),
    [
        ({}, {}, False),
        ({}, {"channel": "audible_speech", "speech": "Code is 42"}, False),
        ({"modality": "lens", "delivery_id": None}, {}, False),
        ({"epistemic_state": "unaware", "delivery_id": None}, {}, False),
        ({"epistemic_state": "suspects", "delivery_id": None}, {}, True),
        ({"delivery_id": None}, {}, True),
        ({"acquisition": "told_by", "delivery_id": None}, {}, True),
        ({}, {"recipient_id": "c:b"}, True),
        ({}, {"fact_id": "f:other"}, True),
        ({}, {"fact_id": None, "channel": "private_speech", "speech": "hi"}, True),
        ({}, {"channel": "private_speech", "speech": " "}, True),
        ({}, {"channel": "visual_action"}, True),
        ({"valid_from_story": 2}, {"t_story": 3}, True),
        ({"valid_from_story": 3}, {"t_story": 3}, False),
    ],
)
def test_r6_secret_knowledge_needs_a_disclosing_delivery(belief, delivery, leaks):
    b = {"holder": "c:a", "target": "f:s", "epistemic_state": "knows_true", "acquisition": "assumed",
         "delivery_id": "^d", **belief}
    d = {"recipient_id": "c:a", "fact_id": "f:s", "channel": "initial_fact", "summary": "s", **delivery}
    found = _diagnostics(
        ANN, BOB, Fact(id="f:s", text="Code is 42", visibility="secret"), Fact(id="f:other", text="x"),
        BeliefAssertion(id="^b", **b), DeliveryRecord(id="^d", **d),
    )
    assert found == ({("R6_EPISTEMIC_LEAK", "^b", ("c:a", "f:s"))} if leaks else set())


def test_r7_reopenable_branch_survives_reload(tmp_path):
    path = tmp_path / "kb.loro"
    thread = Thread(id="t:1", summary="q", status="refuted",
                    closed_by=("e:proof",))

    def reopenable(store):
        result = validate_raw_maps(store.raw_maps())
        assert result.ok
        return [(d.subject_id, d.witness_ids, d.severity) for d in result.diagnostics
                if d.rule_id == "R7_REOPENABLE_BRANCH"]

    with LoroKBStore(path) as store:
        assert store.commit(WriteOpBatch(ops=(
            UpsertNodeOp(node=Event(id="e:proof", summary="s")), UpsertNodeOp(node=thread))), CommitContext()).ok
        assert reopenable(store) == []
        res = store.commit(
            WriteOpBatch(ops=(SetCanonStatusOp(target_id="e:proof", canon_status="rejected"),)), CommitContext(),
        )
        assert "R7_REOPENABLE_BRANCH" in {d.rule_id for d in res.validation.warnings}
    with LoroKBStore(path) as store:
        assert reopenable(store) == [("t:1", ("e:proof",), "warning")]
        # Drafts elsewhere re-check canon alone; the rejected closer must still resolve there.
        assert store.commit(WriteOpBatch(ops=(
            UpsertNodeOp(node=Fact(id="f:draft", text="x", canon_status="tentative")),)), CommitContext()).ok
        assert store.commit(WriteOpBatch(ops=(UpsertNodeOp(node=Thread(id="t:1", summary="q")),)), CommitContext()).ok
        assert reopenable(store) == []


def _law(**kw):
    return Constraint(**{"id": "k:1", "name": "K", "statement": "s", **kw})


@pytest.mark.parametrize(
    ("law", "props", "breach"),
    [
        ({"cost_or_consequence": "blood"}, {}, True),
        ({"cost_or_consequence": "blood"}, {"detected": True}, True),
        ({"cost_or_consequence": "blood"}, {"cost_paid": True}, False),
        ({}, {}, False),
        ({"cost_or_consequence": "blood", "rigor": "soft"}, {}, False),
        ({"cost_or_consequence": "shame", "layer": "norm"}, {}, False),
        ({"layer": "contract"}, {"cost_paid": True}, True),
        ({"layer": "contract", "canon_status": "tentative"}, {}, False),
    ],
)
def test_f1_event_violating_a_hard_constraint(law, props, breach):
    records = (Event(id="e:1", summary="s"), _law(**law), EdgeAssertion(id="^v", src="e:1", rel="violates", dst="k:1", props=props))
    if law.get("canon_status") == "tentative":
        assert _diagnostics(*records) == {("R1_DANGLING_REF", "^v", ("k:1",))}
        return
    assert _diagnostics(*records) == ({("F1_HARD_CONSTRAINT_BREACH", "e:1", ("^v", "k:1"))} if breach else set())
    assert _diagnostics(*records, pack="core") == set()


def test_f1_forbidden_tags():
    gun = Object(id="o:gun", name="Gun", tags=("gun",))
    bound = EdgeAssertion(id="^bb", src="o:gun", rel="bound_by", dst="k:1")
    exempt = bound.model_copy(update={"props": {"exempt": True}})
    breach = {("F1_HARD_CONSTRAINT_BREACH", "o:gun", ("k:1",))}
    local, project = _law(forbids_tags=("gun",)), _law(forbids_tags=("gun",), layer="contract")
    assert _diagnostics(gun, local) == set()
    assert _diagnostics(gun, local, bound) == breach
    assert _diagnostics(gun, local, exempt) == set()
    assert _diagnostics(gun, project) == breach
    assert _diagnostics(gun, project, exempt) == breach
    assert _diagnostics(gun, project, exempt.model_copy(update={"provenance": "author_stated"})) == set()
    assert _diagnostics(gun.model_copy(update={"canon_status": "hypothetical"}), project) == set()
    assert _diagnostics(Fact(id="f:1", text="x", tags=("gun",), truth_mode="unknowable_by_design"), project) == set()


def test_f2_exclusive_control_conflicts_with_earliest_open_claim():
    def claim(eid, src, start, end, exclusive=True):
        return EdgeAssertion(id=eid, src=src, rel="controls", dst="p:keep", props={"exclusive": exclusive},
                             valid_from_story=start, valid_until_story=end)

    group = Group(id="g:1", name="G")
    assert _diagnostics(ANN, BOB, KEEP, claim("^x1", "c:a", 1, 5), claim("^x2", "c:b", 5, 9)) == set()
    assert _diagnostics(ANN, BOB, KEEP, claim("^x1", "c:a", 1, 5), claim("^x2", "c:b", 2, 9, False)) == set()
    assert _diagnostics(
        ANN, BOB, group, KEEP, claim("^x1", "c:a", None, None), claim("^x2", "c:b", 2, 9), claim("^x3", "g:1", 3, None)
    ) == {
        ("F2_EXCLUSIVE_CONTROL_CONFLICT", "p:keep", ("^x1", "^x2")),
        ("F2_EXCLUSIVE_CONTROL_CONFLICT", "p:keep", ("^x1", "^x3")),
    }


def test_f3_dead_leader_and_dissolved_group():
    death = Event(id="e:1", summary="s", t_story=4, kills=("c:a",))
    led = {("F3_DEAD_LEADER_OR_DISSOLVED_GROUP", "g:1", ("c:a",))}
    for until, expected in ((None, led), (6, led), (5, set())):
        group = Group(id="g:1", name="G", leader_id="c:a", valid_until_story=until)
        assert _diagnostics(ANN, death, group) == expected
    gone = Group(id="g:1", name="G", dissolved=True, valid_from_story=5)
    member = EdgeAssertion(id="^m", src="c:b", rel="member_of", dst="g:1", valid_until_story=5)
    assert _diagnostics(BOB, gone, member) == set()
    assert _diagnostics(BOB, gone, member.model_copy(update={"valid_until_story": 6})) == {
        ("F3_DEAD_LEADER_OR_DISSOLVED_GROUP", "^m", ("g:1",))
    }


def test_f3_group_ending_before_latest_representable_death():
    death = Event(id="e:last", summary="Dies", t_story=2**63 - 1, kills=("c:a",))
    group = Group(id="g:1", name="G", leader_id="c:a", valid_until_story=4)
    assert _diagnostics(ANN, death, group) == set()


def test_r3_skips_page_order_on_dangling_endpoints():
    setup = Event(id="e:s", summary="Setup", t_page=3, canon_status="rejected")
    payoff = Event(id="e:p", summary="Payoff", t_page=2)
    link = EdgeAssertion(id="^f", src=setup.id, rel="foreshadows", dst=payoff.id)
    assert _diagnostics(setup, payoff, link) == {("R1_DANGLING_REF", "^f", ("e:s",))}
