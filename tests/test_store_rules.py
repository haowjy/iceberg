"""The rules a write must keep, driven through real `.loro` files: commits, merges, reloads and reads."""

from __future__ import annotations


import loro
import pytest
from pydantic import ValidationError

from iceberg import (
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    Char,
    CommitContext,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    ProjectionKey,
    QueryContext,
    ReaderAssertion,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SupersedeOp,
    Thread,
    UpsertNodeOp,
    WriteOpBatch,
    parse_dsl,
    reader_knows,
    render_dsl,
    service,
)
from iceberg.store import STORE_SCHEMA_VERSION
from iceberg.store_loro import LoroKBStore

AUTHOR = CommitContext(
    max_provenance="author_stated",
    allow_trust_override=True,
    allow_anachrony_exemption=True,
)
EXTRACTOR = CommitContext(max_provenance="text_explicit")
AGENT = CommitContext()


@pytest.fixture
def path(tmp_path):
    return tmp_path / "main.loro"


@pytest.fixture
def store(path):
    with LoroKBStore(path) as kb:
        yield kb


def _commit(store, *ops, ctx=AUTHOR):
    return store.commit(WriteOpBatch(ops=ops), ctx)


def _put(store, *nodes, ctx=AUTHOR):
    result = _commit(store, *(UpsertNodeOp(node=n) for n in nodes), ctx=ctx)
    assert result.ok, result.diagnostics


def _codes(result):
    return {d.code for d in result.validation.new_errors}


def _everything(**kw):
    return QueryContext(include_shelved=True, include_rejected=True, include_superseded=True, **kw)


def test_shelving_keeps_the_reason_and_revival_drops_it(store, path) -> None:
    _put(store, Fact(id="f:idea", text="A twin"), ctx=AGENT)
    assert _commit(store, SetCanonStatusOp(target_id="f:idea", canon_status="shelved", reason="too early"), ctx=AGENT).ok
    with LoroKBStore(path) as reopened:
        assert "f:idea" not in reopened.snapshot().nodes
        assert "f:idea" not in reopened.snapshot(QueryContext(include_rejected=True)).nodes
        shelved = reopened.snapshot(QueryContext(include_shelved=True)).nodes["f:idea"]
    assert (shelved.canon_status, shelved.disposition_reason) == ("shelved", "too early")
    assert _commit(store, SetCanonStatusOp(target_id="f:idea", canon_status="rejected"), ctx=AGENT).ok
    assert store.get_record("f:idea", _everything()).disposition_reason == "too early"
    assert _commit(store, SetCanonStatusOp(target_id="f:idea", canon_status="tentative"), ctx=AGENT).ok
    assert store.get_record("f:idea", QueryContext(include_tentative=True)).disposition_reason == ""


def test_memory_and_deliveries_can_be_shelved_with_a_reason(store) -> None:
    _put(store, Char(id="c:a", name="Ann"), Fact(id="f:m", text="x", provenance="from_memory", canon_status="tentative"))
    assert _commit(store, RecordDeliveryOp(delivery=DeliveryRecord(
        id="^d", recipient_id="c:a", channel="system_notice", summary="s"))).ok
    for target in ("f:m", "^d"):
        result = _commit(store, SetCanonStatusOp(target_id=target, canon_status="shelved", reason="later"), ctx=AGENT)
        assert result.ok, result.diagnostics
    memory = store.get_record("f:m", _everything())
    assert (memory.provenance, memory.disposition_reason) == ("from_memory", "later")
    refused = _commit(store, SetCanonStatusOp(target_id="f:m", canon_status="committed"), ctx=AGENT)
    assert _codes(refused) == {"memory-committed"} and "f:m" in refused.diagnostics[0].advice


def test_shelved_replacement_hides_nothing_and_frees_the_slot(store) -> None:
    _put(store, Fact(id="f:1", text="one"))
    assert _commit(store, SupersedeOp(target_id="f:1", replacement=Fact(id="f:2", text="two"))).ok
    assert set(store.snapshot().nodes) == {"f:2"}
    assert _commit(store, SetCanonStatusOp(target_id="f:2", canon_status="shelved")).ok
    for q in (QueryContext(), QueryContext(include_shelved=True)):
        assert "f:1" in store.snapshot(q).nodes
    assert _commit(store, SupersedeOp(target_id="f:1", replacement=Fact(id="f:3", text="three"))).ok
    revived = _commit(store, SetCanonStatusOp(target_id="f:2", canon_status="committed"))
    assert _codes(revived) == {"duplicate-successor"}


@pytest.mark.parametrize(
    ("op", "code"),
    [
        (UpsertNodeOp(node=Fact(id="f:1", text="other", mutability="invariant", provenance="text_explicit")),
         "invariant-retcon"),
        (UpsertNodeOp(node=Fact(id="f:1", text="one", provenance="text_explicit")), "invariant-retcon"),
        *((SetCanonStatusOp(target_id="f:1", canon_status=s, provenance="text_explicit"), "invariant-retcon")
          for s in ("shelved", "rejected", "tentative")),
        (SupersedeOp(target_id="f:1", replacement=Fact(id="f:2", text="two", provenance="text_explicit")),
         "invariant-retcon"),
    ],
)
def test_invariant_routes_by_commit_and_by_merge(store, op, code) -> None:
    _put(store, Fact(id="f:1", text="one", mutability="invariant", provenance="text_explicit"), ctx=EXTRACTOR)
    refused = _commit(store, op, ctx=EXTRACTOR)
    assert _codes(refused) == {code}
    # An author drafts it on a branch; an extractor may not merge that branch, the author may.
    store.create_branch("draft")
    drafted = _commit(store, op, ctx=AUTHOR.model_copy(update={"branch_id": "draft"}))
    assert drafted.ok and [d.code for d in drafted.validation.warnings if d.rule_id.startswith("R10")] == [code]
    merged = store.merge_branch("draft", commit_ctx=EXTRACTOR)
    assert not merged.ok and code in {d.code for d in merged.validation.new_errors}
    assert store.snapshot().nodes["f:1"].text == "one"
    assert store.merge_branch("draft", commit_ctx=AUTHOR).ok


def test_invariant_needs_grounding_at_promotion(store) -> None:
    draft = Fact(id="f:1", text="one", mutability="invariant", canon_status="tentative")
    _put(store, draft, ctx=AGENT)
    promote = SetCanonStatusOp(target_id="f:1", canon_status="committed")
    assert _codes(_commit(store, promote, ctx=AGENT)) == {"invariant-ungrounded"}
    grounded = promote.model_copy(update={"provenance": "text_explicit"})
    assert _commit(store, grounded, ctx=EXTRACTOR).ok


def test_an_agent_cannot_excuse_itself_from_a_contract(store) -> None:
    law = {"name": "n", "statement": "s", "provenance": "author_stated"}
    _put(
        store,
        Event(id="e:1", summary="s"),
        Constraint(id="k:tag", layer="contract", forbids_tags=("gun",), **law),
        Constraint(id="k:rule", layer="contract", **law),
    )

    def exempt(rule, **kw):
        edge = EdgeAssertion(id=f"^x_{rule[2:]}", src="e:1", rel="bound_by", dst=rule, props={"exempt": True}, **kw)
        return AssertEdgeOp(edge=edge)

    tagged = UpsertNodeOp(node=Event(id="e:1", summary="s", tags=("gun",)))
    breaks = AssertEdgeOp(edge=EdgeAssertion(id="^v", src="e:1", rel="violates", dst="k:rule"))
    for rule, act, code in (("k:tag", tagged, "forbidden-tag"), ("k:rule", breaks, "contract-breach")):
        plain = _commit(store, act, ctx=AGENT)
        assert _codes(plain) == {code}
        assert "exempts" not in plain.validation.new_errors[0].advice
        excused = _commit(store, exempt(rule), act, ctx=AGENT)
        assert _codes(excused) == {code}
        assert f"^x_{rule[2:]} exempts e:1 from {rule} only once the author" in excused.validation.new_errors[0].advice
        assert "provenance-above-ceiling" in _codes(
            _commit(store, exempt(rule, provenance="author_stated"), act, ctx=AGENT)
        )
        assert _commit(store, exempt(rule, provenance="author_stated")).ok
        assert _commit(store, act, ctx=AGENT).ok


def test_dsl_round_trips_every_field_group() -> None:
    records = (
        Char(id="c:a", name="Ann", content_rating="mature"),
        Fact(id="f:1", text="t", role="tombstone", mutability="conditional", scaffolding=True),
        Fact(id="f:2", text="t", decay_after_story=3, canon_status="shelved", disposition_reason="too \"loud\""),
        Event(id="e:1", summary="s", mentions=("c:a",), staging_pos=0, staging_mode="montage"),
        Thread(id="t:1", summary="t", commitment="promised", target_payoff_page=0, last_touched_page=1,
               needs_plant_before_page=2),
        Constraint(id="k:1", name="K", statement="s", layer="contract", forbids_tags=("gun",)),
        Group(id="g:a", name="Guild", impulse="grow", leader_id="c:a", tags=("trade",)),
        EdgeAssertion(id="^v", src="c:a", rel="violates", dst="k:1",
                      props={"waiver_ref": "f:1", "waiver_scope": "once", "cost_note": "an arm"}),
        ReaderAssertion(id="^r", target="f:1", exposure="withheld"),
    )
    text = render_dsl(records)
    parsed = parse_dsl(text)
    assert {**parsed.nodes, **parsed.edges, **parsed.reader_assertions} == {r.id: r for r in records}
    assert render_dsl(parsed) == text
    assert "reader_knows(f:1, -, reliable) ^r" in text


def test_waiver_ref_is_normalized_like_every_reference(store) -> None:
    decomposed = "f:cafe\u0301"
    _put(store, Char(id="c:a", name="Ann"), Fact(id="f:café", text="t"),
         Constraint(id="k:1", name="K", statement="s"))
    edge = EdgeAssertion(id="^v", src="c:a", rel="violates", dst="k:1", props={"waiver_ref": decomposed})
    assert edge.props["waiver_ref"] == "f:café"
    assert _commit(store, AssertEdgeOp(edge=edge), ctx=AGENT).ok


def test_committed_and_draft_passes_are_judged_apart(store) -> None:
    """A tentative waiver does not serve a committed breach, whatever drafts say."""
    _put(store, Char(id="c:a", name="Ann"), Constraint(id="k:1", name="K", statement="s"),
         Fact(id="f:w", text="w", canon_status="tentative"))
    edge = EdgeAssertion(id="^v", src="c:a", rel="violates", dst="k:1", props={"waiver_ref": "f:w"})
    refused = _commit(store, AssertEdgeOp(edge=edge))
    assert _codes(refused) == {"ref-inactive"} and "Commit f:w" in refused.diagnostics[0].advice
    assert _commit(store, AssertEdgeOp(edge=edge.model_copy(update={"canon_status": "tentative"}))).ok


def test_store_failures_carry_code_and_advice(store) -> None:
    fact = UpsertNodeOp(node=Fact(id="f:1", text="t"))
    stale = AGENT.model_copy(update={"expected_frontier": "1:1"})
    for result, code in (
        (_commit(store, fact, fact, ctx=AGENT), "duplicate-id"),
        (_commit(store, fact, ctx=stale), "frontier-conflict"),
        (_commit(store, SetCanonStatusOp(target_id="f:no", canon_status="shelved"), ctx=AGENT), "ref-missing"),
    ):
        assert not result.ok
        assert [d.code for d in result.diagnostics] == [code] and result.diagnostics[0].advice


def test_older_store_is_refused_by_version(path) -> None:
    LoroKBStore(path)
    doc = loro.LoroDoc()
    doc.import_(path.read_bytes())
    assert doc.get_map("meta").get_value()["schema_version"] == STORE_SCHEMA_VERSION == "0.7.0"
    doc.get_map("meta").insert("schema_version", "0.5.0")
    doc.commit()
    path.write_bytes(doc.export(loro.ExportMode.Snapshot()))
    with pytest.raises(ValueError, match="0.5.0.*0.7.0"):
        LoroKBStore(path)


def test_advice_does_not_loop_under_agent_trust_ceiling(store) -> None:
    _put(
        store,
        Char(id="c:ann", name="Ann", provenance="author_stated"),
        Fact(id="f:mem", text="A vague memory", provenance="from_memory", canon_status="tentative"),
    )

    # Editing an existing author_stated record as an agent cannot succeed by lowering provenance.
    edit_authored = _commit(
        store,
        UpsertNodeOp(node=Char(id="c:ann", name="Ann", motive="Revenge", provenance="author_stated")),
        ctx=AGENT,
    )
    assert _codes(edit_authored) == {"provenance-above-ceiling"}
    assert "Leave c:ann as it is" in edit_authored.validation.new_errors[0].advice
    assert "Set provenance" not in edit_authored.validation.new_errors[0].advice

    # A brand-new record above ceiling still tells the agent to lower provenance.
    new_authored = _commit(
        store,
        UpsertNodeOp(node=Char(id="c:bo", name="Bo", provenance="author_stated")),
        ctx=AGENT,
    )
    assert _codes(new_authored) == {"provenance-above-ceiling"}
    assert "Set provenance on c:bo to model_inferred or lower" in new_authored.validation.new_errors[0].advice

    # Replacing a from_memory record under an agent ceiling must not advise setting text_explicit/author_stated.
    edit_mem_agent = _commit(
        store,
        UpsertNodeOp(node=Fact(id="f:mem", text="Sharper memory", provenance="model_inferred", canon_status="tentative")),
        ctx=AGENT,
    )
    assert _codes(edit_mem_agent) == {"memory-replaced-ungrounded"}
    assert "Leave f:mem as tentative" in edit_mem_agent.validation.new_errors[0].advice
    assert "Set provenance" not in edit_mem_agent.validation.new_errors[0].advice

    # A caller with text_explicit ceiling still gets the actionable grounding advice.
    grounded_ctx = CommitContext(max_provenance="text_explicit")
    edit_mem_grounded = _commit(
        store,
        UpsertNodeOp(node=Fact(id="f:mem", text="Sharper memory", provenance="model_inferred", canon_status="tentative")),
        ctx=grounded_ctx,
    )
    assert _codes(edit_mem_grounded) == {"memory-replaced-ungrounded"}
    assert "Set provenance on f:mem to text_explicit" in edit_mem_grounded.validation.new_errors[0].advice

    # Committing a from_memory record via SetCanonStatusOp under agent ceiling must not advise grounded provenance.
    commit_mem_agent = _commit(
        store,
        SetCanonStatusOp(target_id="f:mem", canon_status="committed", provenance="model_inferred"),
        ctx=AGENT,
    )
    assert _codes(commit_mem_agent) == {"memory-committed"}
    assert "Leave f:mem as tentative" in commit_mem_agent.validation.new_errors[0].advice
    assert "Set provenance" not in commit_mem_agent.validation.new_errors[0].advice

    commit_mem_author = _commit(
        store,
        SetCanonStatusOp(target_id="f:mem", canon_status="committed", provenance="model_inferred"),
        ctx=AUTHOR,
    )
    assert _codes(commit_mem_author) == {"memory-committed"}
    assert "Set provenance on the set_canon_status op for f:mem to text_explicit or author_stated" in (
        commit_mem_author.validation.new_errors[0].advice
    )


def test_store_files_must_be_named_loro(tmp_path) -> None:
    for use in (LoroKBStore, service.open_store):
        with pytest.raises(ValueError, match=r"\*\.loro"):
            use(tmp_path / "main.kb")
    assert list(tmp_path.iterdir()) == []


def _ops(*ops):
    return WriteOpBatch(ops=ops)


def test_from_memory_is_never_canon_without_grounding(store):
    with pytest.raises(ValidationError, match="from_memory"):
        Fact(id="f:m", text="Ships need tar.", provenance="from_memory")
    memory = Fact(id="f:m", text="Ships need tar.", provenance="from_memory", canon_status="tentative")
    assert store.commit(_ops(UpsertNodeOp(node=memory)), CommitContext()).ok

    def commit(status, provenance):
        return store.commit(
            _ops(SetCanonStatusOp(target_id="f:m", canon_status=status, provenance=provenance)), AUTHOR
        )

    laundered = memory.model_copy(update={"provenance": "model_inferred"})
    assert not commit("committed", "model_inferred").ok
    assert not store.commit(_ops(UpsertNodeOp(node=laundered)), CommitContext()).ok
    assert commit("rejected", "model_inferred").ok
    assert not commit("committed", "model_inferred").ok
    assert commit("committed", "text_explicit").ok


@pytest.mark.parametrize("status", ["planted", "open", "advanced", "resolved", "refuted", "parked", "blocked"])
def test_thread_status_roundtrip(status):
    thread = Thread(id="t:1", summary="q", status=status, closed_by=("e:1",), closure_note="proof")
    assert parse_dsl(render_dsl([thread])).nodes[thread.id] == thread


@pytest.mark.parametrize(
    "build",
    [
        lambda: EdgeAssertion(id="^c", src="p:a", rel="connected_to", dst="p:b", props={"door": "none"}),
        lambda: EdgeAssertion(id="^c", src="p:a", rel="connected_to", dst="p:b", props={"travel_time": -1}),
        lambda: EdgeAssertion(id="^r", src="c:a", rel="relates_to", dst="c:b", props={"warmth": 3}),
        lambda: EdgeAssertion(id="^m", src="c:a", rel="member_of", dst="g:a", props={"covert": 1}),
        lambda: ProjectionKey(branch_id="main", frontier="1:1", projection_mode="pov"),
        lambda: ProjectionKey(branch_id="main", frontier="1:1", projection_mode="author", pov_char_id="c:a"),
        lambda: ProjectionKey(branch_id="main", frontier="1:1", projection_mode="reader"),
    ],
)
def test_invalid_values_are_rejected(build):
    with pytest.raises(ValidationError):
        build()


def test_withheld_reader_assertion_is_not_a_disclosure(store):
    assert store.commit(
        _ops(
            UpsertNodeOp(node=Fact(id="f:a", text="t")),
            AssertReaderKnowledgeOp(
                assertion=ReaderAssertion(id="^r", target="f:a", exposure="withheld", revealed_at_page=1)
            ),
        ), CommitContext()
    ).ok
    assert "^r" in store.snapshot().reader_assertions
    assert not store.snapshot(QueryContext(as_of_page=9)).reader_assertions
    assert not reader_knows(store).reader_assertions


def test_only_grounded_replacement_can_supersede_memory(store):
    memory = Fact(id="f:m", text="Rumor", provenance="from_memory", canon_status="tentative")
    assert store.commit(_ops(UpsertNodeOp(node=memory)), CommitContext()).ok
    new = Fact(id="f:new", text="Confirmed")
    result = store.commit(_ops(SupersedeOp(target_id=memory.id, replacement=new)), CommitContext())
    assert not result.ok
    assert "E1_TRUST_VIOLATION" in {d.rule_id for d in result.diagnostics}
    grounded = new.model_copy(update={"provenance": "text_explicit"})
    assert store.commit(
        _ops(SupersedeOp(target_id=memory.id, replacement=grounded)), AUTHOR
    ).ok
    assert store.snapshot().nodes[new.id].supersedes == memory.id
    assert set(store.snapshot(QueryContext(include_tentative=True)).nodes) == {new.id}
