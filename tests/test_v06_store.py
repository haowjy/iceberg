"""Schema 0.6.0 behaviour driven through real `.loro` files: commits, merges, reloads and reads."""

from __future__ import annotations

import json
import subprocess

import loro
import pytest

from iceberg import (
    AssertEdgeOp,
    CommitContext,
    Constraint,
    LoroKBStore,
    QueryContext,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SupersedeOp,
    UpsertNodeOp,
    WriteOpBatch,
    export_write_op_schema,
)
from iceberg.clusters.index import project_graph
from iceberg.dsl import DSLParseError, dsl_to_op_batch, parse_dsl, render_dsl, render_record
from iceberg.projection_types import ProjectionKey
from iceberg.schema import Char, DeliveryRecord, EdgeAssertion, Event, Fact, Thread
from iceberg.store import STORE_SCHEMA_VERSION

AUTHOR = CommitContext(
    max_provenance="author_stated",
    allow_trust_override=True,
    allow_formal_spec_write=True,
    allow_anachrony_exemption=True,
)
EXTRACTOR = CommitContext(max_provenance="text_explicit")
AGENT = CommitContext()
LOCK = {"ch1:0:3": "aa"}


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
    key = ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode="author")
    assert project_graph(store, key).history == {"f:1": "superseded", "f:2": "shelved"}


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


def _lock(**kw):
    # model_inferred: only the lock, not provenance, stands between an agent and this record.
    return Constraint(**{"id": "k:1", "name": "Ann speaks for herself", "statement": "s", "layer": "contract",
                         "forbids_tags": ("speak_for:c:a",), **kw})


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


def test_locked_hashes_are_the_authors_alone(store) -> None:
    assert _codes(_commit(store, UpsertNodeOp(node=_lock(locked_hashes=LOCK)), ctx=AGENT)) == {"author-only-field-changed"}
    _put(store, _lock(locked_hashes=LOCK))

    def locks():
        return store.snapshot().nodes["k:1"].locked_hashes

    # Leaving the hashes out never clears them, whoever writes.
    for ctx in (AGENT, AUTHOR):
        _put(store, _lock(description="edited"), ctx=ctx)
        assert locks() == LOCK
    _put(store, _lock(locked_hashes={}), ctx=AGENT)
    assert locks() == LOCK
    for op in (
        UpsertNodeOp(node=_lock(locked_hashes={"ch1:0:3": "bb"})),
        UpsertNodeOp(node=_lock(forbids_tags=())),
        UpsertNodeOp(node=_lock(layer="norm")),
        UpsertNodeOp(node=_lock(rigor="soft")),
        SetCanonStatusOp(target_id="k:1", canon_status="shelved"),
        SupersedeOp(target_id="k:1", replacement=_lock(id="k:2")),
    ):
        refused = _commit(store, op, ctx=AGENT)
        assert _codes(refused) & {"author-only-field-changed", "author-only-status-changed", "author-only-superseded"}
        assert all(d.advice for d in refused.diagnostics)
    store.create_branch("draft")
    draft = AUTHOR.model_copy(update={"branch_id": "draft"})
    assert _commit(store, UpsertNodeOp(node=_lock(locked_hashes={"ch1:0:3": "cc"})), ctx=draft).ok
    assert not store.merge_branch("draft", commit_ctx=AGENT).ok
    assert store.merge_branch("draft", commit_ctx=AUTHOR).ok
    assert locks() == {"ch1:0:3": "cc"}
    _put(store, _lock(locked_hashes={}))
    assert locks() == {}


def test_dsl_round_trips_new_fields_but_never_locks(store) -> None:
    records = (
        Char(id="c:a", name="Ann", content_rating="mature"),
        Fact(id="f:1", text="t", role="tombstone", mutability="conditional", scaffolding=True),
        Fact(id="f:2", text="t", decay_after_story=3, canon_status="shelved", disposition_reason="too \"loud\""),
        Event(id="e:1", summary="s", mentions=("c:a",), staging_pos=0, staging_mode="montage"),
        Thread(id="t:1", summary="t", commitment="promised", target_payoff_page=0, last_touched_page=1,
               needs_plant_before_page=2),
        _lock(),
        EdgeAssertion(id="^v", src="c:a", rel="violates", dst="k:1",
                      props={"waiver_ref": "f:1", "waiver_scope": "once", "cost_note": "an arm"}),
    )
    text = render_dsl(records)
    parsed = parse_dsl(text)
    assert {**parsed.nodes, **parsed.edges} == {r.id: r for r in records}
    assert render_dsl(parsed) == text
    assert "locked_hashes" not in render_record(_lock(locked_hashes=LOCK))
    with pytest.raises(DSLParseError, match="locked_hashes"):
        parse_dsl(':: k:1 [Constraint committed] {"name":"K","statement":"s","locked_hashes":{}}')
    # An author who exports DSL, edits and applies it keeps the locks.
    _put(store, _lock(locked_hashes=LOCK))
    assert store.commit(dsl_to_op_batch(render_dsl(store.snapshot())), AUTHOR).ok
    assert store.snapshot().nodes["k:1"].locked_hashes == LOCK


def test_model_schema_offers_new_fields_but_not_author_only_ones() -> None:
    schema = export_write_op_schema()
    assert "locked_hashes" not in json.dumps(schema) and "formal_spec" not in json.dumps(schema)
    defs = schema["$defs"]
    assert "reason" in defs["SetCanonStatusOp"]["properties"]
    assert "shelved" in defs["SetCanonStatusOp"]["properties"]["canon_status"]["enum"]
    assert {"commitment", "needs_plant_before_page"} <= defs["Thread"]["properties"].keys()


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
    assert doc.get_map("meta").get_value()["schema_version"] == STORE_SCHEMA_VERSION == "0.6.0"
    doc.get_map("meta").insert("schema_version", "0.5.0")
    doc.commit()
    path.write_bytes(doc.export(loro.ExportMode.Snapshot()))
    with pytest.raises(ValueError, match="0.5.0.*0.6.0"):
        LoroKBStore(path)


def test_init_force_only_deletes_target_kb_branches(tmp_path) -> None:
    from iceberg import service

    main_kb = tmp_path / "main.loro"
    side_kb = tmp_path / "side.loro"
    service.init_kb(main_kb)
    service.create_kb_branch(service.open_store(main_kb), "b1")
    service.init_kb(side_kb)
    service.create_kb_branch(service.open_store(side_kb), "s1")
    assert (tmp_path / "branches" / "b1.loro").is_file()
    assert (tmp_path / "side.branches" / "s1.loro").is_file()

    # Re-initializing side.loro must remove side.branches/ and leave main.loro's branches/ intact.
    service.init_kb(side_kb, force=True)
    assert not (tmp_path / "side.branches").exists()
    assert (tmp_path / "branches" / "b1.loro").is_file()
    assert {b["branch_id"] for b in service.open_store(main_kb).list_branches()} == {"main", "b1"}
    assert {b["branch_id"] for b in service.open_store(side_kb).list_branches()} == {"main"}

    # Re-initializing main.loro must remove branches/ and leave side.loro's side.branches/ intact.
    service.create_kb_branch(service.open_store(side_kb), "s2")
    service.init_kb(main_kb, force=True)
    assert not (tmp_path / "branches").exists()
    assert (tmp_path / "side.branches" / "s2.loro").is_file()
    assert {b["branch_id"] for b in service.open_store(side_kb).list_branches()} == {"main", "s2"}
    assert {b["branch_id"] for b in service.open_store(main_kb).list_branches()} == {"main"}


@pytest.mark.parametrize("stray", ["another project's", "unreadable"])
def test_init_force_keeps_branch_files_that_are_not_the_stores_own(tmp_path, stray) -> None:
    from iceberg import service

    path, file = tmp_path / "main.loro", tmp_path / "branches/draft.loro"
    LoroKBStore(path).create_branch("draft")
    if stray == "unreadable":
        file.write_bytes(b"not a store")
    else:
        path.unlink()
    LoroKBStore(path).create_branch("own")
    before = {p: p.read_bytes() for p in (path, file, tmp_path / "branches/own.loro")}
    with pytest.raises(service.IcebergServiceError, match="draft.loro") as refused:
        service.init_kb(path, force=True)
    assert refused.value.advice and {p: p.read_bytes() for p in before} == before
    file.unlink()
    (tmp_path / "branches/own.loro.tmp.1.2").write_bytes(b"left by a killed write")
    assert service.init_kb(path, force=True)["ok"] and not file.parent.exists()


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


def test_import_service_refuses_a_stale_frontier(tmp_path) -> None:
    from iceberg import service
    from iceberg.errors import IcebergValidationError

    store = LoroKBStore(tmp_path / "main.loro")
    seen = store.head_frontier()
    (tmp_path / "copy.loro").write_bytes(store.export_loro_bytes())
    copy = LoroKBStore(tmp_path / "copy.loro")
    _put(copy, Fact(id="f:copy", text="From the copy"))
    _put(store, Fact(id="f:here", text="Written since"))
    ctx = AUTHOR.model_copy(update={"expected_frontier": seen})
    with pytest.raises(IcebergValidationError) as refused:
        service.import_kb(store, copy.path, commit_ctx=ctx)
    assert refused.value.payload["conflict"] and refused.value.payload["format"] == "loro"
    assert set(store.snapshot().nodes) == {"f:here"}


@pytest.mark.parametrize("fmt", ["loro", "jsonl", "dsl"])
def test_import_refuses_a_context_for_another_branch(tmp_path, fmt) -> None:
    from iceberg import service

    store = LoroKBStore(tmp_path / "main.loro")
    store.create_branch("draft")
    (tmp_path / "copy.loro").write_bytes(store.export_loro_bytes())
    copy = LoroKBStore(tmp_path / "copy.loro")
    _put(copy, Fact(id="f:new", text="New"))
    data = service.export_kb(copy, fmt=fmt)
    file = tmp_path / f"in.{fmt}"
    file.write_bytes(data if isinstance(data, bytes) else data.encode())
    heads = [store.head_frontier(b) for b in ("main", "draft")]
    with pytest.raises(service.IcebergServiceError, match="main.*draft"):
        service.import_kb(store, file, branch="draft", commit_ctx=AUTHOR)
    assert [store.head_frontier(b) for b in ("main", "draft")] == heads
    ctx = AUTHOR.model_copy(update={"branch_id": "draft"})
    assert service.import_kb(store, file, branch="draft", commit_ctx=ctx)["branch_id"] == "draft"
    assert store.head_frontier() == heads[0] and "f:new" in store.raw_maps("draft")["nodes"]


def test_no_service_write_takes_a_context_for_another_branch(store) -> None:
    import inspect

    from iceberg import service

    _put(store, Fact(id="f:k", text="t", scaffolding=True), Char(id="c:a", name="Ann"))
    store.create_branch("draft")
    args = {
        "import_kb": (__file__,),
        "merge_kb_branch": ("draft",),
        "upsert_node": ("f:k",),
        "assert_edge": ("f:k", "about", "c:a"),
        "assert_belief": ("c:a", "knows_true", "f:k"),
        "record_delivery": ("c:a", "audible_speech"),
        "assert_reader": ("f:k",),
        "assert_signal": ("dread", 0.5),
        "retract_record": ("f:k",),
        "shelve_record": ("f:k",),
        "revive_record": ("f:k",),
        "dismantle_scaffolding": ("f:k",),
        "supersede_record": ("f:k",),
        "apply_batch": (":: f:new [Fact committed] {\"text\":\"t\"}",),
    }
    takes_both = {
        name for name, f in inspect.getmembers(service, inspect.isfunction)
        if not name.startswith("_") and "commit_ctx" in inspect.signature(f).parameters
    }
    assert takes_both == args.keys()
    more = {"assert_belief": {"acquisition": "observed"}, "record_delivery": {"summary": "s"}}
    heads = [store.head_frontier(b) for b in ("main", "draft")]
    for name, given in args.items():
        write = getattr(service, name)
        branch = "into_branch" if name == "merge_kb_branch" else "branch"
        with pytest.raises(service.IcebergServiceError, match="main.*draft"):
            write(store, *given, **more.get(name, {}), **{branch: "draft"}, commit_ctx=AUTHOR)
    assert [store.head_frontier(b) for b in ("main", "draft")] == heads


def test_store_files_must_be_named_loro(tmp_path) -> None:
    from iceberg import service
    from iceberg.errors import describe
    from iceberg.store import StoreNameError

    def refusal(path):
        for use in (LoroKBStore, service.open_store, lambda p: service.init_kb(p, force=True)):
            with pytest.raises(StoreNameError) as exc:
                use(path)
        code, payload = describe(exc.value)
        assert code == 1 and payload["advice"] in str(exc.value)
        return payload["advice"]

    assert refusal(tmp_path / "new") == f"Use {tmp_path / 'new.loro'}"
    assert list(tmp_path.iterdir()) == []

    # A store and branch from before the extension was required.
    made = LoroKBStore(tmp_path / "main-old.loro")
    made.create_branch("draft")
    old = tmp_path / "main.kb"
    made.path.rename(old)
    (tmp_path / "main-old.branches").rename(tmp_path / "main.branches")
    before = old.read_bytes()
    advice = refusal(old)
    assert old.read_bytes() == before and (tmp_path / "main.branches/draft.loro").is_file()
    subprocess.run(advice.removeprefix("Rename it: "), shell=True, check=True)
    renamed = service.open_store(tmp_path / "main.loro")
    assert renamed.head_frontier("draft")

    # `foo.kb` shares `foo.branches` with `foo.loro`, so a rename would replace one of them.
    LoroKBStore(tmp_path / "foo.loro")
    (tmp_path / "foo.kb").write_bytes(before)
    assert "folder of its own" in refusal(tmp_path / "foo.kb") and "mv" not in refusal(tmp_path / "foo.kb")
