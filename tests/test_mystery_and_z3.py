"""Fair-play mysteries and arithmetic rules, end to end through `verify`."""

from __future__ import annotations

import json

import pytest

from iceberg import (
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    Char,
    CommitContext,
    Constraint,
    EdgeAssertion,
    Event,
    Fact,
    MemoryKBStore,
    Object,
    Place,
    ProjectionKey,
    ReaderAssertion,
    SetFormalSpecOp,
    UpsertNodeOp,
    WriteOpBatch,
)
from iceberg.formal import runner
from iceberg.formal.runner import build_confirmed_formal_spec, preview_rule_change, verify
from iceberg.formal.schema import ScenarioSpec

TRUSTED = CommitContext(max_provenance="author_stated", allow_trust_override=True, allow_formal_spec_write=True)
SUSPECTS = ("c:butler", "c:cook", "c:heir")


def _commit(store, *ops):
    res = store.commit(WriteOpBatch(ops=ops), TRUSTED)
    assert res.ok, res.diagnostics
    return res


def _node(node):
    return UpsertNodeOp(node=node)


def _edge(eid, src, rel, dst, page=None, **props):
    return AssertEdgeOp(edge=EdgeAssertion(id=eid, src=src, rel=rel, dst=dst, props=props, valid_from_page=page))


def _shown(target, page=2, **kw):
    return AssertReaderKnowledgeOp(
        assertion=ReaderAssertion(id=f"^r_{target.replace(':', '_')}", target=target, revealed_at_page=page, **kw))


def _rule(store, cid, template_id, **slots):
    _commit(store, _node(Constraint(id=cid, name=cid, statement=f"Rule {cid}.")))
    snap = store.snapshot()
    _commit(store, SetFormalSpecOp(
        target_id=cid, formal_spec=build_confirmed_formal_spec(snap.nodes[cid], snap, template_id, slots)))


@pytest.fixture
def store():
    with MemoryKBStore() as opened:
        yield opened


# --- Fair-play mystery ------------------------------------------------------------------


@pytest.fixture
def manor(store):
    """Three suspects. Mud clears the cook; a locked gate and a missing key together clear the heir."""
    _commit(
        store,
        *(_node(Char(id=c, name=c[2:].title())) for c in (*SUSPECTS, "c:sleuth")),
        _node(Event(id="e:murder", summary="The murder", t_page=1, t_story=1, participants=SUSPECTS, actors=("c:sleuth",))),
        *(_node(Fact(id=f"f:{f}", text=f"The {f}")) for f in ("mud", "gate", "key", "alibi")),
        *(_shown(f"f:{f}") for f in ("mud", "gate", "key")),
        _edge("^alibi", "f:alibi", "about", "c:heir", page=2),
    )
    return store


def _deduce(store, name, clues, cleared, crime="e:murder", **told):
    _rule(store, f"k:{name}", "mystery.deduction", crime=crime, clues=[f"f:{c}" for c in clues],
          cleared=[f"c:{c}" for c in cleared])
    _commit(store, _shown(f"k:{name}", **told))


def _whodunit(store, page=5, suspects=SUSPECTS, cluster_ids=(), **changes):
    key = ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode="reader", as_of_syuzhet_page=page)
    spec = ScenarioSpec(**{
        "scenario_id": "who", "projection": key, "horizon": 1, "allowed_action_schemas": (),
        "check_kind": "culprit_uniqueness", "goal_or_violation_id": "e:murder", "domains": {"Char": suspects}, **changes})
    return verify(store, spec, cluster_ids=cluster_ids)


def test_two_suspects_who_both_fit_are_ambiguous(manor):
    _deduce(manor, "mud", ["mud"], ["cook"])
    _commit(manor, _shown("f:alibi", reliability="misreport"))
    res = _whodunit(manor)
    assert (res.status, res.backend) == ("AMBIGUOUS", "clingo")
    diff = res.culprit_diff
    assert (diff.culprit_a_id, diff.culprit_b_id) == ("c:butler", "c:heir")
    assert diff.shared_clue_ids == ["f:mud"]
    assert diff.differentiating_facts == ["f:alibi"]
    assert res.redundant_clue_ids == [] and not res.incomplete_clue_necessity


def test_projection_counts_culprits_not_models(manor):
    """Every suspect but one is cleared, twice over; only distinct culprits may count."""
    _deduce(manor, "mud", ["mud"], ["cook", "heir"])
    _deduce(manor, "gate", ["gate"], ["cook", "heir"])
    assert _whodunit(manor).status == "PASS"


def test_a_unique_culprit_passes_and_spare_clues_are_named(manor):
    _deduce(manor, "mud", ["mud"], ["cook"])
    _deduce(manor, "way_in", ["gate", "key"], ["heir"])
    res = _whodunit(manor)
    assert (res.status, res.culprit_diff, res.redundant_clue_ids) == ("PASS", None, [])
    assert "Butler" in res.summary_plain_english
    # A second way to clear the cook makes the mud unnecessary, and is itself unnecessary.
    _deduce(manor, "gate", ["gate"], ["cook"])
    assert _whodunit(manor).redundant_clue_ids == ["f:mud"]


def test_no_suspect_left_is_unsat_without_a_core(manor):
    _deduce(manor, "mud", ["mud"], ["cook", "butler"])
    _deduce(manor, "gate", ["gate"], ["heir"])
    res = _whodunit(manor)
    assert (res.status, res.unsat_core_rule_ids) == ("UNSAT", [])
    assert "No suspect fits all confirmed reader clues" in res.summary_plain_english


@pytest.mark.parametrize("told", [
    {"reliability": "misreport"}, {"omitted_by_narrator": True}, {"page": 6}, {"page": None, "exposure": "withheld"},
])
@pytest.mark.parametrize("target", ["f:mud", "k:mud"])
def test_only_what_the_reader_was_told_straight_counts(manor, target, told):
    _deduce(manor, "mud", ["mud"], ["cook", "heir"])
    assert _whodunit(manor).status == "PASS"
    _commit(manor, _shown(target, **told))
    res = _whodunit(manor)
    assert res.status == "AMBIGUOUS"
    assert res.culprit_diff.shared_clue_ids == []


def test_an_open_fact_is_no_clue(manor):
    _deduce(manor, "mud", ["mud"], ["cook", "heir"])
    _commit(manor, _node(Fact(id="f:mud", text="The mud", truth_mode="open_slot")))
    assert _whodunit(manor).inconclusive_reason == "stale_or_missing_formal_spec"
    snap = manor.snapshot()
    slots = snap.nodes["k:mud"].formal_spec.slot_bindings
    _commit(manor, SetFormalSpecOp(target_id="k:mud", formal_spec=build_confirmed_formal_spec(
        snap.nodes["k:mud"], snap, "mystery.deduction", slots)))
    assert _whodunit(manor).status == "AMBIGUOUS"


def test_a_deduction_about_another_crime_is_set_aside(manor):
    _commit(manor, _node(Event(id="e:theft", summary="The theft", t_page=1, t_story=2)))
    _deduce(manor, "mud", ["mud"], ["cook", "heir"], crime="e:theft")
    res = _whodunit(manor)
    assert res.status == "AMBIGUOUS" and "k:mud" in res.scope_caveat.note


def test_questions_that_cannot_be_asked(manor):
    author = ProjectionKey(branch_id="main", frontier=manor.head_frontier(), projection_mode="author")
    assert _whodunit(manor, projection=author).inconclusive_reason == "manifest_error"
    assert _whodunit(manor, suspects=()).inconclusive_reason == "base_inconsistent"
    assert _whodunit(manor, domains={}).inconclusive_reason == "base_inconsistent"
    assert _whodunit(manor, page=0).inconclusive_reason == "manifest_error"
    assert _whodunit(manor, allowed_action_schemas=("core4.move",)).inconclusive_reason == "manifest_error"
    _commit(manor, _node(Char(id="c:stranger", name="UNSEEN")))
    hidden, missing = (_whodunit(manor, suspects=(*SUSPECTS, c)) for c in ("c:stranger", "c:nobody"))
    assert hidden.summary_plain_english.replace("c:stranger", "c:nobody") == missing.summary_plain_english


def test_an_unfinished_search_never_claims_a_unique_culprit(manor, monkeypatch):
    _deduce(manor, "mud", ["mud"], ["cook", "heir"])
    real = runner._clingo

    def cut_short(program, run, *flags):
        out = real(program, run, *flags)
        if flags:
            out["Models"]["More"] = "yes"
        return out

    monkeypatch.setattr(runner, "_clingo", cut_short)
    assert _whodunit(manor).inconclusive_reason == "timeout"

    calls = []

    def slow_drop(program, run, *flags):
        calls.extend(flags)
        if len(calls) > 2:
            raise runner._Stop("timeout", "Too slow.")
        return real(program, run, *flags)

    monkeypatch.setattr(runner, "_clingo", slow_drop)
    res = _whodunit(manor)
    assert (res.status, res.incomplete_clue_necessity, res.redundant_clue_ids) == ("PASS", True, [])


def test_a_cluster_scope_pulls_in_the_clues_and_says_it_is_partial(manor):
    _commit(manor, _node(Place(id="p:study", name="Study")), _shown("p:study"),
            _node(Event(id="e:tea", summary="Tea", t_page=1, t_story=0, location_id="p:study")))
    _deduce(manor, "mud", ["mud"], ["cook", "heir"])
    res = _whodunit(manor, cluster_ids=("place:p:study",))
    assert res.status == "PASS" and res.scope_caveat.is_conditional_scope
    assert {"e:murder", "f:mud", "k:mud", *SUSPECTS} <= set(res.scope_caveat.merged_due_to_deps)
    assert not _whodunit(manor).scope_caveat.is_conditional_scope
    assert _whodunit(manor, cluster_ids=("place:p:nope",)).inconclusive_reason == "manifest_error"


def test_the_readers_check_never_mentions_what_is_hidden(manor):
    _deduce(manor, "mud", ["mud"], ["cook"])
    # The reader has seen this rule stated, but not the clue it rests on.
    _commit(manor, _node(Constraint(id="k:will", name="k:will", statement="Rule k:will.")), _shown("k:will"))
    before = json.loads(_whodunit(manor).model_dump_json())
    frontier = manor.head_frontier()
    _commit(manor, _node(Fact(id="f:will", text="UNSEEN will", visibility="secret")),
            _edge("^will", "f:will", "about", "c:heir"))
    _rule(manor, "k:will", "mystery.deduction", crime="e:murder", clues=["f:will"], cleared=["c:heir"])
    after = _whodunit(manor)
    assert "UNSEEN" not in after.model_dump_json() and "f:will" not in after.model_dump_json()
    after = json.loads(after.model_dump_json().replace(f'"frontier":"{manor.head_frontier()}"', f'"frontier":"{frontier}"'))
    for volatile in ("run_id", "manifest_sha256", "elapsed_ms"):
        before.pop(volatile), after.pop(volatile)
    assert after == before


# --- Arithmetic ---------------------------------------------------------------------------


@pytest.fixture
def road(store):
    """Mara is in London on day 1 and at a Paris café on day 3."""
    _commit(
        store,
        *(_node(Place(id=f"p:{p}", name=p.title())) for p in ("london", "paris")),
        _node(Place(id="p:cafe", name="Café", parent_place_id="p:paris")),
        _node(Char(id="c:mara", name="Mara")), _node(Char(id="c:finn", name="Finn")),
        _node(Object(id="o:shells", name="shells", quantity=2)), _node(Object(id="o:coins", name="coins")),
        _node(Event(id="e:leave", summary="Leaves", t_story=1, location_id="p:london", actors=("c:mara", "c:finn"))),
        _node(Event(id="e:arrive", summary="Arrives", t_story=3, location_id="p:cafe", actors=("c:mara",))),
    )
    return store


def _travel(store, cid, days, **extra):
    _rule(store, cid, "arith.travel_time_bound", side_a="p:london", side_b="p:paris", min_time=days, **extra)


def _spend(store, cid, start, spent, resource="o:shells"):
    _rule(store, cid, "arith.resource_conservation", resource=resource, start=start, spent=spent)


def _sums(store, goal, cluster_ids=(), **changes):
    key = ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode="author")
    spec = ScenarioSpec(**{
        "scenario_id": "sums", "projection": key, "horizon": 1, "allowed_action_schemas": (),
        "check_kind": "arithmetic_consistency", "goal_or_violation_id": goal, **changes})
    return verify(store, spec, cluster_ids=cluster_ids)


def test_a_feasible_story_passes(road):
    _travel(road, "k:road", 2)
    _spend(road, "k:shells", 6, 4)
    res = _sums(road, "k:road")
    assert (res.status, res.backend, res.unsat_core_rule_ids) == ("PASS", "z3", [])
    assert not res.scope_caveat.excludes_arithmetic and not res.scope_caveat.is_conditional_scope


def test_a_journey_that_is_too_fast_names_its_rule(road):
    _travel(road, "k:road", 5)
    _spend(road, "k:shells", 6, 4)
    res = _sums(road, "k:shells")
    assert (res.status, res.unsat_core_rule_ids) == ("UNSAT", ["k:road"])
    assert "London and Paris takes anyone at least 5" in res.summary_plain_english
    _commit(road, _edge("^wings", "c:mara", "bound_by", "k:road", exempt=True))
    assert _sums(road, "k:road").inconclusive_reason == "stale_or_missing_formal_spec"


@pytest.mark.parametrize(
    ("layer", "edge", "honoured"),
    [
        ("contract", {}, False),
        ("contract", {"provenance": "author_stated"}, True),
        ("contract", {"provenance": "author_stated", "canon_status": "tentative"}, False),
        ("diegetic", {}, True),
        ("diegetic", {"canon_status": "tentative"}, False),
    ],
)
def test_the_solver_honours_the_exemptions_f1_does(road, layer, edge, honoured):
    law = Constraint(id="k:road", name="k:road", statement="Rule k:road.", layer=layer)
    slots = {"side_a": "p:london", "side_b": "p:paris", "min_time": 5}

    def confirm():
        snap = road.snapshot()
        spec = build_confirmed_formal_spec(snap.nodes["k:road"], snap, "arith.travel_time_bound", slots)
        _commit(road, SetFormalSpecOp(target_id="k:road", formal_spec=spec))

    # Finn is late enough to give the rule something to check once Mara is excused.
    _commit(road, _node(law), _node(Event(
        id="e:slow", summary="Finn arrives", t_story=9, location_id="p:cafe", actors=("c:finn",))))
    confirm()
    wings = EdgeAssertion(id="^wings", src="c:mara", rel="bound_by", dst="k:road", props={"exempt": True}, **edge)
    _commit(road, AssertEdgeOp(edge=wings))
    if not honoured:
        # An exemption that excuses nobody leaves what the author confirmed standing.
        assert _sums(road, "k:road").status == "UNSAT"
        return
    assert _sums(road, "k:road").inconclusive_reason == "stale_or_missing_formal_spec"
    confirm()
    assert _sums(road, "k:road").status == "PASS"


@pytest.mark.parametrize("mode,status", [("flashback", "UNSAT"), ("dream", "PASS"), ("frame", "PASS")])
def test_dreaming_of_a_place_is_not_travelling_there(road, mode, status):
    arrive = road.snapshot().nodes["e:arrive"]
    _commit(road, _node(arrive.model_copy(update={"staging_mode": mode})))
    _travel(road, "k:road", 5)
    if status == "PASS":
        assert _sums(road, "k:road").inconclusive_reason == "not_exercised"
    _commit(road, _node(Event(id="e:slow", summary="Finn arrives", t_story=9, location_id="p:cafe", actors=("c:finn",))))
    assert _sums(road, "k:road").status == status


def test_a_rule_that_contradicts_itself_is_blamed_alone(road):
    """Tracked clause by clause, a core can pair one bad clause with an innocent rule."""
    _spend(road, "k:a_fair", 3, 1, "o:coins")
    _spend(road, "k:b_broken", 4, 6, "o:coins")
    _travel(road, "k:road", 2)
    res = _sums(road, "k:road")
    assert (res.status, res.unsat_core_rule_ids) == ("UNSAT", ["k:b_broken"])


def test_two_rules_that_disagree_are_both_blamed(road):
    _spend(road, "k:one", 6, 4, "o:coins")
    _spend(road, "k:two", 6, 5, "o:coins")
    _travel(road, "k:road", 2)
    assert _sums(road, "k:road").unsat_core_rule_ids == ["k:one", "k:two"]


def test_a_contradictory_record_is_not_blamed_on_a_rule(road):
    _travel(road, "k:road", 5)
    # Days 1 and 2 leave no whole day between them for the undated event.
    _commit(road, _node(Event(id="e:between", summary="Between")),
            _node(Event(id="e:next", summary="Next day", t_story=2)),
            _edge("^c1", "e:between", "caused_by", "e:leave"), _edge("^c2", "e:next", "caused_by", "e:between"))
    res = _sums(road, "k:road")
    assert (res.status, res.inconclusive_reason, res.unsat_core_rule_ids) == ("INCONCLUSIVE", "base_inconsistent", [])


def test_undated_events_can_be_scheduled(road):
    _travel(road, "k:road", 5)
    _commit(road, _node(Event(id="e:arrive", summary="Arrives", location_id="p:cafe", actors=("c:mara",))))
    assert _sums(road, "k:road").status == "PASS"


def test_a_journey_nobody_makes_shows_nothing(road):
    _travel(road, "k:road", 2, traveler="c:finn")
    assert _sums(road, "k:road").inconclusive_reason == "not_exercised"
    assert _sums(road, "k:nope").inconclusive_reason == "stale_or_missing_formal_spec"


def test_arithmetic_scope_follows_the_timeline(road):
    _travel(road, "k:road", 5)
    _commit(road, _node(Place(id="p:moor", name="Moor")))
    res = _sums(road, "k:road", cluster_ids=("place:p:london",))
    assert res.unsat_core_rule_ids == ["k:road"] and res.scope_caveat.is_conditional_scope
    assert "e:arrive" in res.scope_caveat.merged_due_to_deps


def test_other_checks_leave_these_rules_alone(road):
    _travel(road, "k:road", 5)
    res = _sums(road, "located_at(c:mara)=p:paris", check_kind="reachability", allowed_action_schemas=("core4.move",))
    assert res.status == "UNREACHABLE" and "k:road" in res.scope_caveat.note


def test_preview_rule_change_cas_on_memory_store(road):
    _travel(road, "k:road", 2)
    head = road.head_frontier("main")
    op = _node(Place(id="p:lyon", name="Lyon"))

    # Matching expected_frontier on MemoryKBStore succeeds (CAS verified against source store, not scratch Loro frontier)
    ok_ctx = CommitContext(max_provenance="author_stated", allow_trust_override=True, expected_frontier=head)
    preview = preview_rule_change(road, "main", (op,), ctx=ok_ctx)
    assert preview.would_commit is True
    assert preview.base_frontier == head
    assert preview.errors == ()

    # Stale expected_frontier fails with FRONTIER_CONFLICT before cloning
    stale_ctx = CommitContext(max_provenance="author_stated", allow_trust_override=True, expected_frontier="0:0")
    conflict = preview_rule_change(road, "main", (op,), ctx=stale_ctx)
    assert conflict.would_commit is False
    assert conflict.base_frontier == head
    assert any(d.rule_id == "FRONTIER_CONFLICT" for d in conflict.errors)
