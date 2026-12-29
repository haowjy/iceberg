"""Store contract, including real Loro peers and independent local processes."""

import json
import multiprocessing
import os
import shutil
import subprocess
from concurrent.futures import ProcessPoolExecutor

import loro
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
    FormalRuleSpec,
    LoroKBStore,
    MemoryKBStore,
    Place,
    QueryContext,
    ReaderAssertion,
    RecordDeliveryOp,
    SetCanonStatusOp,
    SetFormalSpecOp,
    SignalAssertion,
    SourceSpan,
    SupersedeOp,
    UpsertNodeOp,
    WriteOpBatch,
)
from iceberg.store import (
    MAP_NAMES,
    deserialize_record,
    format_frontiers,
    parse_frontiers,
    serialize_record,
)


@pytest.fixture(params=["memory", "loro"])
def store(request, tmp_path):
    with MemoryKBStore() if request.param == "memory" else LoroKBStore(tmp_path / "main.loro") as kb:
        yield kb


def fact(rid, text="雪", **kw):
    return UpsertNodeOp(node=Fact(id=rid, text=text, **kw))


def write(store, *ops, **ctx):
    return store.commit(WriteOpBatch(ops=ops), CommitContext(**ctx))


def reject(store, rule, *ops, **ctx):
    head, before = store.head_frontier(), store.raw_maps()
    result = write(store, *ops, **ctx)
    assert not result.ok and result.frontier == head == store.head_frontier()
    assert rule in {d.rule_id for d in result.validation.new_errors}, result
    assert store.raw_maps() == before
    return result


def peer(store):
    doc = loro.LoroDoc()
    doc.import_(store.export_loro_bytes())
    return doc


def test_frontier_codec():
    assert format_frontiers(loro.LoroDoc().oplog_frontiers) == ""
    assert format_frontiers(parse_frontiers("")) == ""
    assert (
        format_frontiers(parse_frontiers("11:8,2:30,18446744073709551614:0"))
        == "2:30,11:8,18446744073709551614:0"
    )
    for bad in ("2", "-1:23", "2:2,2:3", "xy:0", "1:3,", "1:99999999999"):
        with pytest.raises(ValueError):
            parse_frontiers(bad)


def test_history_cas_and_export(store):
    start = store.head_frontier()
    first = write(store, fact("f:b"), fact("f:a"), expected_frontier=start)
    assert first.ok and first.frontier != start
    assert write(store, fact("f:b", "later")).ok
    assert reject(store, "FRONTIER_CONFLICT", fact("f:c"), expected_frontier=first.frontier).conflict
    assert store.snapshot(QueryContext(as_of_frontier=start)).nodes == {}
    assert store.snapshot(QueryContext(as_of_frontier=first.frontier)).nodes["f:b"].text == "雪"
    assert store.snapshot().nodes["f:b"].text == "later"
    if isinstance(store, MemoryKBStore):
        assert (start, first.frontier, store.head_frontier()) == ("0:0", "0:1", "0:2")
    with pytest.raises(ValueError):
        store.raw_maps(as_of_frontier="0:9999999")
    raw = store.raw_maps(as_of_frontier=first.frontier)
    assert tuple(raw) == MAP_NAMES
    assert raw["nodes"]["f:b"] == serialize_record(fact("f:b").node)
    lines = store.export_jsonl(as_of_frontier=first.frontier).splitlines()
    assert [deserialize_record("nodes", s).id for s in lines] == ["f:a", "f:b"]
    assert '"text":"雪"' in lines[0]
    raw["nodes"].clear()
    assert len(store.raw_maps(as_of_frontier=first.frontier)["nodes"]) == 2


def test_status_and_lineage(store):
    assert write(store, fact("f:a"), fact("f:d", canon_status="hypothetical")).ok
    replace = SupersedeOp(target_id="f:a", replacement=fact("f:b").node)
    assert write(store, replace).ok
    assert set(store.snapshot().nodes) == {"f:b"}
    assert store.snapshot().nodes["f:b"].supersedes == "f:a"
    assert len(store.snapshot(QueryContext(include_superseded=True, include_hypothetical=True)).nodes) == 3
    reject(store, "R9_DUPLICATE_SUCCESSOR", fact("f:c", supersedes="f:a"))
    reject(store, "R9_SUPERSESSION_CYCLE", fact("f:a", supersedes="f:b"))
    assert write(store, SetCanonStatusOp(target_id="f:b", canon_status="rejected")).ok
    assert set(store.snapshot().nodes) == {"f:a"}
    assert "f:b" in store.snapshot(QueryContext(include_rejected=True)).nodes
    reject(store, "R1_DANGLING_REF", SupersedeOp(target_id="f:missing", replacement=fact("f:c").node))
    reject(store, "R1_DANGLING_REF", SetCanonStatusOp(target_id="f:missing", canon_status="tentative"))


def test_formal_spec(store):
    law = Constraint(id="k:law", name="Law", statement="No trespass")
    assert write(store, UpsertNodeOp(node=law), fact("f:old")).ok
    spec = FormalRuleSpec(
        template_id="law",
        template_version="1",
        slot_bindings={},
        confirmed_dep_hashes={},
        confirmed_rule_sha256="hash",
        plain_english_gloss="rule",
        state="active",
        proposed_by="author",
        confirmed_at_frontier=store.head_frontier(),
    )
    set_spec = SetFormalSpecOp(target_id=law.id, formal_spec=spec)
    reject(store, "E1_TRUST_VIOLATION", set_spec)
    reject(
        store,
        "R1_DANGLING_REF",
        SetFormalSpecOp(target_id="f:old", formal_spec=spec),
        allow_formal_spec_write=True,
    )
    assert write(store, set_spec, allow_formal_spec_write=True).ok
    assert write(store, UpsertNodeOp(node=law.model_copy(update={"name": "Renamed"}))).ok
    assert store.snapshot().nodes[law.id].formal_spec == spec
    reject(store, "E1_TRUST_VIOLATION", SetCanonStatusOp(target_id=law.id, canon_status="rejected"))
    reject(store, "E1_TRUST_VIOLATION", SupersedeOp(target_id=law.id, replacement=fact("f:new").node))
    reject(store, "E1_TRUST_VIOLATION", SupersedeOp(target_id="f:old", replacement=law))
    assert write(store, SetFormalSpecOp(target_id=law.id, formal_spec=None), allow_formal_spec_write=True).ok
    assert store.snapshot().nodes[law.id].formal_spec is None


def test_envelope_atomicity(store):
    assert write(store, fact("f:x"), fact("f:m", provenance="from_memory", canon_status="tentative")).ok
    reject(store, "E1_TRUST_VIOLATION", SetCanonStatusOp(target_id="f:m", canon_status="committed"))
    assert write(
        store,
        SetCanonStatusOp(target_id="f:m", canon_status="committed", provenance="text_explicit"),
        max_provenance="text_explicit",
    ).ok
    reject(store, "E1_TRUST_VIOLATION", fact("f:m"))
    reject(store, "E2_INVALID_SPAN", fact("f:x", spans=(SourceSpan(doc_id="a"),)))
    reject(store, "E3_INVALID_INTERVAL", fact("f:x", valid_from_story=4, valid_until_story=4))
    reject(store, "E4_KIND_IMMUTABILITY", UpsertNodeOp(node=Char(id="f:x", name="Changed")))
    reject(store, "DUPLICATE_ID", fact("f:y"), fact("f:y"))
    result = reject(
        store,
        "R1_DANGLING_REF",
        fact("f:y"),
        UpsertNodeOp(node=Event(id="e:a", summary="Missing", location_id="p:missing")),
    )
    assert result.diagnostics[0].op_index == 1


def test_story_time_and_evidence(store):
    delivery = DeliveryRecord(
        id="^d",
        recipient_id="c:a",
        channel="private_speech",
        speech="News",
        summary="News",
        fact_id="f:a",
        event_id="e:a",
        t_story=2,
    )
    assert write(
        store,
        fact("f:a", valid_until_story=5),
        UpsertNodeOp(node=Char(id="c:a", name="A")),
        UpsertNodeOp(node=Place(id="p:a", name="A")),
        UpsertNodeOp(node=Event(id="e:a", summary="Arrive", t_story=2, t_page=4, actors=("c:a",))),
        AssertEdgeOp(edge=EdgeAssertion(id="^loc", src="c:a", rel="located_at", dst="p:a", valid_from_story=2)),
        RecordDeliveryOp(delivery=delivery),
        AssertBeliefOp(
            belief=BeliefAssertion(
                id="^b",
                holder="c:a",
                target="f:a",
                epistemic_state="knows_true",
                acquisition="observed",
                source_event="e:a",
                delivery_id="^d",
                valid_from_story=2,
            )
        ),
    ).ok
    reject(
        store,
        "E4_KIND_IMMUTABILITY",
        RecordDeliveryOp(delivery=delivery.model_copy(update={"summary": "rewrite"})),
    )
    early = store.snapshot(QueryContext(as_of_story=1))
    assert not early.edges and not early.beliefs and not early.deliveries
    assert "f:a" not in store.snapshot(QueryContext(as_of_story=5)).nodes
    hidden = store.snapshot(QueryContext(as_of_page=3))
    assert not hidden.beliefs and not hidden.deliveries
    assert store.snapshot(QueryContext(as_of_page=4)).beliefs["^b"].delivery_id == "^d"


def test_undated_reveals(store):
    ops = [
        fact("f:a"),
        AssertReaderKnowledgeOp(assertion=ReaderAssertion(id="^w", target="f:a", exposure="withheld")),
    ]
    for i, page in enumerate([None, 3, 4]):
        ops.extend(
            [
                UpsertNodeOp(node=Event(id=f"e:{i}", summary="News", t_page=page)),
                AssertReaderKnowledgeOp(
                    assertion=ReaderAssertion(id=f"^r{i}", target="f:a", revealed_at_page=page)
                ),
                AssertSignalOp(signal=SignalAssertion(id=f"^s{i}", concept="tension", value=1.0, t_page=page)),
            ]
        )
    assert write(store, *ops).ok
    for undated, indices in ((False, {1}), (True, {0, 1})):
        snap = store.snapshot(QueryContext(as_of_page=3, include_undated_reveals=undated))
        assert set(snap.nodes) == {"f:a"} | {f"e:{i}" for i in indices}
        assert set(snap.reader_assertions) == {f"^r{i}" for i in indices}
        assert set(snap.signals) == {f"^s{i}" for i in indices}


def test_live_error_delta_and_peer_history(store):
    assert write(store, fact("f:base")).ok
    left, right = peer(store), peer(store)
    bad = Event(id="e:bad", summary="Oops", location_id="p:missing")
    left.get_map("nodes").insert(bad.id, serialize_record(bad))
    right.get_map("nodes").insert("f:right", serialize_record(fact("f:right").node))
    single = store.import_loro_bytes("main", left.export(loro.ExportMode.Snapshot()))
    both = store.import_loro_bytes("main", right.export(loro.ExportMode.Snapshot()))
    if isinstance(store, LoroKBStore):
        assert len(both.split(",")) == 2
    clean = write(store, fact("f:clean"))
    assert clean.ok and clean.pre_existing_errors[0].subject_id == "e:bad"
    reject(store, "E1_TRUST_VIOLATION", fact("f:high", provenance="author_stated"))
    reject(store, "R1_DANGLING_REF", UpsertNodeOp(node=Event(id="e:new", summary="New", location_id="p:new")))
    assert set(store.snapshot(QueryContext(as_of_frontier=single)).nodes) == {"f:base", "e:bad"}
    assert set(store.snapshot(QueryContext(as_of_frontier=both)).nodes) == {"f:base", "e:bad", "f:right"}


def test_branching_and_ancestry(store):
    old = write(store, fact("f:x")).frontier
    assert write(store, fact("f:y")).ok
    for bad in ("x:y", "a/b", "..", "", "A", "a" * 65):
        with pytest.raises(ValueError):
            store.create_branch(bad)
        with pytest.raises(ValueError):
            store.head_frontier(bad)
    assert store.create_branch("a", at_frontier=old) == old
    with pytest.raises(ValueError):
        store.create_branch("a")
    assert set(store.raw_maps("a")["nodes"]) == {"f:x"}
    store.create_branch("b", from_branch="a")
    store.create_branch("c")
    with pytest.raises(ValueError, match="ancestor"):
        store.merge_branch("b", into_branch="c")
    assert write(store, fact("f:b"), branch_id="b").ok
    assert store.merge_branch("b", into_branch="a").ok
    assert "f:b" in store.raw_maps("a")["nodes"]
    assert store.merge_branch("b").ok
    assert set(store.snapshot().nodes) == {"f:b", "f:x", "f:y"}
    assert {b["branch_id"]: b["status"] for b in store.list_branches()}["b"] == "merged"


def test_incremental_merge(store):
    fork = store.create_branch("draft")
    src = write(store, fact("f:d"), branch_id="draft").frontier
    head = write(store, fact("f:m")).frontier
    preview = store.merge_branch("draft", dry_run=True)
    assert preview.ok and preview.base_frontier == fork and store.head_frontier() == head
    assert not store.merge_branch("draft", commit_ctx=CommitContext(expected_frontier=fork)).ok
    assert store.head_frontier() == head
    merged = store.merge_branch("draft", commit_ctx=CommitContext(expected_frontier=head))
    assert merged.ok and merged.target_frontier == store.head_frontier()
    assert write(store, fact("f:d", "v2"), branch_id="draft").ok
    again = store.merge_branch("draft")
    assert again.ok and again.base_frontier == src
    assert store.snapshot().nodes["f:d"].text == "v2" and "f:m" in store.snapshot().nodes


def _family(store):
    """main -> a -> b, all holding f:k."""
    assert write(store, fact("f:k", "x")).ok
    store.create_branch("a")
    return store.create_branch("b", from_branch="a")


def _merge(store, source, into="main"):
    result = store.merge_branch(source, into_branch=into)
    assert result.ok, result
    return result


def test_nested_merge_after_its_parent_moved_on(store):
    fork = _family(store)
    assert write(store, fact("f:a1"), branch_id="a").ok
    assert write(store, fact("f:k", "a's"), branch_id="a").ok
    assert write(store, fact("f:b"), branch_id="b").ok
    _merge(store, "a")
    assert _merge(store, "b").base_frontier == fork
    nodes = store.snapshot().nodes
    assert set(nodes) == {"f:k", "f:a1", "f:b"} and nodes["f:k"].text == "a's"


def test_nested_merge_after_its_parent_merged_before_the_fork(store):
    assert write(store, fact("f:k", "x")).ok
    store.create_branch("a")
    taken = write(store, fact("f:k", "y"), branch_id="a").frontier
    _merge(store, "a")
    assert write(store, fact("f:k", "x"), branch_id="a").ok
    store.create_branch("b", from_branch="a")
    assert _merge(store, "b").base_frontier == taken
    assert store.snapshot().nodes["f:k"].text == "x"


def test_nested_merge_conflicts_with_a_parent_edit_after_the_fork(store):
    _family(store)
    for branch in ("a", "b"):
        assert write(store, fact("f:k", branch), branch_id=branch).ok
    _merge(store, "a")
    result = store.merge_branch("b")
    assert not result.ok and [c.record_id for c in result.conflicts] == ["f:k"]
    assert store.snapshot().nodes["f:k"].text == "a"


@pytest.mark.parametrize("route", ["nested through its parent", "parent through its nested branch"])
def test_a_revert_survives_when_the_edit_arrived_through_another_branch(store, route):
    if route == "nested through its parent":
        _family(store)
        assert write(store, fact("f:k", "y"), branch_id="b").ok
        _merge(store, "b", "a")
        _merge(store, "a")
        reverted = "b"
    else:
        assert write(store, fact("f:k", "x")).ok
        store.create_branch("a")
        assert write(store, fact("f:k", "y"), branch_id="a").ok
        store.create_branch("b", from_branch="a")
        _merge(store, "b")
        reverted = "a"
    assert store.snapshot().nodes["f:k"].text == "y"
    assert write(store, fact("f:k", "x"), branch_id=reverted).ok
    _merge(store, reverted)
    assert store.snapshot().nodes["f:k"].text == "x"


def test_a_revert_the_source_merged_reaches_the_target(store):
    """main took y from b. a never held y, but it took in b's return to x."""
    _family(store)
    assert write(store, fact("f:k", "y"), branch_id="b").ok
    _merge(store, "b")
    assert write(store, fact("f:k", "x"), branch_id="b").ok
    _merge(store, "b", "a")
    _merge(store, "a")
    assert store.snapshot().nodes["f:k"].text == "x"


def test_no_base_where_the_shared_versions_disagree(store):
    """The same, after main also took in an unrelated edit of a's: neither shared version includes the other."""
    _family(store)
    assert write(store, fact("f:a"), branch_id="a").ok
    _merge(store, "a")
    assert write(store, fact("f:k", "y"), branch_id="b").ok
    _merge(store, "b")
    assert write(store, fact("f:k", "x"), branch_id="b").ok
    _merge(store, "b", "a")
    result = store.merge_branch("a")
    assert not result.ok and [c.record_id for c in result.conflicts] == ["f:k"]


@pytest.mark.parametrize("nested_forked", ["before", "after"])
def test_merge_without_the_file_of_a_merged_parent(tmp_path, nested_forked):
    path = tmp_path / "main.loro"
    with LoroKBStore(path) as store:
        assert write(store, fact("f:k")).ok
        store.create_branch("a")
        store.create_branch("other")
        if nested_forked == "before":
            store.create_branch("b", from_branch="a")
        assert write(store, fact("f:a"), branch_id="a").ok
        _merge(store, "a")
        if nested_forked == "after":
            store.create_branch("b", from_branch="a")
        for branch in ("b", "other"):
            assert write(store, fact(f"f:{branch}"), branch_id=branch).ok
        (tmp_path / "branches/a.loro").unlink()
        _merge(store, "other")
        if nested_forked == "after":
            _merge(store, "b")
            assert set(store.snapshot().nodes) == {"f:k", "f:a", "f:b", "f:other"}
        else:
            with pytest.raises(ValueError, match="needs the file of branch a"):
                store.merge_branch("b")


@pytest.mark.parametrize("copy", ["missing", "behind"])
def test_merge_stops_without_the_history_of_a_branch_both_sides_merged(tmp_path, copy):
    """As `test_a_revert_the_source_merged_reaches_the_target`, on a replica that lacks b's return to x."""
    store = LoroKBStore(tmp_path / "main.loro")
    file = tmp_path / "branches/b.loro"
    _family(store)
    assert write(store, fact("f:k", "y"), branch_id="b").ok
    behind = file.read_bytes()
    _merge(store, "b")
    assert write(store, fact("f:k", "x"), branch_id="b").ok
    _merge(store, "b", "a")
    whole = file.read_bytes()
    file.unlink() if copy == "missing" else file.write_bytes(behind)
    head = store.head_frontier()
    with pytest.raises(ValueError, match="needs the file of branch b"):
        store.merge_branch("a")
    assert store.head_frontier() == head
    file.write_bytes(whole)
    _merge(store, "a")
    assert store.snapshot().nodes["f:k"].text == "x"


def test_merges_that_do_not_need_a_missing_branch(tmp_path):
    store = LoroKBStore(tmp_path / "main.loro")
    _family(store)
    assert write(store, fact("f:b"), branch_id="b").ok
    _merge(store, "b", "a")
    (tmp_path / "branches/b.loro").rename(tmp_path / "b.away")
    _merge(store, "a")  # main never took b in except through a
    store.create_branch("late")
    assert write(store, fact("f:a"), branch_id="a").ok
    _merge(store, "a")  # what b gave a, main already has
    assert write(store, fact("f:late"), branch_id="late").ok
    _merge(store, "late")  # forked from a main that had b
    (tmp_path / "b.away").rename(tmp_path / "branches/b.loro")
    assert write(store, fact("f:b2"), branch_id="b").ok
    _merge(store, "b", "a")
    (tmp_path / "branches/b.loro").unlink()
    _merge(store, "a")  # newer work from b, of which main holds only what an earlier a held
    assert set(store.snapshot().nodes) == {"f:k", "f:a", "f:b", "f:b2", "f:late"}


@pytest.mark.parametrize("kind", ["key_conflict", "lineage_conflict", "trust"])
def test_merge_rejection(store, kind):
    assert write(store, fact("f:a")).ok
    store.create_branch("draft")
    if kind == "key_conflict":
        assert write(store, fact("f:a", "one")).ok
        assert write(store, fact("f:a", "two"), branch_id="draft").ok
    elif kind == "lineage_conflict":
        assert write(store, fact("f:b", supersedes="f:a")).ok
        assert write(store, fact("f:c", supersedes="f:a"), branch_id="draft").ok
    else:
        assert write(
            store, fact("f:b", provenance="author_stated"), max_provenance="author_stated", branch_id="draft"
        ).ok
    head = store.head_frontier()
    result = store.merge_branch("draft")
    assert not result.ok and head == store.head_frontier()
    if kind == "trust":
        assert result.validation.new_errors[0].rule_id == "E1_TRUST_VIOLATION"
    else:
        assert result.conflicts[0].kind == kind


def test_binary_replication_and_archive(store, tmp_path):
    assert write(store, fact("f:1")).ok
    store.create_branch("draft")
    project = peer(store).get_map("meta").get_value()["project_id"]
    with LoroKBStore(tmp_path / "other.loro", project_id=project) as other:
        other.import_loro_bytes("main", store.export_loro_bytes())
        assert other.raw_maps() == store.raw_maps()
        assert [b["branch_id"] for b in other.list_branches()] == ["main"]
        assert write(other, fact("f:2")).ok
        store.import_loro_bytes("main", other.export_loro_bytes())
        assert set(store.snapshot().nodes) == {"f:1", "f:2"}
        with pytest.raises(ValueError, match="archival"):
            other.import_loro_bytes("main", store.export_loro_bytes(shallow=True))


def _writer(path, i):
    with LoroKBStore(path, actor=f"worker-{i}") as s:
        return write(s, fact(f"f:{i}")).frontier


def test_cross_process_writers(tmp_path):
    path = tmp_path / "main.loro"
    with LoroKBStore(path) as reader:
        with ProcessPoolExecutor(2, mp_context=multiprocessing.get_context("spawn")) as pool:
            pins = list(pool.map(_writer, [path] * 8, range(8)))
        assert set(reader.snapshot().nodes) == {f"f:{i}" for i in range(8)}
        assert sorted(len(reader.raw_maps(as_of_frontier=p)["nodes"]) for p in pins) == list(range(1, 9))
        doc = peer(reader)
        for i, pin in enumerate(pins):
            p, c = map(int, pin.split(":"))
            msg = json.loads(doc.get_change(loro.ID(p, c)).message)
            assert msg["actor"] == f"worker-{i}" and msg["op_count"] == 1


def test_failed_publication_does_not_advance_merge_base(tmp_path, monkeypatch):
    store = LoroKBStore(tmp_path / "main.loro")
    fork = store.create_branch("draft")
    assert write(store, fact("f:1"), branch_id="draft").ok
    head = store.head_frontier()

    def fail(*args):
        raise OSError("interrupted")

    with monkeypatch.context() as patch:
        patch.setattr(os, "replace", fail)
        with pytest.raises(OSError):
            store.merge_branch("draft")
    assert not list(tmp_path.glob("*.tmp.*"))
    assert store.head_frontier() == head and not store.snapshot().nodes
    assert store.merge_branch("draft").base_frontier == fork
    assert "f:1" in store.snapshot().nodes


def test_node_interop(tmp_path):
    """With loro-crdt@1.21.3 on NODE_PATH, let a real JS peer edit a Python document."""
    if (
        not shutil.which("node")
        or subprocess.run(
            ["node", "-e", 'try { require.resolve("loro-crdt") } catch { process.exit(1) }'], check=False
        ).returncode
    ):
        pytest.skip("loro-crdt not on Node's module path; Python peer tests still run")
    store = LoroKBStore(tmp_path / "main.loro")
    pin = write(store, fact("f:x")).frontier
    js = """
        const {LoroDoc} = require("loro-crdt");
        const doc = new LoroDoc();
        doc.import(require("fs").readFileSync(0));
        const nodes = doc.getMap("nodes");
        const rec = JSON.parse(nodes.get("f:x"));
        if (rec.text !== "雪") throw Error("unexpected Python value");
        rec.text = "雪山";
        nodes.set("f:x", JSON.stringify(rec));
        doc.commit();
        process.stdout.write(doc.export({mode: "snapshot"}));
    """
    data = subprocess.check_output(["node", "-e", js], input=store.export_loro_bytes())
    store.import_loro_bytes("main", data)
    assert store.snapshot().nodes["f:x"].text == "雪山"
    assert store.snapshot(QueryContext(as_of_frontier=pin)).nodes["f:x"].text == "雪"


def test_updates_and_missing_dependencies(store):
    doc = peer(store)
    base = doc.oplog_vv
    doc.get_map("nodes").insert("f:1", serialize_record(fact("f:1").node))
    doc.commit()
    first = doc.export(loro.ExportMode.Updates(base))
    second_base = doc.oplog_vv
    doc.get_map("nodes").insert("f:2", serialize_record(fact("f:2").node))
    doc.commit()
    second = doc.export(loro.ExportMode.Updates(second_base))
    head = store.head_frontier()
    with pytest.raises(ValueError, match="dependencies"):
        store.import_loro_bytes("main", second)
    assert store.head_frontier() == head
    store.import_loro_bytes("main", first)
    pin = store.import_loro_bytes("main", second)
    assert store.import_loro_bytes("main", second) == pin
    assert set(store.snapshot().nodes) == {"f:1", "f:2"}


def test_peer_cannot_hard_delete(store):
    pin = write(store, fact("f:base")).frontier
    doc = peer(store)
    doc.get_map("nodes").delete("f:base")
    with pytest.raises(ValueError, match="supersede"):
        store.import_loro_bytes("main", doc.export(loro.ExportMode.Snapshot()))
    assert store.head_frontier() == pin
    assert "f:base" in store.snapshot().nodes


def test_source_text_and_pack(tmp_path):
    path = tmp_path / "main.loro"
    store = LoroKBStore(path, project_id="test", pack="core")
    op = fact("f:q", spans=(SourceSpan(doc_id="doc", start=1, end=2, quote="雪"),))
    batch = WriteOpBatch(ops=(op,))
    rejected = store.commit(batch, CommitContext(), source_texts={"doc": "雨"})
    assert not rejected.ok and rejected.diagnostics[0].rule_id == "E2_INVALID_SPAN"
    assert store.commit(batch, CommitContext(), source_texts={"doc": "雨雪"}).ok
    meta = peer(store).get_map("meta").get_value()
    assert (meta["pack"], meta["project_id"], meta["schema_version"]) == ("core", "test", "0.6.0")
    with pytest.raises(ValueError, match="pack"):
        LoroKBStore(path, pack="fiction")


@pytest.mark.parametrize("prior_merge", [False, True])
def test_nested_merge(store, prior_merge):
    base = store.create_branch("a")
    first = write(store, fact("f:first"), fact("f:second"), branch_id="a")
    assert first.ok
    if prior_merge:
        assert store.merge_branch("a").ok
        base = first.frontier
    store.create_branch("b", from_branch="a")
    assert write(store, fact("f:second", "changed"), branch_id="b").ok
    result = store.merge_branch("b")
    assert result.ok and result.base_frontier == base
    nodes = store.snapshot().nodes
    assert set(nodes) == {"f:first", "f:second"}
    assert nodes["f:second"].text == "changed"


def test_merge_publishes_deletions(tmp_path):
    store = LoroKBStore(tmp_path / "main.loro")
    assert write(store, fact("f:old")).ok
    store.create_branch("draft")
    doc = loro.LoroDoc()
    doc.import_(store.export_loro_bytes("draft"))
    doc.get_map("nodes").delete("f:old")
    (tmp_path / "branches/draft.loro").write_bytes(doc.export(loro.ExportMode.Snapshot()))
    assert store.merge_branch("draft").ok
    assert store.raw_maps() == store.raw_maps("draft")


def test_branch_file_isolation(tmp_path):
    a = LoroKBStore(tmp_path / "a.loro")
    b = LoroKBStore(tmp_path / "b.loro")
    a.create_branch("draft")
    assert write(a, fact("f:a"), branch_id="draft").ok
    b.create_branch("draft")
    assert "f:a" in a.raw_maps("draft")["nodes"]
    assert not b.raw_maps("draft")["nodes"]
    shutil.copyfile(tmp_path / "a.branches/draft.loro", tmp_path / "b.branches/draft.loro")
    with pytest.raises(ValueError, match="Project ID"):
        b.raw_maps("draft")


@pytest.mark.parametrize("orphan", ["another project's", "unreadable", "work main lost track of"])
def test_create_branch_keeps_a_file_it_did_not_make(tmp_path, orphan):
    path, file = tmp_path / "main.loro", tmp_path / "branches/draft.loro"
    store = LoroKBStore(path)
    before = path.read_bytes()
    store.create_branch("draft")
    assert write(store, fact("f:old"), branch_id="draft").ok
    if orphan == "another project's":
        path.unlink()
        store = LoroKBStore(path)
    else:
        path.write_bytes(before)
        if orphan == "unreadable":
            file.write_bytes(b"not a store")
    kept, head = file.read_bytes(), store.head_frontier()
    with pytest.raises(ValueError, match=r"draft\.loro.*Move it"):
        store.create_branch("draft")
    assert file.read_bytes() == kept and store.head_frontier() == head
    file.unlink()
    store.create_branch("draft")
    assert not store.raw_maps("draft")["nodes"]


@pytest.mark.parametrize("frontier", ["head", "empty"])
def test_create_branch_can_be_retried_after_main_was_not_published(tmp_path, monkeypatch, frontier):
    store = LoroKBStore(tmp_path / "main.loro")
    assert write(store, fact("f:k")).ok
    real = os.replace

    def fail_on_main(src, dst):
        if dst == store.path:
            raise OSError("interrupted")
        real(src, dst)

    with monkeypatch.context() as patch:
        patch.setattr(os, "replace", fail_on_main)
        with pytest.raises(OSError):
            store.create_branch("draft", at_frontier="" if frontier == "empty" else None)
    assert (tmp_path / "branches/draft.loro").is_file()
    assert write(store, fact("f:since")).ok
    store.create_branch("draft")
    assert set(store.raw_maps("draft")["nodes"]) == {"f:k", "f:since"}


def test_import_rejects_other_project(store):
    other = MemoryKBStore(project_id="other")
    head = store.head_frontier()
    with pytest.raises(ValueError, match="Project ID"):
        store.import_loro_bytes("main", other.export_loro_bytes())
    assert store.head_frontier() == head


def test_import_as_a_write_checks_the_context(store):
    author = CommitContext(max_provenance="author_stated", allow_trust_override=True)
    assert write(store, fact("f:law", "old")).ok
    seen = store.head_frontier()
    doc = peer(store)
    doc.get_map("nodes").insert("f:law", serialize_record(fact("f:law", "new").node))
    doc.commit()
    data = doc.export(loro.ExportMode.Snapshot())
    head = write(store, fact("f:later")).frontier

    refused = store.commit_loro_bytes(data, CommitContext(expected_frontier=head))
    assert not refused.ok and not refused.conflict
    assert [d.code for d in refused.validation.new_errors] == ["binary-import-untrusted"]
    stale = store.commit_loro_bytes(data, author.model_copy(update={"expected_frontier": seen}))
    assert not stale.ok and stale.conflict and stale.frontier == head == store.head_frontier()
    assert store.snapshot().nodes["f:law"].text == "old"

    done = store.commit_loro_bytes(data, author.model_copy(update={"expected_frontier": head}))
    assert done.ok and done.frontier == store.head_frontier() != head
    assert store.snapshot().nodes["f:law"].text == "new"


def test_commit_dry_run(tmp_path):
    path = tmp_path / "main.loro"
    store = LoroKBStore(path)
    stale = store.head_frontier()
    head = write(LoroKBStore(path), fact("f:other")).frontier
    before = path.read_bytes()
    batch = WriteOpBatch(ops=(fact("f:new"),))
    assert store.commit(batch, CommitContext(expected_frontier=stale), dry_run=True).conflict
    ctx = CommitContext(expected_frontier=head)
    preview = store.commit(batch, ctx, dry_run=True)
    assert preview.ok and preview.frontier == head
    invalid = WriteOpBatch(ops=(fact("f:new", provenance="author_stated"),))
    assert not store.commit(invalid, ctx, dry_run=True).ok
    assert path.read_bytes() == before
    assert store.commit(batch, ctx).validation == preview.validation
