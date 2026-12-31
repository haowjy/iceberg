"""View endpoints: what they say about a story, and that hidden records never change a byte of it."""

from __future__ import annotations

import json

import pytest

from iceberg import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    BeliefAssertion,
    Char,
    CommitContext,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    MemoryKBStore,
    Object,
    Place,
    ProjectionKey,
    ReaderAssertion,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SetFormalSpecOp,
    SignalAssertion,
    SourceSpan,
    Thread,
    TransactionValidationResult,
    UpsertNodeOp,
    WriteOpBatch,
    project_snapshot,
)
from iceberg import validator as validator_module
from iceberg.clusters import ClusterError, ViewQuery, get_spans
from iceberg.formal.runner import build_confirmed_formal_spec, verify
from iceberg.formal.schema import ScenarioSpec
from iceberg.viz_api import (
    diff_projections,
    get_dynamics_curves,
    get_epistemic_matrix,
    get_timeline_projection,
    get_verification_report,
    trace_bridge,
)

TRUSTED = CommitContext(max_provenance="author_stated", allow_trust_override=True, allow_formal_spec_write=True)


def _node(node):
    return UpsertNodeOp(node=node)


def _edge(eid, src, rel, dst, **props):
    return AssertEdgeOp(edge=EdgeAssertion(id=eid, src=src, rel=rel, dst=dst, props=props, valid_from_page=1))


def _shown(rid, target, page=None, exposure="prominent", **kw):
    return AssertReaderKnowledgeOp(
        assertion=ReaderAssertion(id=rid, target=target, revealed_at_page=page, exposure=exposure, **kw)
    )


def _belief(bid, holder, target, state, **kw):
    return AssertBeliefOp(belief=BeliefAssertion(
        id=bid, holder=holder, target=target, epistemic_state=state, **{"acquisition": "assumed", **kw}))


def _signal(sid, concept, value, **kw):
    return AssertSignalOp(signal=SignalAssertion(id=sid, concept=concept, value=value, **kw))


def _commit(store, *ops):
    res = store.commit(WriteOpBatch(ops=ops), TRUSTED)
    assert res.ok, res.diagnostics
    return res


def _view(frontier="0:1", conflicts_only=False, branch_id="main", **kw):
    key = ProjectionKey(**{"branch_id": branch_id, "frontier": frontier, "projection_mode": "author", **kw})
    return ViewQuery(projection=key, conflicts_only=conflicts_only)


BASE = (
    _node(Char(id="c:ann", name="Ann")),
    _node(Char(id="c:bob", name="Bob")),
    _node(Char(id="c:cat", name="Cat")),
    _node(Place(id="p:hall", name="Hall")),
    _node(Place(id="p:port", name="Port")),
    _node(Group(id="g:watch", name="Watch")),
    _node(Object(id="o:lamp", name="Lamp")),
    _node(Fact(id="f:oil", text="The lamp burns oil", spans=(SourceSpan(doc_id="ch1", start=0, end=4, quote="lamp"),))),
    _node(Fact(id="f:tide", text="The tide is out", visibility="common")),
    _node(Thread(id="t:who", summary="Who did it?", setup_event_id="e:meet")),
    _node(Event(id="e:meet", summary="They meet", t_page=2, t_story=6, location_id="p:hall", actors=("c:ann", "c:bob"))),
    _node(Event(id="e:past", summary="Years before", t_page=3, t_story=1, location_id="p:port", actors=("c:ann",))),
    _node(Event(id="e:trip", summary="They sail", t_page=4, t_story=8, location_id="p:port", actors=("c:ann", "c:cat"))),
    _edge("^at_ann", "c:ann", "located_at", "p:hall"),
    _edge("^at_bob", "c:bob", "located_at", "p:hall"),
    _edge("^at_cat", "c:cat", "located_at", "p:port"),
    _edge("^lamp", "o:lamp", "located_at", "p:hall"),
    _edge("^road", "p:hall", "connected_to", "p:port", door="open"),
    _edge("^oil", "f:oil", "about", "o:lamp"),
    _edge("^tide", "f:tide", "about", "p:port"),
    _edge("^watch", "c:cat", "member_of", "g:watch"),
    _edge("^sets_up", "e:meet", "foreshadows", "e:trip"),
    _belief("^b_oil", "c:ann", "f:oil", "knows_true", valid_from_page=1),
    _belief("^b_tide", "c:ann", "f:tide", "unaware", valid_from_page=1),
    _shown("^r_oil", "f:oil", 3),
    _shown("^r_tide", "f:tide", 4, "buried"),
    _shown("^r_road", "^road", 2),
    _shown("^r_lamp", "o:lamp", 3),
    _signal("^sig_tension", "tension", 0.4, t_page=2, t_story=6, note="Meeting opens"),
    _signal("^sig_fortune", "fortune", 0.7, target="c:ann", t_page=3, t_story=1, note="Ann gains footing"),
)

HIDDEN = {
    "secret_fact": (
        _node(Fact(id="f:killer", text="UNSEEN killer", visibility="secret", observable_sign="UNSEEN smell")),
        _edge("^killer", "f:killer", "about", "o:lamp"),
        _edge("^killer_port", "f:killer", "about", "p:port"),
        _shown("^r_killer", "f:killer", 40),
        _belief("^guess", "c:ann", "f:killer", "suspects", valid_from_page=1),
        RecordDeliveryOp(delivery=DeliveryRecord(
            id="^told", recipient_id="c:ann", fact_id="f:killer", channel="private_speech", speech="UNSEEN",
            summary="UNSEEN", valid_from_page=1)),
    ),
    "secret_thread": (
        _node(Thread(id="t:a_plot", summary="UNSEEN plot", visibility="secret", parent_id="t:who", setup_event_id="e:meet",
                     payoff_event_id="e:trip")),
        _edge("^plot", "t:a_plot", "depends_on", "e:past"),
    ),
    "covert_and_private_ties": (
        _node(Group(id="g:cult", name="UNSEEN Cult", home_place_id="p:hall")),
        _edge("^spy", "c:bob", "member_of", "g:watch", covert=True),
        _edge("^affair", "c:bob", "relates_to", "c:cat", public=False, frame="UNSEEN affair"),
    ),
    "concealed_object": (
        _node(Object(id="o:knife", name="UNSEEN knife", concealed=True)),
        _edge("^knife", "c:bob", "holds", "o:knife"),
        _edge("^knife_at", "o:knife", "located_at", "p:port"),
        _edge("^oil_knife", "f:oil", "about", "o:knife"),
    ),
    "unseen_events": (
        _node(Event(id="e:draft", summary="UNSEEN draft", location_id="p:hall", actors=("c:bob",))),
        # Were it counted, this would become the main line's start and turn e:meet into a flashback.
        _node(Event(id="e:late", summary="UNSEEN future", t_page=50, t_story=7, location_id="p:port", actors=("c:bob",))),
        _edge("^late", "e:late", "payoff_for", "e:meet"),
        _shown("^r_withheld", "f:oil", exposure="withheld"),
        _shown("^r_later", "f:oil", 45, "flagged"),
    ),
    "unreferenced_place": (_node(Place(id="p:lair", name="UNSEEN Lair", parent_place_id="p:hall")),),
    "hidden_signals": (
        _node(Char(id="c:ghost", name="UNSEEN Ghost")),
        _signal("^sig_secret", "tension", 0.99, target="c:ann", t_page=2, secret=True, note="UNSEEN secret"),
        _signal("^sig_secret_global", "dread", 0.9, t_page=2, secret=True, note="UNSEEN dread"),
        _signal("^sig_future", "tension", 0.95, target="c:ann", t_page=40, note="UNSEEN future"),
        _signal("^sig_undated", "tension", 0.5, t_story=6, note="UNSEEN undated"),
        _signal("^sig_ghost", "fortune", -0.8, target="c:ghost", t_page=2, note="UNSEEN ghost"),
    ),
}
# These leak only across the two audiences: a reader's view has no beliefs, Bob's or Ann's, and
# Ann's has no trace of what the reader was told.
OTHER_AUDIENCE = {
    "pov": (_node(Fact(id="f:irony", text="UNSEEN irony", visibility="secret")), _shown("^r_irony", "f:irony", 3),
            _shown("^r_oil2", "f:oil", 5, "flagged"), _belief("^b_bob", "c:bob", "f:oil", "misremembers")),
    "reader": (_belief("^b_bob", "c:bob", "f:oil", "misremembers"), _belief("^b_cat", "c:cat", "f:tide", "suspects")),
}
CASES = (*HIDDEN, "all_classes", "other_audience")
RESTRICTED = {
    "pov": {"projection_mode": "pov", "pov_char_id": "c:ann", "as_of_syuzhet_page": 10},
    "reader": {"projection_mode": "reader", "as_of_syuzhet_page": 10},
}
HIDDEN_IDS = ("f:killer", "t:a_plot", "g:cult", "o:knife", "e:draft", "e:late", "p:lair")


def _story(*extra):
    store = MemoryKBStore()
    _commit(store, *BASE, *extra)
    # The second commit gives `diff_projections` something to compare.
    _commit(store, _node(Object(id="o:lamp", name="Brass lamp")), _node(Place(id="p:hall", name="Great hall")))
    return store


@pytest.fixture(scope="module")
def stores():
    everything = [op for ops in HIDDEN.values() for op in ops]
    opened = {
        "public": _story(), "all_classes": _story(*everything),
        **{name: _story(*ops) for name, ops in HIDDEN.items()},
        **{f"other_audience_{mode}": _story(*ops) for mode, ops in OTHER_AUDIENCE.items()},
    }
    yield opened
    for store in opened.values():
        store.close()


def _respond(call, *args, **kw):
    try:
        return call(*args, **kw).model_dump_json()
    except ClusterError as exc:
        return json.dumps(exc.to_dict())


def _pages(call, *args, size="limit", **kw):
    out, cursor = [], None
    while True:
        out.append(_respond(call, *args, **{size: 1}, cursor=cursor, **kw))
        cursor = json.loads(out[-1]).get("next_cursor")
        if cursor is None:
            return out


def _report(store, query):
    spec = ScenarioSpec(scenario_id="s", projection=query.projection, horizon=2, check_kind="reachability",
                        allowed_action_schemas=("core4.move",), goal_or_violation_id="located_at(c:ann)=p:port")
    return verify(store, spec)


def _transcript(store, query):
    """All five endpoints, whole and paged, with probes for IDs that are hidden or missing."""
    log = {
        "timeline": _respond(get_timeline_projection, store, query),
        "timeline_paged": _pages(get_timeline_projection, store, query),
    }
    for group_by in ("thread", "reveal_page"):
        log["matrix", group_by] = _respond(get_epistemic_matrix, store, query, group_by=group_by)
        log["matrix_paged", group_by] = _pages(get_epistemic_matrix, store, query, group_by=group_by, size="row_limit")
    places = ("place:p:hall", "place:p:port", "place:__unassigned__")
    for cid in (*places, "group:g:watch", "arc:t:who", *(f"{lens}:{x}" for lens in ("place", "arc", "group")
                                                        for x in ("x:missing", *HIDDEN_IDS))):
        log["matrix_in", cid] = _respond(get_epistemic_matrix, store, query, cid)
        log["bridge", cid] = _respond(trace_bridge, store, query, "place:p:hall", cid)
        log["bridge_back", cid] = _respond(trace_bridge, store, query, cid, "place:p:port")
    log["bridge_paged"] = _pages(trace_bridge, store, query, "place:p:hall", "place:p:port")
    log["bridge_group"] = _respond(trace_bridge, store, query, "group:g:watch", "group:g:cult", "group")
    later = query.projection.model_copy(update={"frontier": "0:2"})
    log["diff"] = _respond(diff_projections, store, query.projection, later)
    log["diff_paged"] = _pages(diff_projections, store, later, query.projection)
    report = _report(store, query)
    found = json.loads(_respond(get_verification_report, {report.run_id: report}, query, report.run_id))
    found["report"] |= {"run_id": "", "elapsed_ms": 0}
    log["report"] = json.dumps(found)
    log["report_missing"] = _respond(get_verification_report, {report.run_id: report}, query, "formal-none")
    log["dynamics"] = _respond(get_dynamics_curves, store, query)
    log["dynamics_paged"] = _pages(get_dynamics_curves, store, query)
    log["dynamics_tension"] = _respond(get_dynamics_curves, store, query, concept="tension")
    log["dynamics_dread"] = _respond(get_dynamics_curves, store, query, concept="dread")
    log["dynamics_ann"] = _respond(get_dynamics_curves, store, query, target_id="c:ann")
    log["dynamics_ghost"] = _respond(get_dynamics_curves, store, query, target_id="c:ghost")
    return log


@pytest.mark.parametrize("conflicts_only", (False, True))
@pytest.mark.parametrize("mode", RESTRICTED)
@pytest.mark.parametrize("case", CASES)
def test_hidden_records_change_nothing(stores, case, mode, conflicts_only):
    query = _view(conflicts_only=conflicts_only, **RESTRICTED[mode])
    hiding = stores[f"{case}_{mode}" if case == "other_audience" else case]
    assert _transcript(hiding, query) == (public := _transcript(stores["public"], query))
    assert "UNSEEN" not in json.dumps(list(public.values()))
    author = _view().projection
    assert project_snapshot(hiding, author) != project_snapshot(stores["public"], author)


@pytest.mark.parametrize("case", HIDDEN)
def test_every_hidden_class_would_show_up_if_it_leaked(stores, case):
    assert _transcript(stores[case], _view()) != _transcript(stores["public"], _view())


def test_restricted_views_have_something_to_leak_into(stores):
    for kw in RESTRICTED.values():
        query, store = _view(**kw), stores["all_classes"]
        assert get_timeline_projection(store, query).events
        assert get_epistemic_matrix(store, query).rows
        assert trace_bridge(store, query, "place:p:hall", "place:p:port").paths
        assert diff_projections(store, query.projection, _view("0:2", **kw).projection).changed_ids == ("o:lamp", "p:hall")
        assert _report(store, query).status == "PASS"
    assert get_dynamics_curves(stores["all_classes"], _view(**RESTRICTED["reader"])).series


@pytest.mark.parametrize("mode", RESTRICTED)
def test_cursors_work_only_for_the_request_that_issued_them(stores, mode):
    query, store = _view(**RESTRICTED[mode]), stores["all_classes"]
    key, later = query.projection, _view("0:2", **RESTRICTED[mode]).projection
    requests = {
        "timeline": lambda q, c: get_timeline_projection(store, q, 1, c),
        "matrix": lambda q, c: get_epistemic_matrix(store, q, row_limit=1, cursor=c),
        "matrix_page": lambda q, c: get_epistemic_matrix(store, q, group_by="reveal_page", row_limit=1, cursor=c),
        "bridge": lambda q, c: trace_bridge(store, q, "place:p:hall", "place:p:port", limit=1, cursor=c),
        "bridge_short": lambda q, c: trace_bridge(store, q, "place:p:hall", "place:p:port", max_hops=2, limit=1, cursor=c),
        "diff": lambda q, c: diff_projections(store, key, later, 1, c),
        "diff_back": lambda q, c: diff_projections(store, later, key, 1, c),
    }
    if mode == "reader":
        requests["dynamics"] = lambda q, c: get_dynamics_curves(store, q, limit=1, cursor=c)
    issued = {name: call(query, None).next_cursor for name, call in requests.items()}
    assert all(issued.values())
    for source, cursor in issued.items():
        for target, call in requests.items():
            for view in (query, _view(), _view(conflicts_only=True, **RESTRICTED[mode])):
                allowed = source == target and (view is query or target.startswith("diff"))
                assert ('"INVALID_CURSOR"' not in _respond(call, view, cursor)) == allowed, (source, target)


# --- Timeline -------------------------------------------------------------------------


@pytest.fixture
def story():
    with MemoryKBStore() as store:
        yield store


def _events(store, *clocks):
    _commit(store, *(_node(Event(id=f"e:{i}", summary=f"Event {i}", t_page=p, t_story=s))
                     for i, (p, s) in enumerate(clocks)))


def _flags(store):
    events = get_timeline_projection(store, _view(store.head_frontier())).events
    return ({e.event_id for e in events if e.is_flashback}, {e.event_id for e in events if e.is_flashforward})


@pytest.mark.parametrize("clocks,back,forward", [
    ([(1, 1), (2, 2), (3, 3)], set(), set()),
    ([(1, 10), (2, 5), (3, 11)], {"e:1"}, set()),
    ([(1, 1), (2, 50), (3, 2), (4, 3)], set(), {"e:1"}),
    # An opening scene from the climax does not make the rest of the book a flashback.
    ([(1, 9), (2, 1), (3, 2), (4, 3), (5, 9)], set(), {"e:0"}),
    ([(1, 5), (1, 4), (2, 5)], set(), set()),
    ([(1, 5), (None, 1), (2, None), (3, 6)], set(), set()),
])
def test_time_jumps_come_from_the_two_clocks_not_from_paradoxes(story, clocks, back, forward):
    _events(story, *clocks)
    assert _flags(story) == (back, forward)
    assert get_timeline_projection(story, _view()).paradox_arcs == ()


def test_paradox_arcs_are_only_broken_orderings(story, monkeypatch):
    # The store refuses these today, so stand in for a database an older validator accepted.
    monkeypatch.setattr(
        validator_module, "validate_transaction", lambda *a, **k: TransactionValidationResult(ok=True)
    )
    _events(story, (1, 1), (2, 5), (3, 4), (4, 6))
    _commit(story, _edge("^cause", "e:2", "caused_by", "e:1"), _edge("^plant", "e:3", "foreshadows", "e:0"))
    timeline = get_timeline_projection(story, _view("0:2"))
    assert [(a.kind, a.src_id, a.dst_id, a.anachrony) for a in timeline.paradox_arcs] == [
        ("foreshadowing", "e:3", "e:0", False), ("causal", "e:1", "e:2", False)]
    quiet = get_timeline_projection(story, _view("0:2", conflicts_only=True))
    assert {e.event_id for e in quiet.events} == {"e:0", "e:1", "e:2", "e:3"}


def test_timeline_lanes_and_coordinates(story):
    _commit(
        story,
        _node(Event(id="e:shown", summary="A gun is shown", t_page=1, t_story=1)),
        _node(Event(id="e:quiet", summary="Rain", t_page=9, t_story=9, role="texture")),
        _node(Event(id="e:undated", summary="A dream", t_page=3)),
        _node(Event(id="e:unplaced", summary="A birth", t_story=0)),
        _node(Event(id="e:draft", summary="Someday")),
        _node(Fact(id="f:alibi", text="The alibi")),
        _node(Thread(id="t:gun", summary="The gun", setup_event_id="e:shown", commitment="promised")),
        _node(Thread(id="t:rain", summary="The rain", setup_event_id="e:shown")),
        _node(Thread(id="t:seen", summary="The scar", setup_event_id="e:shown", commitment="promised",
                     last_touched_page=7)),
        _node(Thread(id="t:done", summary="The heist", parent_id="t:gun", status="blocked",
                     closed_by=("f:alibi",))),
    )
    timeline = get_timeline_projection(story, _view())
    done, gun, rain, seen = timeline.lanes
    # Loose texture never nags, and the author's own page wins over the events'.
    assert (rain.stalled_chapters, seen.stalled_chapters) == (None, 2)
    assert (gun.stalled_chapters, gun.reopenable, gun.status) == (8, False, "open")
    assert (done.stalled_chapters, done.reopenable, done.status, done.parent_id) == (None, False, "blocked", "t:gun")
    assert [(e.event_id, e.coord_status) for e in timeline.events] == [
        ("e:shown", "placed"), ("e:undated", "undated_story"), ("e:quiet", "placed"),
        ("e:unplaced", "unplaced_page"), ("e:draft", "unplaced_both")]
    first = timeline.events[0]
    assert (first.prominence_rank, first.thread_ids) == (1, ("t:gun", "t:rain", "t:seen"))
    assert timeline.events[2].prominence_rank == 5

    _commit(story, SetCanonStatusOp(target_id="f:alibi", canon_status="rejected", provenance="author_stated"))
    lanes = {lane.thread_id: lane for lane in get_timeline_projection(story, _view("0:2")).lanes}
    assert lanes["t:done"].reopenable and not lanes["t:gun"].reopenable
    assert not {lane.reopenable for lane in get_timeline_projection(story, _view("0:1")).lanes} - {False}


# --- Epistemic matrix --------------------------------------------------------------------


STATES = ("knows_true", "believes_false", "suspects", "unaware", "uncertain", "misremembers")


@pytest.fixture
def minds(story):
    """Ann holds one fact in each state and no belief at all about the last."""
    names = (*STATES, "untracked")
    _commit(
        story,
        _node(Char(id="c:ann", name="Ann")), _node(Char(id="c:bob", name="Bob")),
        _node(Event(id="e:talk", summary="They talk", t_page=5, t_story=5)),
        *(_node(Fact(id=f"f:{n}", text=n)) for n in names),
        *(_belief(f"^b_{s}", "c:ann", f"f:{s}", s, **({"source_event": "e:talk"} if s == "suspects" else {}))
          for s in STATES),
        _belief("^lens", "c:bob", "f:unaware", "suspects", modality="lens"),
        _shown("^r1", "f:knows_true", 2, "flagged"),
        _shown("^r2", "f:suspects", 3, "buried", reliability="misreport"),
        _shown("^r3", "f:unaware", 9),
        _shown("^r4", "f:uncertain", exposure="withheld"),
        _shown("^r5", "f:misremembers", 4, omitted_by_narrator=True),
    )
    return story


def _cells(matrix):
    facts = {r.row_idx: r.fact_id for r in matrix.rows}
    chars = {c.col_idx: c.char_id for c in matrix.char_cols}
    return {(facts[r], chars[c]): cell for r, c, cell in matrix.char_cells}


def test_author_matrix_keeps_untracked_apart_from_unaware(minds):
    matrix = get_epistemic_matrix(minds, _view(as_of_syuzhet_page=5))
    cells = _cells(matrix)
    assert [c.char_id for c in matrix.char_cols] == ["c:ann", "c:bob"]
    assert {f: c.epistemic_state for (f, who), c in cells.items() if who == "c:ann"} == {f"f:{s}": s for s in STATES}
    assert ("f:untracked", "c:ann") not in cells
    assert cells["f:unaware", "c:bob"].modality == "lens"
    assert [f for (f, _), c in cells.items() if c.learned_here] == ["f:suspects"]
    assert not any(c.has_leak_error for c in cells.values())
    facts = {r.row_idx: r.fact_id for r in matrix.rows}
    reader = {facts[c.row_idx]: c for c in matrix.reader_col}
    assert {f: c.status for f, c in reader.items()} == {
        "f:knows_true": "flagged", "f:suspects": "buried", "f:unaware": "withheld", "f:uncertain": "withheld",
        "f:misremembers": "prominent", "f:believes_false": "unasserted", "f:untracked": "unasserted"}
    assert reader["f:suspects"].reliability == "misreport" and reader["f:misremembers"].omitted_by_narrator
    assert reader["f:unaware"].revealed_at_page == 9


def test_each_mode_leaves_out_what_it_may_not_show(minds):
    pov = get_epistemic_matrix(minds, _view(projection_mode="pov", pov_char_id="c:ann"))
    assert pov.reader_col is None and [c.char_id for c in pov.char_cols] == ["c:ann"]
    # What she is unaware of, has wrong, or was never told is not hers to see.
    assert [r.fact_id for r in pov.rows] == ["f:knows_true", "f:suspects", "f:uncertain"] and len(pov.char_cells) == 3
    assert "reader_col" not in pov.model_dump(mode="json")
    assert "reader_col" not in json.loads(pov.model_dump_json())
    grouped = get_epistemic_matrix(minds, _view(projection_mode="pov", pov_char_id="c:ann"), group_by="reveal_page")
    assert {r.group for r in grouped.rows} == {None}
    reader = get_epistemic_matrix(minds, _view(projection_mode="reader", as_of_syuzhet_page=5), group_by="reveal_page")
    assert reader.char_cols is None and reader.char_cells is None
    assert "char_cols" not in reader.model_dump(mode="json") and "char_cells" not in reader.model_dump(mode="json")
    reader_json = json.loads(reader.model_dump_json())
    assert "char_cols" not in reader_json and "char_cells" not in reader_json
    assert [(r.fact_id, r.group) for r in reader.rows] == [
        ("f:knows_true", 2), ("f:suspects", 3), ("f:misremembers", 4)]
    assert [c.status for c in reader.reader_col] == ["flagged", "buried", "prominent"]


def test_leaks_are_flagged_from_the_whole_record(story, monkeypatch):
    disclosed = DeliveryRecord(id="^told", recipient_id="c:bob", fact_id="f:key", channel="private_speech",
                               speech="Here.", summary="Told.", t_story=9)
    monkeypatch.setattr(
        validator_module, "validate_transaction", lambda *a, **k: TransactionValidationResult(ok=True)
    )
    _commit(story, _node(Char(id="c:ann", name="Ann")), _node(Char(id="c:bob", name="Bob")),
            _node(Fact(id="f:key", text="Where the key is", visibility="secret")), RecordDeliveryOp(delivery=disclosed),
            _belief("^leak", "c:ann", "f:key", "knows_true"),
            _belief("^fair", "c:bob", "f:key", "knows_true", acquisition="told_by", delivery_id="^told"))
    cells = _cells(get_epistemic_matrix(story, _view()))
    assert {who: c.has_leak_error for (_, who), c in cells.items()} == {"c:ann": True, "c:bob": False}
    assert cells["f:key", "c:bob"].delivery_id == "^told"


def test_matrix_scopes_to_a_cluster(stores):
    store = stores["all_classes"]
    assert [r.fact_id for r in get_epistemic_matrix(store, _view(), "place:p:port").rows] == ["f:killer", "f:oil", "f:tide"]
    for kw in RESTRICTED.values():
        assert [r.fact_id for r in get_epistemic_matrix(store, _view(**kw), "place:p:port").rows] == ["f:tide"]
        for cid in ("place:p:lair", "place:x:missing", "nonsense", "arc:t:a_plot"):
            with pytest.raises(ClusterError, match="NOT_FOUND_OR_HIDDEN"):
                get_epistemic_matrix(store, _view(**kw), cid)


# --- Reports, bridges and diffs ---------------------------------------------------------------


def test_a_report_exists_only_for_the_projection_it_was_made_for(stores):
    store, author = stores["all_classes"], _view()
    report = _report(store, author)
    reports = {report.run_id: report}
    assert get_verification_report(reports, author, report.run_id).report is report
    others = [_view(**kw) for kw in RESTRICTED.values()]
    answers = {_respond(get_verification_report, reports, q, rid) for q in others for rid in (report.run_id, "nope")}
    answers.add(_respond(get_verification_report, reports, _view("0:2"), report.run_id))
    assert len(answers) == 1 and "NOT_FOUND_OR_HIDDEN" in answers.pop()


def test_bridges_run_from_one_cluster_to_the_other(stores):
    trace = trace_bridge(stores["public"], _view(), "place:p:hall", "place:p:port")
    assert {("^road",), ("^sets_up",)} <= {tuple(s.link_id for s in p.steps) for p in trace.paths}
    hops = [len(p.steps) for p in trace.paths]
    assert hops == sorted(hops) and max(hops) <= 3
    for path in trace.paths:
        assert path.steps[0].from_id == path.src_port_id and path.steps[-1].to_id == path.dst_port_id
        assert all(a.to_id == b.from_id for a, b in zip(path.steps, path.steps[1:], strict=False))
    assert trace_bridge(stores["public"], _view(), "place:p:hall", "place:__unassigned__").paths == ()


def test_a_shared_member_joins_two_groups(story):
    _commit(story, _node(Char(id="c:mole", name="Mole")), _node(Group(id="g:a", name="A")), _node(Group(id="g:b", name="B")),
            _edge("^a", "c:mole", "member_of", "g:a"), _edge("^b", "c:mole", "member_of", "g:b"))
    (path,) = trace_bridge(story, _view(), "group:g:a", "group:g:b", "group").paths
    assert [s.link_id for s in path.steps] == ["^a", "^b"]


def test_diff_compares_branches_after_filtering(story):
    _commit(story, *BASE)
    story.create_branch("what_if")
    ops = (_node(Object(id="o:lamp", name="Broken lamp")), _node(Fact(id="f:new", text="UNSEEN", visibility="secret")),
           SetCanonStatusOp(target_id="^sets_up", canon_status="rejected", provenance="author_stated"))
    res = story.commit(WriteOpBatch(ops=ops), TRUSTED.model_copy(update={"branch_id": "what_if"}))
    assert res.ok, res.diagnostics
    what_if_frontier = res.frontier
    diff = diff_projections(story, _view().projection, _view(what_if_frontier, branch_id="what_if").projection)
    assert (diff.added_ids, diff.removed_ids, diff.changed_ids) == (("f:new",), ("^sets_up",), ("o:lamp",))
    kw = RESTRICTED["reader"]
    seen = diff_projections(story, _view(**kw).projection, _view(what_if_frontier, branch_id="what_if", **kw).projection)
    assert seen.added_ids == ()
    with pytest.raises(ClusterError, match="NOT_FOUND_OR_HIDDEN"):
        diff_projections(story, _view().projection, _view(branch_id="nope").projection)


def test_hard_caps(stores):
    store, hall, port = stores["public"], "place:p:hall", "place:p:port"
    for call in (
        lambda: get_timeline_projection(store, _view(), 201),
        lambda: get_epistemic_matrix(store, _view(), row_limit=101),
        lambda: get_epistemic_matrix(store, _view(), group_by="mood"),
        lambda: trace_bridge(store, _view(), hall, port, max_hops=4),
        lambda: trace_bridge(store, _view(), hall, port, limit=26),
        lambda: diff_projections(store, _view().projection, _view().projection, 201),
        lambda: get_dynamics_curves(store, _view(), limit=101),
    ):
        with pytest.raises(ValueError):
            call()


def test_rule_specs_never_reach_a_restricted_diff(story):
    _commit(story, *BASE, _node(Constraint(id="k:law", name="Law", statement="No blades.")),
            _edge("^broke", "e:meet", "violates", "k:law", cost_paid=True))
    snap = story.snapshot()
    spec = build_confirmed_formal_spec(snap.nodes["k:law"], snap, "arith.travel_time_bound",
                                       {"side_a": "p:hall", "side_b": "p:port", "min_time": 1})
    _commit(story, SetFormalSpecOp(target_id="k:law", formal_spec=spec))
    assert diff_projections(story, _view().projection, _view("0:2").projection).changed_ids == ("k:law",)
    for kw in RESTRICTED.values():
        assert diff_projections(story, _view(**kw).projection, _view("0:2", **kw).projection).changed_ids == ()


# --- Dynamics curves & narrator_id -----------------------------------------------------------


def test_dynamics_curves_linear_series_and_ordering(story):
    span = SourceSpan(doc_id="ch1", start=10, end=22, quote="hands shook")
    _commit(
        story,
        _node(Char(id="c:ann", name="Ann")),
        _node(Place(id="p:hall", name="Hall")),
        _node(Place(id="p:port", name="Port")),
        _edge("^road", "p:hall", "connected_to", "p:port"),
        _signal("^s_t2", "tension", 0.8, target="c:ann", t_page=5, t_story=5, note="Climax", spans=(span,)),
        _signal("^s_t1", "tension", 0.2, target="c:ann", t_page=1, t_story=1, note="Opening"),
        _signal("^s_t3", "tension", 0.6, target="c:ann", t_story=3, note="Unplaced page"),
        _signal("^s_f1", "fortune", -0.5, target="c:ann", t_page=2, t_story=2),
        _signal("^s_p1", "paranoia", 0.3, t_page=1, t_story=1, note="Story-wide baseline"),
        _signal("^s_p2", "paranoia", 0.9, t_page=4, t_story=4, note="Story-wide spike"),
        _signal("^s_edge", "tension", 0.4, target="^road", t_page=2, t_story=2),
    )
    curves = get_dynamics_curves(story, _view())
    assert curves.concepts == ("fortune", "paranoia", "tension")
    assert [(s.concept, s.target_id, s.target_label, s.has_cycles) for s in curves.series] == [
        ("fortune", "c:ann", "Ann", False),
        ("paranoia", None, None, False),
        ("tension", "^road", None, False),
        ("tension", "c:ann", "Ann", False),
    ]
    ann_tension = curves.series[3]
    assert [p.signal_id for p in ann_tension.points] == ["^s_t1", "^s_t2", "^s_t3"]
    assert ann_tension.points[0].span_ref is None
    assert ann_tension.points[1].span_ref is not None
    assert ann_tension.points[1].span_ref.record_id == "^s_t2"
    assert ann_tension.points[1].span_ref.doc_id == "ch1"
    assert ann_tension.points[1].note == "Climax"


def test_dynamics_curves_circular_phase_plot(story):
    _commit(
        story,
        _node(Char(id="c:ann", name="Ann")),
        _signal("^sc_1_go", "story_circle", 0.7, target="c:ann", t_page=12, t_story=12,
                cycle=1, phase=0.25, phase_label="Go", note="Second descent"),
        _signal("^sc_0_need", "story_circle", 0.4, target="c:ann", t_page=2, t_story=2,
                cycle=0, phase=0.125, phase_label="Need"),
        _signal("^sc_0_you", "story_circle", 0.1, target="c:ann", t_page=1, t_story=1,
                cycle=0, phase=0.0, phase_label="You"),
        _signal("^sc_0_ret", "story_circle", 0.9, target="c:ann", t_page=8, t_story=8,
                cycle=0, phase=0.75, phase_label="Return"),
        _signal("^sc_1_you", "story_circle", 0.5, target="c:ann", t_page=10, t_story=10,
                cycle=1, phase=0.0, phase_label="You"),
    )
    curves = get_dynamics_curves(story, _view())
    assert curves.concepts == ("story_circle",)
    (series,) = curves.series
    assert series.has_cycles is True
    assert series.target_id == "c:ann" and series.target_label == "Ann"
    assert [(p.cycle, p.phase, p.phase_label) for p in series.points] == [
        (0, 0.0, "You"),
        (0, 0.125, "Need"),
        (0, 0.75, "Return"),
        (1, 0.0, "You"),
        (1, 0.25, "Go"),
    ]


def test_dynamics_curves_filter_paging_and_empty_slice(story):
    _commit(
        story,
        _node(Char(id="c:ann", name="Ann")),
        _node(Char(id="c:caf\u00e9", name="Café")),
        _signal("^s1", "fortune", 0.5, target="c:ann", t_page=1),
        _signal("^s2", "tension", 0.7, target="c:ann", t_page=2),
        _signal("^s3", "tension", 0.3, target="c:caf\u00e9", t_page=2),
        _signal("^s4", "paranoia", 0.4, t_page=3),
    )
    by_concept = get_dynamics_curves(story, _view(), concept="tension")
    assert by_concept.concepts == ("tension",)
    assert [s.target_id for s in by_concept.series] == ["c:ann", "c:caf\u00e9"]

    by_target = get_dynamics_curves(story, _view(), target_id="c:ann")
    assert by_target.concepts == ("fortune", "tension")
    assert [(s.concept, s.target_id) for s in by_target.series] == [("fortune", "c:ann"), ("tension", "c:ann")]

    # NFD target_id is NFC-normalized before matching.
    by_nfd = get_dynamics_curves(story, _view(), target_id="c:cafe\u0301")
    assert [(s.concept, s.target_id, s.target_label) for s in by_nfd.series] == [("tension", "c:caf\u00e9", "Café")]

    # Page through all 4 series with limit=1
    seen, cursor = [], None
    while True:
        page = get_dynamics_curves(story, _view(), limit=1, cursor=cursor)
        assert page.concepts == ("fortune", "paranoia", "tension")
        seen.extend((s.concept, s.target_id) for s in page.series)
        if not page.truncated:
            assert page.next_cursor is None
            break
        assert page.next_cursor is not None
        cursor = page.next_cursor
    assert seen == [("fortune", "c:ann"), ("paranoia", None), ("tension", "c:ann"), ("tension", "c:caf\u00e9")]

    # Cursor bound to unfiltered query must fail when reused with a concept filter
    first = get_dynamics_curves(story, _view(), limit=1)
    with pytest.raises(ClusterError, match="INVALID_CURSOR"):
        get_dynamics_curves(story, _view(), concept="tension", limit=1, cursor=first.next_cursor)

    # EMPTY_SLICE on unmatched filters and on conflicts_only with no conflicts
    for kw in ({"concept": "missing"}, {"target_id": "c:nobody"}):
        with pytest.raises(ClusterError, match="EMPTY_SLICE"):
            get_dynamics_curves(story, _view(), **kw)
    with pytest.raises(ClusterError, match="EMPTY_SLICE"):
        get_dynamics_curves(story, _view(conflicts_only=True))


def test_dynamics_curves_conflicts_only(story):
    _commit(
        story,
        _node(Char(id="c:ann", name="Ann")),
        _node(Thread(id="t:who", summary="Who did it?", commitment="promised")),
        _node(Thread(id="t:rain", summary="It rains")),
        _signal("^s_rain", "dread", 0.4, target="t:rain", t_page=2),
        _signal("^s_conflict", "tension", 0.9, target="t:who", t_page=2),
        _signal("^s_char", "fortune", 0.5, target="c:ann", t_page=1),
        _signal("^s_clean", "tension", 0.2, t_page=1),
    )
    filtered = get_dynamics_curves(story, _view(conflicts_only=True))
    assert filtered.concepts == ("tension",)
    assert [(s.concept, s.target_id, s.target_label) for s in filtered.series] == [
        ("tension", "t:who", "Who did it?")
    ]


def test_reader_cell_narrator_id_and_zero_leak(story):
    # Paired snapshots: identical except store_hidden attaches a hidden narrator to ^r_oil.
    public_ops = (
        _node(Char(id="c:ann", name="Ann")),
        _node(Event(id="e:scene", summary="Opening", t_page=1, t_story=1, actors=("c:ann",))),
        _node(Fact(id="f:oil", text="The lamp burns oil")),
        _node(Fact(id="f:tide", text="The tide is out", visibility="common")),
        _node(Fact(id="f:unasserted", text="Unmentioned")),
        _shown("^r_tide", "f:tide", 2, narrator_id="c:ann"),
    )
    with MemoryKBStore() as store_pub, MemoryKBStore() as store_hid:
        _commit(store_pub, *public_ops, _shown("^r_oil", "f:oil", 1))
        _commit(
            store_hid,
            *public_ops,
            _node(Char(id="c:shadow", name="UNSEEN Shadow")),
            _shown("^r_oil", "f:oil", 1, narrator_id="c:shadow"),
        )

        # Author mode sees both the visible narrator and the hidden narrator, and None for unasserted.
        author = get_epistemic_matrix(store_hid, _view())
        facts = {r.row_idx: r.fact_id for r in author.rows}
        by_fact = {facts[c.row_idx]: c.narrator_id for c in author.reader_col}
        assert by_fact == {"f:oil": "c:shadow", "f:tide": "c:ann", "f:unasserted": None}

        # Reader mode sees visible narrator c:ann, redacts hidden c:shadow to None, and matches byte-for-byte.
        reader_q = _view(projection_mode="reader", as_of_syuzhet_page=5)
        pub_json = get_epistemic_matrix(store_pub, reader_q).model_dump_json()
        hid_dto = get_epistemic_matrix(store_hid, reader_q)
        assert hid_dto.model_dump_json() == pub_json
        assert "UNSEEN" not in pub_json and "c:shadow" not in pub_json
        r_facts = {r.row_idx: r.fact_id for r in hid_dto.rows}
        assert {r_facts[c.row_idx]: c.narrator_id for c in hid_dto.reader_col} == {
            "f:oil": None,
            "f:tide": "c:ann",
        }


def test_dynamics_curves_paired_snapshot_zero_leak():
    """Secret, future, undated, and hidden-target signals must not change a byte in pov or reader mode."""
    public_ops = (
        _node(Char(id="c:ann", name="Ann")),
        _node(Event(id="e:open", summary="Opening", t_page=1, t_story=1, actors=("c:ann",))),
        _signal("^s_pub", "tension", 0.3, target="c:ann", t_page=1, t_story=1),
    )
    hidden_ops = (
        _node(Char(id="c:secret_agent", name="UNSEEN Agent")),
        _node(Fact(id="f:secret_plot", text="UNSEEN Plot", visibility="secret")),
        _signal("^s_sec", "tension", 0.99, target="c:ann", t_page=1, secret=True, note="UNSEEN"),
        _signal("^s_fut", "tension", 0.95, target="c:ann", t_page=20, note="UNSEEN"),
        _signal("^s_und", "tension", 0.5, t_story=1, note="UNSEEN"),
        _signal("^s_hid_char", "fortune", -0.9, target="c:secret_agent", t_page=1, note="UNSEEN"),
        _signal("^s_hid_fact", "dread", 0.8, target="f:secret_plot", t_page=1, note="UNSEEN"),
    )
    with MemoryKBStore() as store_pub, MemoryKBStore() as store_hid:
        _commit(store_pub, *public_ops)
        _commit(store_hid, *public_ops, *hidden_ops)

        # Author mode sees all hidden signals (so they would show up if they leaked).
        assert get_dynamics_curves(store_hid, _view()).model_dump_json() != get_dynamics_curves(
            store_pub, _view()
        ).model_dump_json()

        for mode_kw in (
            {"projection_mode": "reader", "as_of_syuzhet_page": 5},
            {"projection_mode": "pov", "pov_char_id": "c:ann", "as_of_syuzhet_page": 5},
        ):
            q = _view(**mode_kw)
            for extra in ({}, {"concept": "tension"}, {"concept": "dread"}, {"target_id": "c:secret_agent"}):
                pub_out = _respond(get_dynamics_curves, store_pub, q, **extra)
                hid_out = _respond(get_dynamics_curves, store_hid, q, **extra)
                assert hid_out == pub_out
                assert "UNSEEN" not in hid_out
        # Confirm pov mode returns EMPTY_SLICE and reader mode returns the public curve.
        assert "EMPTY_SLICE" in _respond(
            get_dynamics_curves, store_hid, _view(projection_mode="pov", pov_char_id="c:ann", as_of_syuzhet_page=5)
        )
        reader_dto = get_dynamics_curves(store_hid, _view(projection_mode="reader", as_of_syuzhet_page=5))
        assert [(s.concept, s.target_id) for s in reader_dto.series] == [("tension", "c:ann")]


def test_signal_diff_and_spans(story):
    _commit(story, _node(Char(id="a", name="Ann")))
    spans = (SourceSpan(doc_id="ch1", start=0, end=4, quote="lamp"),)
    _commit(story, _signal("^seen", "tension", 1, t_page=1, spans=spans),
            _signal("^secret", "loss", 2, t_page=1, spans=spans, secret=True))
    for kw, expected in [({}, ("^secret", "^seen")), (RESTRICTED["reader"], ("^seen",))]:
        view = _view("0:2", **kw)
        assert diff_projections(story, _view(**kw).projection, view.projection).added_ids == expected
        result = get_spans(story, view, ["^seen", "^secret"])
        assert tuple(s.record_id for s in result.spans) == expected
        assert all(s.quote == (None if kw else "lamp") for s in result.spans)
    with pytest.raises(ClusterError, match="NOT_FOUND_OR_HIDDEN"):
        get_spans(story, _view("0:2", **RESTRICTED["reader"]), ["^secret"])
