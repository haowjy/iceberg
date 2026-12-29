"""Formal-spec ownership, provenance, and thread and projection schema rules."""

from __future__ import annotations

import json

import pytest
from pydantic import ValidationError

from iceberg import (
    AssertReaderKnowledgeOp,
    CommitContext,
    Constraint,
    EdgeAssertion,
    Fact,
    FormalRuleSpec,
    MemoryKBStore,
    Group,
    ParsedDSL,
    ProjectionKey,
    GroundedSpanDTO,
    QueryContext,
    ReaderAssertion,
    SetCanonStatusOp,
    SetFormalSpecOp,
    SupersedeOp,
    Thread,
    UpsertNodeOp,
    WriteOpBatch,
    export_write_op_schema,
    parse_dsl,
    reader_knows,
    render_dsl,
)

AUTHOR = CommitContext(max_provenance="author_stated")
TRUSTED = CommitContext(max_provenance="author_stated", allow_formal_spec_write=True)
SPEC = FormalRuleSpec(
    template_id="magic.cost",
    template_version="1",
    slot_bindings={"cost": 5, "who": ["c:a"]},
    confirmed_dep_hashes={"k:oath": "aa"},
    confirmed_rule_sha256="bb",
    plain_english_gloss="GLOSS-SENTINEL",
    state="active",
    proposed_by="author",
    confirmed_at_frontier="1:1",
)
OATH = Constraint(id="k:oath", name="Oath", statement="Magic costs blood.")


def _batch(*ops) -> WriteOpBatch:
    return WriteOpBatch(ops=ops)


@pytest.fixture
def store():
    with MemoryKBStore() as st:
        yield st


@pytest.fixture
def ruled(store):
    assert store.commit(_batch(UpsertNodeOp(node=OATH)), TRUSTED).ok
    assert store.commit(_batch(SetFormalSpecOp(target_id=OATH.id, formal_spec=SPEC)), TRUSTED).ok
    return store


def _spec(store: MemoryKBStore, rid: str = "k:oath") -> FormalRuleSpec | None:
    return store.snapshot().nodes[rid].formal_spec


def test_prose_edit_preserves_formal_spec(ruled):
    assert ruled.commit(_batch(UpsertNodeOp(node=OATH.model_copy(update={"statement": "Magic costs years."}))), CommitContext()).ok
    assert ruled.snapshot().nodes["k:oath"].statement == "Magic costs years."
    assert _spec(ruled) == SPEC


@pytest.mark.parametrize(
    "op",
    [
        UpsertNodeOp(node=OATH.model_copy(update={"formal_spec": SPEC.model_copy(update={"state": "suspended"})})),
        UpsertNodeOp(node=OATH.model_copy(update={"id": "k:new", "formal_spec": SPEC})),
        SetFormalSpecOp(target_id="k:oath", formal_spec=SPEC.model_copy(update={"state": "suspended"})),
        SetFormalSpecOp(target_id="k:oath", formal_spec=None),
    ],
)
def test_untrusted_formal_spec_write_is_denied(ruled, op):
    result = ruled.commit(_batch(op), AUTHOR)
    assert not result.ok
    assert "E1_TRUST_VIOLATION" in {d.rule_id for d in result.diagnostics}
    assert _spec(ruled) == SPEC


def test_trusted_caller_sets_suspends_and_clears(ruled):
    suspended = SPEC.model_copy(update={"state": "suspended"})
    for value in (suspended, None, SPEC):
        assert ruled.commit(_batch(SetFormalSpecOp(target_id="k:oath", formal_spec=value)), TRUSTED).ok
        assert _spec(ruled) == value


def test_supersede_resets_formal_spec(ruled):
    successor = OATH.model_copy(update={"id": "k:oath2"})
    assert ruled.commit(_batch(SupersedeOp(target_id="k:oath", replacement=successor)), TRUSTED).ok
    assert _spec(ruled, "k:oath2") is None
    with pytest.raises(ValidationError, match="formal_spec=None"):
        SupersedeOp(target_id="k:oath", replacement=successor.model_copy(update={"formal_spec": SPEC}))


def test_formal_spec_stays_out_of_model_surfaces(ruled):
    snap = ruled.snapshot()
    for surface in (
        render_dsl(snap),
        json.dumps(export_write_op_schema()),
    ):
        assert "GLOSS-SENTINEL" not in surface
        assert "formal_spec" not in surface.lower()
        assert "FormalRuleSpec" not in surface
    assert "GLOSS-SENTINEL" in ruled.export_jsonl()


def test_from_memory_is_never_canon_without_grounding(store):
    with pytest.raises(ValidationError, match="from_memory"):
        Fact(id="f:m", text="Ships need tar.", provenance="from_memory")
    memory = Fact(id="f:m", text="Ships need tar.", provenance="from_memory", canon_status="tentative")
    assert store.commit(_batch(UpsertNodeOp(node=memory)), CommitContext()).ok

    def commit(status, provenance):
        return store.commit(
            _batch(SetCanonStatusOp(target_id="f:m", canon_status=status, provenance=provenance)), AUTHOR
        )

    laundered = memory.model_copy(update={"provenance": "model_inferred"})
    assert not commit("committed", "model_inferred").ok
    assert not store.commit(_batch(UpsertNodeOp(node=laundered)), CommitContext()).ok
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
        lambda: FormalRuleSpec.model_validate({**SPEC.model_dump(), "confirmed_at_frontier": None}),
        lambda: ProjectionKey(branch_id="main", frontier="1:1", projection_mode="pov"),
        lambda: ProjectionKey(branch_id="main", frontier="1:1", projection_mode="author", pov_char_id="c:a"),
        lambda: ProjectionKey(branch_id="main", frontier="1:1", projection_mode="reader"),
        lambda: GroundedSpanDTO(record_id="f:a", span_status="verified", plain_english_why="w"),
        lambda: GroundedSpanDTO(record_id="f:a", span_status="inferred_no_quote", doc_id="d", plain_english_why="w"),
    ],
)
def test_invalid_values_are_rejected(build):
    with pytest.raises(ValidationError):
        build()


def test_dsl_roundtrips_new_kinds_and_withheld_page():
    records = [
        Group(id="g:a", name="Guild", impulse="grow", leader_id="c:a", tags=("trade",)),
        OATH.model_copy(update={"locked_hashes": {"a": "b"}, "forbids_tags": ("gun",)}),
        Thread(id="t:1", summary="q", status="blocked", closed_by=("e:1",)),
    ]
    withheld = ReaderAssertion(id="^r", target="f:a", exposure="withheld")
    text = render_dsl([*records, withheld])
    assert "reader_knows(f:a, -, reliable) ^r" in text
    records[1] = records[1].model_copy(update={"locked_hashes": {}})
    assert parse_dsl(text) == ParsedDSL({r.id: r for r in records}, {}, {}, {}, {"^r": withheld})


def test_withheld_reader_assertion_is_not_a_disclosure(store):
    assert store.commit(
        _batch(
            UpsertNodeOp(node=Fact(id="f:a", text="t")),
            AssertReaderKnowledgeOp(
                assertion=ReaderAssertion(id="^r", target="f:a", exposure="withheld", revealed_at_page=1)
            ),
        ), CommitContext()
    ).ok
    assert "^r" in store.snapshot().reader_assertions
    assert not store.snapshot(QueryContext(as_of_page=9)).reader_assertions
    assert not reader_knows(store).reader_assertions


def test_untrusted_roundtrip_preserves_an_unchanged_spec(ruled):
    result = ruled.commit(_batch(UpsertNodeOp(node=ruled.snapshot().nodes["k:oath"])), CommitContext())
    assert result.ok
    assert _spec(ruled) == SPEC


def test_supersession_cannot_repurpose_a_formalized_constraint(ruled):
    other = OATH.model_copy(update={"id": "k:other"})
    assert ruled.commit(_batch(UpsertNodeOp(node=other)), CommitContext()).ok
    for op in (
        SupersedeOp(target_id=other.id, replacement=OATH),
        UpsertNodeOp(node=OATH.model_copy(update={"supersedes": other.id})),
    ):
        result = ruled.commit(_batch(op), CommitContext())
        assert not result.ok
        assert "E1_TRUST_VIOLATION" in {d.rule_id for d in result.diagnostics}
    assert _spec(ruled) == SPEC
    assert other.id in ruled.snapshot().nodes


def test_only_grounded_replacement_can_supersede_memory(store):
    memory = Fact(id="f:m", text="Rumor", provenance="from_memory", canon_status="tentative")
    assert store.commit(_batch(UpsertNodeOp(node=memory)), CommitContext()).ok
    new = Fact(id="f:new", text="Confirmed")
    result = store.commit(_batch(SupersedeOp(target_id=memory.id, replacement=new)), CommitContext())
    assert not result.ok
    assert "E1_TRUST_VIOLATION" in {d.rule_id for d in result.diagnostics}
    grounded = new.model_copy(update={"provenance": "text_explicit"})
    assert store.commit(
        _batch(SupersedeOp(target_id=memory.id, replacement=grounded)), AUTHOR
    ).ok
    assert store.snapshot().nodes[new.id].supersedes == memory.id
    assert set(store.snapshot(QueryContext(include_tentative=True)).nodes) == {new.id}
