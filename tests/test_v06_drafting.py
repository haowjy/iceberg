"""Drafting queries: planning slices, recall, reader quotes, budgets."""

from __future__ import annotations

import json
import math

import pytest

from iceberg import (
    CommitContext,
    QueryContext,
    SourceSpan,
    WriteOpBatch,
    needs_plant,
    open_setups,
    parse_dsl,
    reader_knows,
    readiness,
    service,
    what_knows,
)
from iceberg.dsl import DSLParseError, render_dsl
from iceberg.ops import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    RecordDeliveryOp,
    SetCanonStatusOp,
    UpsertNodeOp,
)
from iceberg.projection_types import ProjectionKey
from iceberg.projections import build_world_packet, project_snapshot
from iceberg.schema import (
    BeliefAssertion,
    Char,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Object,
    Place,
    ReaderAssertion,
    SignalAssertion,
    Thread,
)
from iceberg.service import IcebergServiceError
from iceberg.service._common import _projection
from iceberg.store_loro import MemoryKBStore

AUTHOR = CommitContext(
    max_provenance="author_stated",
    allow_trust_override=True,
    allow_anachrony_exemption=True,
)
OPS = {
    EdgeAssertion: lambda r: AssertEdgeOp(edge=r),
    DeliveryRecord: lambda r: RecordDeliveryOp(delivery=r),
    BeliefAssertion: lambda r: AssertBeliefOp(belief=r),
    ReaderAssertion: lambda r: AssertReaderKnowledgeOp(assertion=r),
    SignalAssertion: lambda r: AssertSignalOp(signal=r),
}


@pytest.fixture
def store():
    with MemoryKBStore() as kb:
        yield kb


def _put(store, *records, ctx=AUTHOR):
    ops = tuple(OPS.get(type(r), lambda n: UpsertNodeOp(node=n))(r) for r in records)
    result = store.commit(WriteOpBatch(ops=ops), ctx)
    assert result.ok, result.diagnostics


def _edge(eid, src, rel, dst, **kw):
    return EdgeAssertion(id=eid, src=src, rel=rel, dst=dst, **kw)


# --- open_setups ---------------------------------------------------------------------------


def test_open_setups_lists_promises_even_behind_a_crowd_of_texture(store) -> None:
    _put(
        store,
        Event(id="e:1", summary="gun", t_page=3),
        Event(id="e:2", summary="rain", t_page=4),
        *(Thread(id=f"t:a{i:02}", summary="texture", setup_event_id="e:2") for i in range(20)),
        Thread(id="t:z", summary="the gun fires", commitment="promised", setup_event_id="e:1"),
        Thread(id="t:flavor", summary="flavor", commitment="dropped", setup_event_id="e:2"),
        Thread(id="t:kept", summary="kept", commitment="promised", status="resolved"),
    )
    calm = open_setups(store)
    assert set(calm.nodes) == {"t:z"} and not calm.truncated
    ambient = open_setups(store, commitment=("ambient",))
    assert len(ambient.nodes) == 15 and ambient.truncated and "t:z" not in ambient.nodes
    assert set(open_setups(store, commitment=("dropped",)).nodes) == {"t:flavor"}


def test_foreshadowing_is_listed_with_the_thread_it_belongs_to(store) -> None:
    _put(
        store,
        *(Event(id=f"e:{i}", summary="s", t_page=i) for i in range(1, 6)),
        Event(id="e:9", summary="payoff", t_page=9),
        Thread(id="t:loose", summary="loose", setup_event_id="e:1"),
        Thread(id="t:owed", summary="owed", commitment="promised", setup_event_id="e:2"),
        Thread(id="t:done", summary="done", commitment="promised", status="resolved"),
        _edge("^loose_setup", "e:1", "foreshadows", "e:9"),
        _edge("^loose_end", "e:3", "foreshadows", "t:loose"),
        _edge("^owed_setup", "e:2", "foreshadows", "e:9"),
        _edge("^owed_end", "e:3", "foreshadows", "t:owed"),
        _edge("^done_end", "e:3", "foreshadows", "t:done"),
        _edge("^bare", "e:4", "foreshadows", "e:9"),
        _edge("^paid", "e:5", "foreshadows", "e:9"),
        _edge("^pays", "e:9", "payoff_for", "e:5"),
    )
    assert set(open_setups(store).edges) == {"^owed_setup", "^owed_end", "^bare"}
    assert set(open_setups(store, commitment=("ambient",)).edges) == {"^loose_setup", "^loose_end"}


def test_promises_age_from_the_last_page_that_touched_them(store) -> None:
    _put(
        store,
        Event(id="e:1", summary="gun", t_page=3),
        Event(id="e:2", summary="again", t_page=8),
        Event(id="e:3", summary="later", t_page=30),
        Event(id="e:4", summary="paid", t_page=12),
        Thread(id="t:a", summary="a", commitment="promised", setup_event_id="e:1", target_payoff_page=40),
        Thread(id="t:b", summary="b", commitment="promised", setup_event_id="e:1", target_payoff_page=10),
        Thread(id="t:said", summary="c", commitment="promised", setup_event_id="e:1", last_touched_page=15),
        Thread(id="t:ahead", summary="d", commitment="promised", setup_event_id="e:1", last_touched_page=50),
        Thread(id="t:met", summary="e", commitment="promised", payoff_event_id="e:4", target_payoff_page=10),
        Thread(id="t:new", summary="f", commitment="promised"),
        _edge("^x2", "e:2", "foreshadows", "t:a"),
        _edge("^x3", "t:a", "depends_on", "e:3"),
    )
    at20 = open_setups(store, QueryContext(as_of_page=20))
    assert at20.notes == {
        "t:b": {"last_touched_page": 3, "stale_pages": 17, "overdue": True},
        "t:a": {"last_touched_page": 8, "stale_pages": 12, "overdue": False},
        "t:said": {"last_touched_page": 15, "stale_pages": 5, "overdue": False},
        "t:ahead": {"last_touched_page": 3, "stale_pages": 17, "overdue": False},
        "t:met": {"last_touched_page": 12, "stale_pages": 8, "overdue": False},
        "t:new": {"overdue": False},
    }
    # The limit cuts the least pressing.
    assert list(open_setups(store, QueryContext(as_of_page=20), limit=2).nodes) == ["t:b", "t:ahead"]
    assert open_setups(store).notes["t:a"] == {"last_touched_page": 30}


# --- needs_plant ---------------------------------------------------------------------------


def test_needs_plant_until_the_setup_is_early_enough(store) -> None:
    def thread(tid, cutoff=10, **kw):
        return Thread(id=tid, summary=tid, needs_plant_before_page=cutoff, **kw)

    _put(
        store,
        Event(id="e:early", summary="s", t_page=9),
        Event(id="e:at", summary="s", t_page=10),
        Event(id="e:card", summary="s"),
        thread("t:planted", setup_event_id="e:early"),
        thread("t:none", 30),
        thread("t:late", setup_event_id="e:at"),
        thread("t:unplaced", 20, setup_event_id="e:card"),
        thread("t:paid", status="resolved"),
        thread("t:flavor", commitment="dropped"),
        thread("t:parked", status="parked"),
        Thread(id="t:plain", summary="no cutoff"),
    )
    queue = needs_plant(store)
    assert queue.notes == {
        "t:late": {"plant_before_page": 10, "setup": "page 10"},
        "t:paid": {"plant_before_page": 10, "setup": "none"},
        "t:unplaced": {"plant_before_page": 20, "setup": "no page"},
        "t:none": {"plant_before_page": 30, "setup": "none"},
    }
    assert {"e:at", "e:card"} <= queue.nodes.keys()
    assert set(needs_plant(store, before_page=15).notes) == {"t:late", "t:paid"}
    assert list(needs_plant(store, limit=1).nodes) == ["t:late"]
    for cutoff in ({"as_of_page": 5}, {"as_of_story": 5}):
        with pytest.raises(ValueError, match="whole plan"):
            needs_plant(store, QueryContext(**cutoff))


# --- readiness -----------------------------------------------------------------------------


def test_readiness_finds_unsettled_facts_and_missing_channels(store) -> None:
    def told(n, who, story, state="knows_true"):
        return (
            DeliveryRecord(id=f"^d{n}", recipient_id=who, fact_id="f:code", channel="private_speech",
                           summary="told", speech="1234", t_story=story),
            BeliefAssertion(id=f"^b{n}", holder=who, target="f:code", epistemic_state=state,
                            acquisition="told_by", delivery_id=f"^d{n}"),
        )

    _put(
        store,
        *(Char(id=f"c:{x}", name=x) for x in ("knows", "late", "never", "wrong")),
        Fact(id="f:code", text="1234", visibility="secret"),
        Fact(id="f:draft", text="d", canon_status="tentative"),
        Fact(id="f:maybe", text="m", canon_status="hypothetical"),
        Fact(id="f:solid", text="s"),
        *told(1, "c:knows", 1), *told(2, "c:late", 9), *told(3, "c:wrong", 1, "believes_false"),
        Event(id="e:open", summary="opens the safe", t_page=50, t_story=5,
              actors=("c:knows", "c:late", "c:never", "c:wrong")),
        _edge("^x1", "e:open", "depends_on", "f:code"),
        Event(id="e:dream", summary="dreams of it", t_page=51, actors=("c:never",), staging_mode="dream"),
        _edge("^x2", "e:dream", "depends_on", "f:code"),
        Event(id="e:tent", summary="draft beat", t_page=2, canon_status="tentative"),
        _edge("^x3", "e:tent", "caused_by", "f:maybe", canon_status="tentative"),
        Event(id="e:past", summary="written", t_page=3, actors=("c:never",)),
        _edge("^x4", "e:past", "depends_on", "f:code"),
        Event(id="e:ready", summary="ready", t_page=60),
        _edge("^x5", "e:ready", "depends_on", "f:solid"),
        Thread(id="t:end", summary="ends", target_payoff_page=90),
        _edge("^x6", "f:draft", "enables", "t:end", canon_status="tentative"),
        Fact(id="f:scaffold", text="scheme", scaffolding=True),
        _edge("^x7", "f:scaffold", "about", "c:never", scaffolding=True),
        # What might replace a record does not hide it.
        Fact(id="f:solid2", text="s2", supersedes="f:solid", canon_status="hypothetical"),
    )
    plan = readiness(store, QueryContext(as_of_page=10))
    assert plan.notes == {
        "e:tent": {"unsettled_facts": ["f:maybe"]},
        "e:open": {"never_told": {"f:code": ["c:late", "c:never", "c:wrong"]}},
        "t:end": {"unsettled_facts": ["f:draft"]},
    }
    assert plan.totals == {"not_ready": 3, "scaffolding": 2}
    assert {"f:maybe", "f:code", "f:draft", "f:scaffold"} <= plan.nodes.keys() and set(plan.edges) == {"^x7"}
    # Without a page only drafts are planned; a small limit still says how much is left.
    short = readiness(store, limit=1)
    assert list(short.nodes) == ["e:tent"] and short.truncated
    assert short.totals == {"not_ready": 1, "scaffolding": 2}


# --- Restricted views ----------------------------------------------------------------------

HOT = "TOMORROW KILL ANN"


def test_hot_notes_reach_no_character_and_no_reader(store) -> None:
    _put(
        store,
        Char(id="c:a", name="Ann"),
        Place(id="p:1", name="Hall"),
        _edge("^at", "c:a", "located_at", "p:1"),
        Fact(id="f:hot", text=HOT, role="hot_note", observable_sign=HOT, canon_status="tentative"),
        _edge("^about", "f:hot", "about", "c:a", canon_status="tentative"),
        DeliveryRecord(id="^d", recipient_id="c:a", fact_id="f:hot", channel="initial_fact", summary=HOT,
                       canon_status="tentative"),
        BeliefAssertion(id="^b", holder="c:a", target="f:hot", epistemic_state="knows_true", acquisition="initial",
                        delivery_id="^d", canon_status="tentative"),
        ReaderAssertion(id="^r", target="f:hot", revealed_at_page=1, framing=HOT, canon_status="tentative"),
    )
    kw = {"branch_id": "main", "frontier": store.head_frontier(), "include_tentative": True}
    for mode in ({"projection_mode": "pov", "pov_char_id": "c:a"},
                 {"projection_mode": "reader", "as_of_syuzhet_page": 5, "include_undated_reveals": True}):
        view = project_snapshot(store, ProjectionKey(**kw, **mode)).model_dump_json()
        assert HOT not in view and "f:hot" not in view
    q = QueryContext(include_tentative=True)
    for view in (build_world_packet(store, "p:1", ("c:a",), q, pov_char_id="c:a").render(),
                 what_knows(store, "c:a", q).to_dsl(), reader_knows(store, q).to_dsl()):
        assert HOT not in view and "f:hot" not in view
    assert HOT in build_world_packet(store, "p:1", ("c:a",), q).render()


def test_reader_quotes_come_only_from_records_dated_by_the_page(store) -> None:
    def spans(*quotes):
        return tuple(SourceSpan(doc_id="ch", quote=q) for q in quotes)

    _put(
        store,
        Char(id="c:a", name="Ann", spans=spans("LATER char")),
        Place(id="p:1", name="Hall", spans=spans("LATER place")),
        # The second quote was appended when a later chapter came back to the event.
        Event(id="e:1", summary="s", t_page=2, actors=("c:a",), location_id="p:1", spans=spans("on page 2", "LATER")),
        Event(id="e:2", summary="s", t_page=9, spans=spans("LATER event")),
        Event(id="e:3", summary="s", spans=spans("LATER undated")),
        Fact(id="f:1", text="t", spans=spans("LATER fact")),
        Thread(id="t:1", summary="t", setup_event_id="e:1", spans=spans("LATER thread")),
        _edge("^e", "f:1", "about", "c:a", spans=spans("LATER edge")),
        ReaderAssertion(id="^r", target="f:1", revealed_at_page=3, spans=spans("shown on 3")),
        ReaderAssertion(id="^u", target="c:a", spans=spans("LATER undated reveal")),
        SignalAssertion(id="^s", concept="dread", value=0.5, t_page=1, spans=spans("cold on 1")),
        SignalAssertion(id="^su", concept="dread", value=0.5, spans=spans("LATER undated signal")),
    )
    kw = {"branch_id": "main", "frontier": store.head_frontier(), "projection_mode": "reader", "as_of_syuzhet_page": 5}
    for undated in (False, True):
        view = project_snapshot(store, ProjectionKey(**kw, include_undated_reveals=undated, include_quotes=True))
        quotes = {s.quote for r in view.records.values() for s in r.spans if s.quote}
        assert quotes == {"on page 2", "shown on 3", "cold on 1"}
        assert ("e:3" in view.nodes) == undated and {"c:a", "f:1", "t:1"} <= view.nodes.keys()
    silent = project_snapshot(store, ProjectionKey(**kw))
    assert not any(r.spans for r in silent.records.values())
    for mode in ({"projection_mode": "author"}, {"projection_mode": "pov", "pov_char_id": "c:a"}):
        with pytest.raises(ValueError, match="reader mode only"):
            ProjectionKey(branch_id="main", include_quotes=True, **mode)
    read = {"mode": "reader", "page": 5, "include_quotes": True}
    assert [s.get("quote") for s in service.recall_record(store, "e:1", **read)["spans"]] == ["on page 2"]
    with pytest.raises(IcebergServiceError, match="NOT_FOUND_OR_HIDDEN"):
        service.recall_record(store, "e:2", **read)


def test_restricted_views_name_no_document_they_do_not_quote(store) -> None:
    """A later chapter's file name can give away what happens in it."""
    later = SourceSpan(doc_id="Ann-dies.md", quote="later")
    _put(
        store,
        Char(id="c:a", name="Ann"),
        Place(id="p:1", name="Hall"),
        Event(id="e:1", summary="s", t_page=1, actors=("c:a",), location_id="p:1",
              spans=(SourceSpan(doc_id="start", quote="here"), later)),
        Event(id="e:2", summary="s", t_page=1, actors=("c:a",), location_id="p:1",
              spans=(SourceSpan(doc_id="Ann-dies.md", start=0, end=5), later)),
        _edge("^e", "c:a", "located_at", "p:1", spans=(later,)),
    )
    quoting = {"mode": "reader", "page": 2, "include_quotes": True}
    for scope in ({"mode": "pov", "pov": "c:a"}, {"mode": "reader", "page": 2}, quoting):
        first, second = (service.recall_record(store, e, **scope) for e in ("e:1", "e:2"))
        assert first["spans"] == ([{"doc_id": "start", "quote": "here"}] if scope is quoting else [])
        assert second["spans"] == []
        assert "Ann-dies" not in f"{first}{second}{project_snapshot(store, _projection(store, **scope)).model_dump_json()}"
    assert "Ann-dies" not in json.dumps(service.get_pov(store, "c:a"))
    assert len(service.recall_record(store, "e:1")["spans"]) == 2


@pytest.mark.parametrize("detail", ("full", "compact", "names_only"))
@pytest.mark.parametrize("limit", (3, 15))
def test_budget_and_truncated_say_nothing_about_hidden_records(detail, limit) -> None:
    public = (
        Char(id="c:a", name="Ann"),
        Place(id="p:1", name="大厅"),
        _edge("^at", "c:a", "located_at", "p:1"),
        Event(id="e:1", summary="s", t_page=1, actors=("c:a",), location_id="p:1"),
        Thread(id="t:1", summary="t", setup_event_id="e:1"),
    )
    hidden = (
        *(Fact(id=f"f:h{i}", text="hidden", visibility="secret") for i in range(20)),
        *(_edge(f"^h{i}", f"f:h{i}", "about", "c:a") for i in range(20)),
        Thread(id="t:h", summary="hidden", visibility="secret", setup_event_id="e:1"),
        Fact(id="f:hot", text="hidden", role="hot_note"),
        Object(id="o:h", name="hidden", concealed=True),
        _edge("^oh", "o:h", "located_at", "p:1"),
        # A promise is the author's plan, so it must not move the thread to another list.
        Thread(id="t:1", summary="t", setup_event_id="e:1", commitment="promised", target_payoff_page=9),
    )
    seen = []
    for records in (public, (*public[:4], *hidden)):
        with MemoryKBStore() as store:
            _put(store, *records)
            kw = {"detail": detail, "limit": limit}
            answers = [
                service.get_pov(store, "c:a", detail=detail),
                service.get_pov(store, "c:a", place_id="p:1", **kw),
                service.run_slice(store, "what_knows", "c:a", **kw),
            ]
            for a in answers:
                a.pop("frontier", None)
                a.get("snapshot", {}).pop("frontier", None)
            seen.append(answers)
    assert seen[0] == seen[1]
    assert seen[0][0]["budget"]["utf8_bytes"] > seen[0][0]["budget"]["chars"]


# --- Detail, ceiling, recall ---------------------------------------------------------------


def test_detail_levels_and_budget(store) -> None:
    quote = SourceSpan(doc_id="ch1", quote="a long passage of prose")
    _put(store, Char(id="c:a", name="Ann"), Event(id="e:1", summary="two\nlines", t_page=1, actors=("c:a",), spans=(quote,)),
         Fact(id="f:1", text="hush", visibility="secret"), _edge("^x1", "e:1", "depends_on", "f:1"))
    full, compact, names = (service.run_slice(store, "trace_back", "e:1", detail=d) for d in ("full", "compact", "names_only"))
    assert parse_dsl(full["dsl"]).nodes["e:1"].spans == (quote,)
    assert compact["dsl"].splitlines() == [
        'e:1 [Event] two lines {"actors":["c:a"],"t_page":1}', "f:1 [Fact secret] hush", "^x1 e:1 -depends_on-> f:1"]
    assert names["dsl"].splitlines() == ["e:1 [Event] two lines", "f:1 [Fact secret] hush", "^x1 e:1 -depends_on-> f:1"]
    sizes = [r["budget"]["est_tokens"] for r in (full, compact, names)]
    assert sizes == sorted(sizes, reverse=True) and len(set(sizes)) == 3
    for r in (full, compact, names):
        b = r["budget"]
        assert b["est_tokens"] == math.ceil(b["utf8_bytes"] / 4) and b["returned_records"] == 3 and not b["truncated"]
    # Writing a shortened line back would erase what it left out, so none of them parses.
    for detail in ("compact", "names_only"):
        for line in render_dsl(store.snapshot(), detail).splitlines():
            with pytest.raises(DSLParseError):
                parse_dsl(line)
    assert service.run_slice(store, "trace_back", "e:1", limit=1)["budget"]["truncated"]


def test_ceiling_and_story_time_reach_every_read(store) -> None:
    _put(
        store,
        Char(id="c:a", name="Ann"),
        Place(id="p:1", name="Hall"),
        Event(id="e:hot", summary="LURID", t_story=1, t_page=1, actors=("c:a",), location_id="p:1",
              content_rating="explicit", spans=(SourceSpan(doc_id="ch", quote="LURID"),)),
        Event(id="e:far", summary="FAR", t_story=9, t_page=1, actors=("c:a",), location_id="p:1"),
        Thread(id="t:1", summary="t", setup_event_id="e:hot", commitment="promised"),
        Fact(id="f:gone", text="LURID", content_rating="explicit", canon_status="shelved", disposition_reason="LURID"),
    )

    def reads(**kw):
        page = {"page": 5, **kw}
        slice_kw = {("as_of_story" if k == "story" else k): v for k, v in kw.items()}
        return json.dumps([
            service.find_in_kb(store, "e:", **kw),
            service.export_mermaid(store, **kw),
            service.export_mermaid(store, center_id="p:1", mode="reader", **page),
            service.get_pov(store, "c:a", **slice_kw),
            service.get_pov(store, "c:a", place_id="p:1", **slice_kw),
            service.run_slice(store, "trace_back", "t:1", **slice_kw),
            service.recall_record(store, "e:hot", **kw),
        ])

    assert "LURID" in reads() and "FAR" in reads()
    assert "LURID" not in reads(max_content_rating="teen")
    assert "FAR" not in reads(story=5)
    assert service.find_in_kb(store, "lurid", max_content_rating="teen")["nodes"] == []
    assert service.find_in_kb(store, "far", story=5)["nodes"] == []
    assert "LURID" not in json.dumps(service.recall_record(store, "f:gone", max_content_rating="teen"))


def test_recall_returns_the_planting_quotes(store) -> None:
    def said(q):
        return (SourceSpan(doc_id="ch1.md", quote=q),)

    _put(
        store,
        Event(id="e:plant", summary="gun shown", t_page=2, spans=said("A gun hung there.")),
        Event(id="e:hint", summary="hint", t_page=1),
        Event(id="e:echo", summary="echo", t_page=5, spans=said("It gleamed.")),
        Event(id="e:cut", summary="cut", t_page=4),
        Event(id="e:pay", summary="bang", t_page=9),
        Thread(id="t:gun", summary="gun", setup_event_id="e:plant", payoff_event_id="e:pay"),
        _edge("^hint", "e:hint", "foreshadows", "t:gun", spans=said("Powder in the air.")),
        _edge("^same", "e:plant", "foreshadows", "t:gun"),
        _edge("^echo", "e:echo", "foreshadows", "e:pay"),
        _edge("^cut", "e:cut", "foreshadows", "t:gun", canon_status="rejected"),
    )
    texts = {"ch1.md": "Powder in the air. A gun hung there."}
    found = service.recall_record(store, "t:gun", texts=texts)
    assert [(p["id"], p["page"], p["via"], [s["quote"] for s in p["spans"]]) for p in found["plants"]] == [
        ("e:hint", 1, ["^hint"], ["Powder in the air."]),
        ("e:plant", 2, ["setup_event_id", "^same"], ["A gun hung there."]),
        ("e:echo", 5, ["^echo"], ["It gleamed."]),
    ]
    live = [p["spans"][0]["live"] for p in found["plants"]]
    assert live[1] == {"status": "clean", "reason": "", "found_at": [{"start": 19, "end": 36}]}
    assert live[2]["status"] == "orphaned" and live[2]["found_at"] == []
    # A shelved idea is still recalled, with why and with what planted it.
    aside = (SetCanonStatusOp(target_id=rid, canon_status="shelved", provenance="author_stated", reason="too neat")
             for rid in ("^hint", "^same", "t:gun"))
    assert store.commit(WriteOpBatch(ops=tuple(aside)), AUTHOR).ok
    shelved = service.recall_record(store, "t:gun")
    assert shelved["canon_status"] == "shelved" and "too neat" in shelved["rendered"]
    assert [p["id"] for p in shelved["plants"]] == ["e:hint", "e:plant", "e:cut", "e:echo"]
