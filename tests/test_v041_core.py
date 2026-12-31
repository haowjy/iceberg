import pytest
from pydantic import ValidationError

from iceberg import (
    AssertSignalOp,
    Char,
    CommitContext,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    Object,
    Place,
    ProjectionKey,
    QueryContext,
    ReaderAssertion,
    SetCanonStatusOp,
    SignalAssertion,
    Snapshot,
    SupersedeOp,
    Thread,
    ThreadStakes,
    WriteOpBatch,
    dsl_to_op_batch,
    parse_dsl,
    project_snapshot,
    render_dsl,
    reader_knows,
    trace_back,
    trace_forward,
    validate,
)
from iceberg.store_loro import MemoryKBStore


@pytest.mark.parametrize("bad", [
    {"value": True}, {"value": float("inf")}, {"value": "1"}, {"phase": False},
    {"phase": -0.1}, {"phase": 1}, {"cycle": -1}, {"concept": ""},
    {"target": "^^x"}, {"frame_id": "^frame"}, {"id": "node"},
])
def test_signal_schema(bad):
    with pytest.raises(ValidationError):
        SignalAssertion(**{"id": "^s", "concept": "fortune", "value": 1, **bad})


def test_other_ids():
    with pytest.raises(ValidationError):
        ThreadStakes(at_risk=("invalid id",))
    with pytest.raises(ValidationError):
        ThreadStakes(for_char=("^assertion",))
    with pytest.raises(ValidationError):
        ReaderAssertion(id="^r", target="x", narrator_id="^assertion", revealed_at_page=1)


STORY = """
:: a [Char committed] {"name":"A"}
:: hidden [Char committed] {"name":"hidden narrator"}
:: e [Event committed] {"summary":"Turn","actors":["a"],"t_page":2,"frame_id":"inner"}
:: t [Thread committed] {"summary":"Goal","setup_event_id":"e","stakes":{"at_risk":["^x"],"for_char":["hidden"],"cost_if_fail":"hidden cost"}}
a -hinders-> t ^x [committed] {"frame_id":"inner","valid_from_page":2}
e -hinders-> t ^y [committed] {}
reader_knows(t, 2, reliable) ^r [committed] {"narrator_id":"hidden"}
reader_knows(e, 2, reliable) ^q [committed] {"narrator_id":"a"}
signal(tension, -, 1) ^s [committed] {"phase":0,"cycle":0,"t_page":2,"t_story":1,"meta":{"private":"hidden"},"spans":[{"doc_id":"d","start":0,"end":6,"quote":"hidden"}]}
signal("loss, grief", ^x, -1.5) ^edge [committed] {"phase":0.99,"phase_label":"fall","t_page":2}
signal(urgency, hidden, 2) ^hidden [committed] {"t_page":1}
signal(secret, a, 3) ^secret [committed] {"secret":true,"t_page":1}
signal(later, a, 4) ^later [committed] {"t_page":3}
signal(undated, -, 5) ^undated [committed] {}
"""


def test_dsl_and_projections():
    parsed = parse_dsl(STORY)
    assert parsed.signals["^s"].value == 1.0 and parsed.signals["^s"].phase == 0.0
    assert parsed.signals["^edge"].concept == "loss, grief"
    assert parse_dsl(render_dsl(parsed)) == parsed
    batch = dsl_to_op_batch(STORY)
    assert WriteOpBatch.model_validate_json(batch.model_dump_json()) == batch
    with MemoryKBStore() as store:
        assert store.commit(batch, CommitContext(), source_texts={"d": "hidden"}).ok
        snap = store.snapshot()
        assert parse_dsl(render_dsl(snap)) == parsed
        key = dict(branch_id="main", frontier=snap.frontier)
        pov = project_snapshot(store, ProjectionKey(**key, projection_mode="pov", pov_char_id="a"))
        reader = project_snapshot(store, ProjectionKey(**key, projection_mode="reader", as_of_syuzhet_page=2))
        assert not pov.signals
        assert set(reader.signals) == {"^s", "^edge"}
        assert reader.signals["^s"].meta == {}
        assert reader.signals["^s"].spans == ()
        assert reader.reader_assertions["^r"].narrator_id is None
        assert reader.reader_assertions["^q"].narrator_id == "a"
        for view in (reader, pov):
            assert view.nodes["t"].stakes is None
            assert "hidden" not in view.model_dump_json()


def test_signal_history_and_jsonl():
    old = SignalAssertion(id="^old", concept="fortune", value=1, canon_status="tentative")
    new = SignalAssertion(id="^new", concept="fortune", value=0.5, t_story=3, t_page=2)
    with MemoryKBStore(project_id="sig-test") as store, MemoryKBStore(project_id="sig-test") as copy:
        assert store.commit(WriteOpBatch(ops=(AssertSignalOp(signal=old),)), CommitContext()).ok
        assert not store.snapshot().signals
        assert store.commit(WriteOpBatch(ops=(SetCanonStatusOp(target_id=old.id, canon_status="committed"),)), CommitContext()).ok
        assert store.snapshot().signals[old.id].canon_status == "committed"
        assert store.commit(WriteOpBatch(ops=(SupersedeOp(target_id=old.id, replacement=new),)), CommitContext()).ok
        assert old.id not in store.snapshot().signals
        assert store.snapshot().signals[new.id].supersedes == old.id
        assert not store.snapshot(QueryContext(as_of_story=2)).signals
        assert not store.snapshot(QueryContext(as_of_page=1)).signals
        history = store.snapshot(QueryContext(include_superseded=True))
        assert history.signals[old.id].canon_status == "committed"
        copy.import_loro_bytes("main", store.export_loro_bytes())
        assert copy.snapshot(QueryContext(include_superseded=True)).signals == history.signals
        assert copy.export_jsonl() == store.export_jsonl()


def diagnostics(*, nodes=(), edges=(), signals=(), readers=(), changed=()):
    snap = Snapshot(
        branch_id="main", frontier="1:1",
        nodes={n.id: n for n in nodes}, edges={e.id: e for e in edges},
        signals={s.id: s for s in signals}, reader_assertions={r.id: r for r in readers},
    )
    return sorted((d.rule_id, d.severity, d.subject_id, d.witness_ids)
            for d in validate(snap, changed_seeds=changed).diagnostics)


def test_live_references_and_dependency_diagnostics():
    s = SignalAssertion(id="^s", concept="risk", target="old", value=0, valid_from_page=3, valid_until_page=3)
    stakes = ThreadStakes(at_risk=("^s", "old"), for_char=("t", "missing"))
    assert diagnostics(
        nodes=[Char(id="old", name="Old"), Char(id="a", name="A", supersedes="old"),
               Thread(id="t", summary="Goal", stakes=stakes)],
        signals=[s, s.model_copy(update={"id": "^inactive", "canon_status": "rejected"})],
        readers=[ReaderAssertion(id="^r", target="^s", narrator_id="old", revealed_at_page=1)],
    ) == [
        ("E3_INVALID_INTERVAL", "error", "^inactive", ()),
        ("E3_INVALID_INTERVAL", "error", "^s", ()),
        ("R1_DANGLING_REF", "error", "^r", ("old",)),
        ("R1_DANGLING_REF", "error", "^s", ("old",)),
        ("R1_DANGLING_REF", "error", "t", ("missing",)),
        ("R1_DANGLING_REF", "error", "t", ("old",)),
        ("R1_DANGLING_REF", "error", "t", ("t",)),
        ("R7_STALE_DEPENDENCY", "warning", "^r", ("^s",)),
        ("R7_STALE_DEPENDENCY", "warning", "^s", ("old",)),
    ]


@pytest.mark.parametrize("rel", ["hinders"])
def test_reversal_diagnostics(rel):
    nodes = [Place(id="p", name="Place"), Event(id="a", summary="A", t_story=1),
             Event(id="b", summary="B", t_story=1)]
    assert diagnostics(nodes=nodes, changed=["a"], edges=[
        EdgeAssertion(id="^x", src="a", rel=rel, dst="b"),
        EdgeAssertion(id="^y", src="b", rel=rel, dst="a"),
        EdgeAssertion(id="^z", src="p", rel=rel, dst="b"),
    ]) == [("R1_DANGLING_REF", "error", "^z", ("p",))]


@pytest.mark.parametrize("rel,rule", [
    ("holds", "R8_DUPLICATE_UNIQUE_CUSTODY"),
    ("located_at", "R4_SPATIAL_CYCLE_AND_MULTI_LOC"),
    ("controls", "F2_EXCLUSIVE_CONTROL_CONFLICT"),
])
def test_claim_scope_diagnostics(rel, rule):
    nodes = [Char(id="a", name="A"), Char(id="b", name="B"), Object(id="o", name="O", unique=True),
             Place(id="p", name="P"), Place(id="q", name="Q")]

    def claim(id, who, where, **scope):
        src, dst = ("o", where) if rel == "located_at" else (who, "o")
        return EdgeAssertion(id=id, src=src, rel=rel, dst=dst, props={"exclusive": True}, **scope)

    first = claim("^x", "a", "p", frame_id="inner")
    for scope in ({}, {"frame_id": "other"}):
        assert not diagnostics(nodes=nodes, edges=[first, claim("^y", "b", "q", **scope)])
    assert diagnostics(nodes=nodes, edges=[first, claim("^y", "b", "q", frame_id="inner")]) == [
        (rule, "error", "o", ("^x", "^y"))
    ]


def test_frame_death_diagnostics():
    assert diagnostics(nodes=[
        Char(id="a", name="A"),
        Char(id="b", name="B", lifecycle="dead", valid_from_story=1),
        Event(id="d", summary="Death", t_story=1, kills=("a",), frame_id="inner"),
        Event(id="outer", summary="Act", t_story=2, actors=("a", "b")),
        Event(id="inner", summary="Act", t_story=2, actors=("a", "b"), frame_id="inner"),
        Event(id="other", summary="Act", t_story=2, actors=("a", "b"), frame_id="other"),
    ]) == [
        ("R5_DEAD_ACTOR_ACTING", "error", "inner", ("a",)),
        ("R5_DEAD_ACTOR_ACTING", "error", "outer", ("b",)),
    ]


@pytest.mark.parametrize("implicit", [0, 1, 2])
@pytest.mark.parametrize("same_frame", [False, True])
def test_frame_containment_diagnostics(implicit, same_frame):
    nodes, edges = [], []
    for i, (child, parent) in enumerate([("p", "q"), ("q", "p")]):
        frame = "A" if same_frame or not i else "B"
        nodes.append(Place(id=child, name=child, frame_id=frame, parent_place_id=parent if i < implicit else None))
        if i >= implicit:
            edges.append(EdgeAssertion(id=f"^{child}", src=parent, dst=child, rel="contains", frame_id=frame))
    expected = [("R4_SPATIAL_CYCLE_AND_MULTI_LOC", "error", x, ()) for x in ("p", "q")]
    assert diagnostics(nodes=nodes, edges=edges) == (expected if same_frame else [])


@pytest.mark.parametrize("same_frame", [False, True])
def test_frame_group_diagnostics(same_frame):
    frame = "inner" if same_frame else None
    nodes = [
        Char(id="a", name="A"),
        Event(id="d", summary="Death", kills=("a",), t_story=1, frame_id="inner"),
        Group(id="active", name="Active", leader_id="a", frame_id=frame),
        Group(id="gone", name="Gone", dissolved=True, frame_id="inner"),
    ]
    member = EdgeAssertion(id="^m", src="a", rel="member_of", dst="gone", frame_id=frame)
    rule = "F3_DEAD_LEADER_OR_DISSOLVED_GROUP"
    expected = [(rule, "error", "^m", ("gone",)), (rule, "error", "active", ("a",))]
    assert diagnostics(nodes=nodes, edges=[member]) == (expected if same_frame else [])


def test_signal_visibility_and_slices():
    with MemoryKBStore() as store:
        assert store.commit(dsl_to_op_batch("""
signal(risk, ^r, 2) ^c [committed] {"t_page":1}
signal(risk, ^a, 1) ^b [committed] {"t_page":1}
signal(risk, -, 0) ^a [committed] {"t_page":1}
reader_knows(^a, 1, reliable) ^r [committed] {}
signal(risk, ^y, 1) ^x [committed] {"t_page":1}
signal(risk, ^x, 1) ^y [committed] {"t_page":1}
signal(risk, -, 1) ^secret [committed] {"t_page":1,"secret":true}
signal(risk, ^secret, 1) ^hidden [committed] {"t_page":1}
signal(risk, -, 1) ^later [committed] {"t_page":2}
reader_knows(^later, 1, reliable) ^early [committed] {}
"""), CommitContext()).ok
        reader = project_snapshot(store, ProjectionKey(
            branch_id="main", frontier=store.head_frontier(), projection_mode="reader", as_of_syuzhet_page=1,
        ))
        assert set(reader.signals) == {"^a", "^b", "^c"}
        assert set(reader.reader_assertions) == {"^r"}
        assert set(trace_back(store, "^b").signals) == {"^a", "^b"}
        assert "^b" in trace_forward(store, "^a").signals
        assert "^a" in parse_dsl(reader_knows(store).to_dsl()).signals
        limited = trace_back(store, "^b", limit=1)
        assert limited.truncated and set(limited.signals) == {"^b"}


def test_refutes_edge_diagnostics():
    nodes = [
        Fact(id="f:ev", text="Run failed", role="evidence"),
        Fact(id="f:cl", text="Method wins", role="claim"),
        Event(id="e:repro", summary="Repro contradicted claim", t_story=1),
        Char(id="c:bob", name="Bob"),
    ]
    assert not diagnostics(
        nodes=nodes,
        edges=[
            EdgeAssertion(id="^r1", src="f:ev", rel="refutes", dst="f:cl"),
            EdgeAssertion(id="^r2", src="e:repro", rel="refutes", dst="f:cl"),
        ],
    )
    assert diagnostics(
        nodes=nodes,
        edges=[EdgeAssertion(id="^bad", src="c:bob", rel="refutes", dst="e:repro")],
    ) == [
        ("R1_DANGLING_REF", "error", "^bad", ("c:bob",)),
        ("R1_DANGLING_REF", "error", "^bad", ("e:repro",)),
    ]

