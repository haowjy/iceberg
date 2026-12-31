"""What the author, one character and a reader may each see of the same story."""

from __future__ import annotations

import pytest

from iceberg import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    BeliefAssertion,
    Char,
    CommitContext,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    FormalRuleSpec,
    Group,
    MemoryKBStore,
    Object,
    Place,
    ProjectionKey,
    ReaderAssertion,
    RecordDeliveryOp,
    SetFormalSpecOp,
    SourceSpan,
    Thread,
    UpsertNodeOp,
    WriteOpBatch,
    build_world_packet,
    project_snapshot,
)

SPEC = FormalRuleSpec(
    template_id="t",
    template_version="1",
    slot_bindings={},
    confirmed_dep_hashes={},
    confirmed_rule_sha256="x",
    plain_english_gloss="HIDDEN gloss",
    state="proposed",
    proposed_by="author",
)

# Text no restricted view may contain starts with HIDDEN.
NODES = (
    Char(id="c:ann", name="Ann", wants=("Ann's want",), motive="Ann's motive"),
    Char(id="c:bob", name="Bob", wants=("HIDDEN want",), motive="HIDDEN", wound="HIDDEN", blind_spots=("HIDDEN",)),
    Char(id="c:cat", name="Cat"),
    Place(id="p:hall", name="Hall", meta={"note": "HIDDEN meta"}),
    Place(id="p:lair", name="HIDDEN Secret Lair"),
    Group(id="g:guild", name="Guild", public_face="traders", impulse="HIDDEN impulse", leader_id="c:bob"),
    Group(id="g:cult", name="HIDDEN Cult"),
    Object(id="o:lamp", name="Lamp"),
    Object(id="o:knife", name="HIDDEN knife", concealed=True),
    Object(id="o:letter", name="Letter", concealed=True),
    Fact(id="f:known", text="Ann knows this", visibility="secret", role="red_herring",
         spans=(SourceSpan(doc_id="d", start=0, end=4, quote="HIDDEN span"),)),
    Fact(id="f:shown", text="The reader knows this", visibility="secret"),
    Fact(id="f:late", text="HIDDEN late reveal", visibility="secret", observable_sign="Bob smells of oil"),
    Fact(id="f:withheld", text="HIDDEN withheld", visibility="secret"),
    Thread(id="t:open", summary="Who did it?", setup_event_id="e:meet", payoff_event_id="e:end",
           status="resolved", closure_note="HIDDEN closure note", projected_outcome="HIDDEN outcome"),
    Thread(id="t:secret", summary="HIDDEN thread", visibility="secret", visible_sign="The lamp flickers"),
    Constraint(id="k:law", name="Law", statement="No blades indoors."),
    Event(id="e:meet", summary="They meet", t_page=2, t_story=2, location_id="p:hall", actors=("c:ann", "c:bob")),
    Event(id="e:solo", summary="Bob schemes", t_page=3, t_story=3, actors=("c:bob",)),
    Event(id="e:end", summary="HIDDEN ending", t_page=30, t_story=30, actors=("c:bob",)),
    Event(id="e:draft", summary="HIDDEN unplaced", actors=("c:bob",)),
)


def _edge(eid, src, rel, dst, page=None, **props):
    return AssertEdgeOp(edge=EdgeAssertion(id=eid, src=src, rel=rel, dst=dst, props=props, valid_from_page=page))


def _belief(bid, holder, target, state="knows_true", **kw):
    return AssertBeliefOp(
        belief=BeliefAssertion(id=bid, holder=holder, target=target, epistemic_state=state, **{"acquisition": "assumed", **kw})
    )


def _shown(rid, target, page=None, exposure="prominent"):
    return AssertReaderKnowledgeOp(
        assertion=ReaderAssertion(id=rid, target=target, revealed_at_page=page, exposure=exposure)
    )


@pytest.fixture(scope="module")
def store():
    with MemoryKBStore() as st:
        res = st.commit(
            WriteOpBatch(
                ops=(
                    *(UpsertNodeOp(node=n) for n in NODES),
                    _edge("^at_ann", "c:ann", "located_at", "p:hall"),
                    _edge("^lamp", "o:lamp", "located_at", "p:hall"),
                    _edge("^knife", "c:bob", "holds", "o:knife"),
                    _edge("^letter", "c:ann", "holds", "o:letter"),
                    _edge("^guild", "c:ann", "member_of", "g:guild"),
                    _edge("^cult", "c:bob", "member_of", "g:cult", covert=True),
                    _edge("^cult_law", "g:cult", "bound_by", "k:law"),
                    _edge("^ann_law", "c:ann", "bound_by", "k:law"),
                    _edge("^meet_law", "e:meet", "violates", "k:law", page=2, cost_paid=True),
                    _edge("^love", "c:bob", "relates_to", "c:cat", public=False, frame="HIDDEN love"),
                    _edge("^mine", "c:ann", "relates_to", "c:bob", public=False),
                    _edge("^about_late", "f:late", "about", "c:bob"),
                    RecordDeliveryOp(delivery=DeliveryRecord(
                        id="^told", recipient_id="c:ann", fact_id="f:known", channel="initial_fact", summary="told")),
                    # Told, but Ann holds no belief about it: a delivery alone unlocks nothing.
                    RecordDeliveryOp(delivery=DeliveryRecord(
                        id="^heard", recipient_id="c:ann", fact_id="f:late", channel="private_speech",
                        speech="HIDDEN", summary="HIDDEN")),
                    _belief("^b_known", "c:ann", "f:known", delivery_id="^told"),
                    _belief("^b_guess", "c:ann", "f:withheld", "suspects"),
                    _belief("^b_lens_secret", "c:ann", "f:shown", modality="lens"),
                    _belief("^b_lens", "c:ann", "c:bob", modality="lens", value="Bob is safe"),
                    _belief("^b_bob", "c:bob", "c:ann", modality="lens", value="HIDDEN lens"),
                    _shown("^r_shown", "f:shown", 3),
                    _shown("^r_late", "f:late", 20),
                    _shown("^r_withheld", "f:withheld", exposure="withheld"),
                    _shown("^r_lair", "p:lair", 25),
                )
            ),
            CommitContext(allow_formal_spec_write=True),
        )
        assert res.ok, res.diagnostics
        res2 = st.commit(
            WriteOpBatch(ops=(SetFormalSpecOp(target_id="k:law", formal_spec=SPEC),)),
            CommitContext(allow_formal_spec_write=True),
        )
        assert res2.ok, res2.diagnostics
        yield st


def _project(store, mode, **kw):
    frontier = kw.pop("frontier", store.head_frontier())
    return project_snapshot(store, ProjectionKey(branch_id="main", frontier=frontier, projection_mode=mode, **kw))


def test_author_sees_everything(store):
    snap = _project(store, "author")
    assert snap == store.snapshot()
    assert snap.nodes["k:law"].formal_spec == SPEC


def test_pov_sees_only_their_own_side(store):
    snap = _project(store, "pov", pov_char_id="c:ann")
    assert set(snap.nodes) == {
        "c:ann", "c:bob", "p:hall", "g:guild", "o:lamp", "o:letter", "f:known", "t:open", "k:law", "e:meet",
    }
    assert set(snap.edges) == {"^at_ann", "^lamp", "^letter", "^guild", "^ann_law", "^meet_law", "^mine"}
    assert set(snap.beliefs) == {"^b_known", "^b_lens"}
    assert set(snap.deliveries) == {"^told"}
    assert not snap.reader_assertions
    assert "HIDDEN" not in snap.model_dump_json()
    assert snap.nodes["c:ann"].motive == "Ann's motive"
    assert snap.nodes["k:law"].formal_spec is None
    assert snap.nodes["g:guild"].leader_id is None
    assert snap.nodes["f:known"].role is None


def test_reader_sees_only_what_the_pages_showed(store):
    snap = _project(store, "reader", as_of_syuzhet_page=10)
    assert set(snap.nodes) == {
        "c:ann", "c:bob", "p:hall", "f:shown", "t:open", "k:law", "e:meet", "e:solo",
    }
    assert set(snap.reader_assertions) == {"^r_shown"}
    assert not snap.beliefs and not snap.deliveries
    assert "HIDDEN" not in snap.model_dump_json()
    assert snap.nodes["c:ann"].motive == "" and snap.nodes["k:law"].formal_spec is None
    # The payoff is on page 30, so this thread still looks open.
    thread = snap.nodes["t:open"]
    assert (thread.status, thread.closed_by, thread.closure_note, thread.payoff_event_id) == ("open", (), "", None)


def test_reader_cutoffs_intersect(store):
    snap = _project(store, "reader", as_of_syuzhet_page=30, as_of_fabula_story=2)
    assert {n for n in snap.nodes if n.startswith("e:")} == {"e:meet"}
    late = _project(store, "reader", as_of_syuzhet_page=30)
    assert {"e:end", "f:late", "p:lair"} <= set(late.nodes)
    assert late.nodes["t:open"].status == "resolved"
    assert late.nodes["t:open"].closure_note == ""
    assert "f:withheld" not in late.nodes and "e:draft" not in late.nodes


def test_unknown_pov_is_indistinguishable_from_hidden(store):
    for char_id in ("c:nobody", "p:lair"):
        with pytest.raises(LookupError, match="NOT_FOUND_OR_HIDDEN"):
            _project(store, "pov", pov_char_id=char_id)


def test_pov_packet_says_nothing_of_what_it_hides(store):
    packet = build_world_packet(store, "p:hall", ["c:ann", "c:bob"], pov_char_id="c:ann")
    assert not packet.traces
    dumped = packet.model_dump_json() + packet.render()
    assert "HIDDEN" not in dumped and "f:late" not in dumped and "[SECRET]" not in dumped
    assert "Bob smells of oil" not in dumped


def test_author_packet_tags_secrets_and_ranks_the_scene_first(store):
    packet = build_world_packet(store, "p:hall", ["c:ann"], limit=3)
    assert [i.record.id for i in packet.items] == ["c:ann", "p:hall", "^at_ann"]
    assert packet.truncated and not packet.traces
    packet = build_world_packet(store, "p:hall", ["c:ann", "c:bob"])
    secret = {i.record.id for i in packet.items if i.secret}
    assert {"f:late", "^mine"} <= secret
    assert "[SECRET] :: f:late" in packet.render()


def test_lenses_and_other_peoples_deliveries_do_not_grant_access():
    with MemoryKBStore() as st:
        res = st.commit(WriteOpBatch(ops=(
            UpsertNodeOp(node=Char(id="c:a", name="Ann")),
            UpsertNodeOp(node=Char(id="c:b", name="Bob")),
            UpsertNodeOp(node=Group(id="g:x", name="Cult")),
            UpsertNodeOp(node=Event(id="e:x", summary="HIDDEN")),
            _belief("^lens", "c:a", "e:x", modality="lens", acquisition="observed"),
            _edge("^m", "c:b", "member_of", "g:x", covert=True),
            RecordDeliveryOp(delivery=DeliveryRecord(
                id="^d", recipient_id="c:b", channel="visual_action", summary="Bob saw it")),
            _belief("^assumed", "c:a", "^m", delivery_id="^d"),
            _edge("^friends", "c:a", "relates_to", "c:b", public=True),
        )), CommitContext())
        assert res.ok, res.diagnostics
        ann = _project(st, "pov", pov_char_id="c:a")
        assert set(ann.nodes) == {"c:a", "c:b"}
        assert set(ann.edges) == {"^friends"}
        assert "^m" in _project(st, "pov", pov_char_id="c:b").edges


def test_disclosed_membership_and_concealed_object_enter_pov_closure():
    with MemoryKBStore() as st:
        res = st.commit(WriteOpBatch(ops=(
            UpsertNodeOp(node=Char(id="c:a", name="Ann")),
            UpsertNodeOp(node=Char(id="c:b", name="Bob")),
            UpsertNodeOp(node=Group(id="g:x", name="Cult")),
            UpsertNodeOp(node=Object(id="o:x", name="Key", concealed=True)),
            _edge("^m", "c:b", "member_of", "g:x", covert=True),
            RecordDeliveryOp(delivery=DeliveryRecord(
                id="^d", recipient_id="c:a", channel="visual_action", summary="Ann saw it")),
            _belief("^observed", "c:a", "^m", acquisition="observed", delivery_id="^d"),
            _belief("^key", "c:a", "o:x", acquisition="observed", delivery_id="^d"),
        )), CommitContext())
        assert res.ok, res.diagnostics
        ann = _project(st, "pov", pov_char_id="c:a")
        assert set(ann.nodes) == {"c:a", "c:b", "g:x", "o:x"}
        assert "^m" in ann.edges


def test_hidden_reader_edge_cannot_introduce_its_endpoints():
    with MemoryKBStore() as st:
        res = st.commit(WriteOpBatch(ops=(
            UpsertNodeOp(node=Char(id="c:a", name="Ann")),
            UpsertNodeOp(node=Char(id="c:b", name="Bob")),
            _edge("^private", "c:a", "relates_to", "c:b", public=False),
            _shown("^withheld", "^private", exposure="withheld"),
            _shown("^late", "^private", 5),
        )), CommitContext())
        assert res.ok, res.diagnostics
        reader = _project(st, "reader", as_of_syuzhet_page=1)
        assert not reader.nodes and not reader.edges and not reader.reader_assertions


def test_revealed_covert_violates_and_private_relates_to_are_preserved():
    with MemoryKBStore() as st:
        res = st.commit(WriteOpBatch(ops=(
            UpsertNodeOp(node=Char(id="c:a", name="Ann")),
            UpsertNodeOp(node=Char(id="c:b", name="Bob")),
            UpsertNodeOp(node=Char(id="c:c", name="Cat")),
            UpsertNodeOp(node=Constraint(id="k:oath", name="Oath", statement="No betrayal.")),
            _edge("^v1", "c:b", "violates", "k:oath", public=False),
            _edge("^rel1", "c:b", "relates_to", "c:c", public=False),
            _shown("^r_v1", "^v1", 1),
            _shown("^r_rel1", "^rel1", 2),
            RecordDeliveryOp(delivery=DeliveryRecord(
                id="^d1", recipient_id="c:a", channel="visual_action", summary="Ann witnessed both")),
            _belief("^b_v1", "c:a", "^v1", acquisition="observed", delivery_id="^d1"),
            _belief("^b_rel1", "c:a", "^rel1", acquisition="observed", delivery_id="^d1"),
        )), CommitContext())
        assert res.ok, res.diagnostics

        # Reader at page 1 sees revealed covert violates (^v1), not page-2 ^rel1.
        r1 = _project(st, "reader", as_of_syuzhet_page=1)
        assert set(r1.edges) == {"^v1"}
        assert set(r1.reader_assertions) == {"^r_v1"}
        assert {"c:b", "k:oath"} <= set(r1.nodes)
        assert "c:c" not in r1.nodes

        # Reader at page 2 sees both explicitly revealed covert edges.
        r2 = _project(st, "reader", as_of_syuzhet_page=2)
        assert set(r2.edges) == {"^v1", "^rel1"}
        assert {"c:b", "c:c", "k:oath"} <= set(r2.nodes)

        # POV with observed delivery sees both disclosed covert edges and their endpoints.
        ann = _project(st, "pov", pov_char_id="c:a")
        assert {"^v1", "^rel1"} <= set(ann.edges)
        assert {"c:a", "c:b", "c:c", "k:oath"} <= set(ann.nodes)


def test_restricted_projections_clear_description_and_tags_across_all_8_node_kinds():
    """Sentinel check across all 8 node kinds: tags cleared everywhere; description kept only on Place/Object/Constraint."""
    with MemoryKBStore() as st:
        res = st.commit(WriteOpBatch(ops=(
            UpsertNodeOp(node=Char(
                id="c:ann", name="Ann", description="SENTINEL_CHAR_OWN", tags=("SENTINEL_TAG_OWN",),
            )),
            UpsertNodeOp(node=Char(
                id="c:bob", name="Bob", description="SENTINEL_CHAR_OTHER", tags=("SENTINEL_TAG_OTHER",),
            )),
            UpsertNodeOp(node=Place(
                id="p:hall", name="Hall", description="PUBLIC_PLACE_DESC", tags=("SENTINEL_TAG_PLACE",),
            )),
            UpsertNodeOp(node=Object(
                id="o:lamp", name="Lamp", description="PUBLIC_OBJECT_DESC", tags=("SENTINEL_TAG_OBJ",),
            )),
            UpsertNodeOp(node=Group(
                id="g:guild", name="Guild", description="SENTINEL_GROUP", tags=("SENTINEL_TAG_GROUP",),
            )),
            UpsertNodeOp(node=Fact(
                id="f:clue", text="Clue text", visibility="common", description="SENTINEL_FACT", tags=("SENTINEL_TAG_FACT",),
            )),
            UpsertNodeOp(node=Event(
                id="e:meet", summary="Meet", t_page=1, t_story=1, location_id="p:hall",
                actors=("c:ann", "c:bob"), description="SENTINEL_EVENT", tags=("SENTINEL_TAG_EVENT",),
            )),
            UpsertNodeOp(node=Thread(
                id="t:arc", summary="Arc", setup_event_id="e:meet",
                description="SENTINEL_THREAD", tags=("SENTINEL_TAG_THREAD",),
            )),
            UpsertNodeOp(node=Constraint(
                id="k:law", name="Law", statement="No blades.",
                description="PUBLIC_CONSTRAINT_DESC", tags=("SENTINEL_TAG_CONSTRAINT",),
            )),
            _edge("^e1", "c:ann", "located_at", "p:hall"),
            _edge("^e2", "o:lamp", "located_at", "p:hall"),
            _edge("^e3", "c:ann", "member_of", "g:guild"),
            _edge("^e4", "c:ann", "bound_by", "k:law"),
            _shown("^r1", "o:lamp", 1),
            _shown("^r2", "g:guild", 1),
            _shown("^r3", "f:clue", 1),
            _shown("^r4", "k:law", 1),
        )), CommitContext())
        assert res.ok, res.diagnostics

        for snap in (
            _project(st, "pov", pov_char_id="c:ann"),
            _project(st, "reader", as_of_syuzhet_page=1),
        ):
            assert len(snap.nodes) == 9
            dumped = snap.model_dump_json()
            assert "SENTINEL" not in dumped
            for nid, node in snap.nodes.items():
                assert node.tags == (), f"{nid} leaked tags: {node.tags}"
            assert snap.nodes["p:hall"].description == "PUBLIC_PLACE_DESC"
            assert snap.nodes["o:lamp"].description == "PUBLIC_OBJECT_DESC"
            assert snap.nodes["k:law"].description == "PUBLIC_CONSTRAINT_DESC"
            for nid in ("c:ann", "c:bob", "g:guild", "f:clue", "e:meet", "t:arc"):
                assert snap.nodes[nid].description == "", f"{nid} leaked description"


def test_empty_frontier_is_not_coerced_to_current_head(tmp_path):
    from iceberg.store import LoroKBStore

    with LoroKBStore(tmp_path / "empty_frontier.loro") as st:
        res = st.commit(WriteOpBatch(ops=(UpsertNodeOp(node=Char(id="c:ann", name="Ann")),)), CommitContext())
        assert res.ok
        empty_snap = project_snapshot(st, ProjectionKey(branch_id="main", frontier="", projection_mode="author"))
        assert empty_snap.frontier == ""
        assert empty_snap.nodes == {}
        head_snap = project_snapshot(
            st, ProjectionKey(branch_id="main", frontier=st.head_frontier("main"), projection_mode="author")
        )
        assert "c:ann" in head_snap.nodes


def test_projection_cannot_pin_a_frontier_that_does_not_exist():
    with MemoryKBStore() as st:
        with pytest.raises(ValueError, match="Unknown frontier"):
            _project(st, "author", frontier="0:999")
