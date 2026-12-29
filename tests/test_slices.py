"""Tests for all 7 bounded slice APIs and hop/limit caps."""

from __future__ import annotations

import pytest

from iceberg import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    BeliefAssertion,
    Char,
    CommitContext,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    MemoryKBStore,
    Object,
    Place,
    QueryContext,
    ReaderAssertion,
    RecordDeliveryOp,
    Thread,
    UpsertNodeOp,
    WriteOpBatch,
    open_setups,
    parse_dsl,
    reader_knows,
    relations,
    sightlines,
    trace_back,
    trace_forward,
    what_knows,
)


def test_all_seven_bounded_slices_and_caps():
    store = MemoryKBStore()
    try:
        assert store.commit(
            WriteOpBatch(
                ops=(
                    UpsertNodeOp(node=Place(id="p:hall", name="Hall")),
                    UpsertNodeOp(node=Place(id="p:garden", name="Garden")),
                    UpsertNodeOp(node=Place(id="p:vault", name="Vault")),
                    UpsertNodeOp(node=Char(id="c:alice", name="Alice")),
                    UpsertNodeOp(node=Char(id="c:bob", name="Bob")),
                    UpsertNodeOp(node=Object(id="o:lantern", name="Lantern", concealed=False)),
                    UpsertNodeOp(node=Object(id="o:dagger", name="Hidden Dagger", concealed=True)),
                    UpsertNodeOp(node=Fact(id="f:secret", text="Vault code is 99", secret=True)),
                    UpsertNodeOp(node=Event(id="e:1", summary="Clue planted", t_story=1, t_page=1)),
                    UpsertNodeOp(node=Event(id="e:2", summary="Escalation", t_story=2, t_page=3)),
                    UpsertNodeOp(node=Event(id="e:3", summary="Payoff", t_story=3, t_page=9)),
                    UpsertNodeOp(
                        node=Thread(
                            id="t:heist",
                            summary="Vault heist",
                            status="open",
                            setup_event_id="e:1",
                            commitment="promised",
                        )
                    ),
                    AssertEdgeOp(edge=EdgeAssertion(id="^loc_a", src="c:alice", rel="located_at", dst="p:hall")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^loc_b", src="c:bob", rel="located_at", dst="p:garden")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^loc_l", src="o:lantern", rel="located_at", dst="p:garden")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^loc_d", src="o:dagger", rel="located_at", dst="p:garden")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^holds_d", src="c:bob", rel="holds", dst="o:dagger")),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^conn_hg", src="p:hall", rel="connected_to", dst="p:garden", props={"door": "open"}
                        )
                    ),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^conn_hv", src="p:hall", rel="connected_to", dst="p:vault", props={"door": "locked"}
                        )
                    ),
                    AssertEdgeOp(edge=EdgeAssertion(id="^sight_hg", src="p:hall", rel="sightline_to", dst="p:garden")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^sight_hv", src="p:hall", rel="sightline_to", dst="p:vault")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^sound_vh", src="p:vault", rel="sound_bleeds_to", dst="p:hall")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^cb21", src="e:2", rel="caused_by", dst="e:1")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^cb32", src="e:3", rel="caused_by", dst="e:2")),
                    AssertEdgeOp(edge=EdgeAssertion(id="^fs13", src="e:1", rel="foreshadows", dst="e:3")),
                    AssertEdgeOp(
                        edge=EdgeAssertion(
                            id="^rel_ab",
                            src="c:alice",
                            rel="relates_to",
                            dst="c:bob",
                            props={"kind": "rival", "trust": -1, "power": 0, "public": True},
                        )
                    ),
                    RecordDeliveryOp(
                        delivery=DeliveryRecord(
                            id="^d1",
                            recipient_id="c:alice",
                            event_id="e:1",
                            channel="visual_action",
                            summary="Saw footprints",
                            t_story=1,
                            seq=1,
                        )
                    ),
                    AssertBeliefOp(
                        belief=BeliefAssertion(
                            id="^b1",
                            holder="c:alice",
                            target="e:1",
                            epistemic_state="knows_true",
                            acquisition="observed",
                            source_event="e:1",
                            delivery_id="^d1",
                        )
                    ),
                    AssertReaderKnowledgeOp(
                        assertion=ReaderAssertion(id="^r1", target="e:1", revealed_at_page=1)
                    ),
                    AssertReaderKnowledgeOp(
                        assertion=ReaderAssertion(id="^r2", target="e:3", revealed_at_page=9)
                    ),
                )
            ),
            CommitContext(max_provenance="author_stated"),
        ).ok

        # 1. what_knows: Alice sees Bob & Lantern in Garden via open door, NEVER Bob's concealed dagger or secret fact
        wk = what_knows(store, "c:alice")
        assert "c:bob" in wk.nodes
        assert "o:lantern" in wk.nodes
        assert "o:dagger" not in wk.nodes
        assert "f:secret" not in wk.nodes
        assert "^d1" in wk.deliveries
        assert "^b1" in wk.beliefs
        assert parse_dsl(wk.to_dsl()).nodes["c:alice"].name == "Alice"

        # 2. sightlines: open door to garden passes; locked door to vault blocks sightline
        sl = sightlines(store, "p:hall", max_hops=2)
        assert "^sight_hg" in sl.edges
        assert "^sight_hv" not in sl.edges
        assert "p:garden" in sl.nodes

        # 3. open_setups at page 5: t:heist open and ^fs13 unresolved (e:3 is at page 9)
        oset = open_setups(store, QueryContext(as_of_page=5))
        assert "t:heist" in oset.nodes
        assert "^fs13" in oset.edges

        # 4. reader_knows respects as_of_page
        rk = reader_knows(store, QueryContext(as_of_page=5))
        assert "^r1" in rk.reader_assertions
        assert "^r2" not in rk.reader_assertions

        # 5. trace_back from e:3 reaches e:2 and e:1
        tb = trace_back(store, "e:3", max_hops=4)
        assert {"e:1", "e:2", "e:3"} <= set(tb.nodes)

        # 6. trace_forward from e:1 reaches e:2, e:3, ^d1, ^b1, ^r1, t:heist
        tf = trace_forward(store, "e:1", max_hops=4)
        assert {"e:1", "e:2", "e:3", "t:heist"} <= set(tf.nodes)
        assert "^b1" in tf.beliefs

        # 7. relations filtered by kind
        rels = relations(store, "c:alice", kind="rival")
        assert "^rel_ab" in rels.edges
        assert "c:bob" in rels.nodes

        # Hard cap enforcement: max_hops > 4 raises ValueError
        with pytest.raises(ValueError, match="max_hops"):
            trace_back(store, "e:3", max_hops=5)
        with pytest.raises(ValueError, match="max_hops"):
            sightlines(store, "p:hall", max_hops=5)
    finally:
        store.close()
