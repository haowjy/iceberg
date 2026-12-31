"""What a content-rating ceiling and the restricted views let through, field by field."""

from __future__ import annotations

import json
from pathlib import Path

import pytest

from iceberg import (
    AssertEdgeOp,
    CommitContext,
    Constraint,
    LoroKBStore,
    QueryContext,
    RecordDeliveryOp,
    UpsertNodeOp,
    WriteOpBatch,
    validator,
)
from iceberg.clusters.index import project_graph
from iceberg.formal.runner import build_confirmed_formal_spec
from iceberg.ops import AssertReaderKnowledgeOp, AssertSignalOp, SetFormalSpecOp
from iceberg.projection_types import ProjectionKey
from iceberg.projections import _PUBLIC_FIELDS, build_world_packet, project_snapshot
from iceberg.redaction import RATING_RULES, REDACTED, redact_for_rating
from iceberg.schema import (
    BeliefAssertion,
    Char,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    Object,
    Place,
    ReaderAssertion,
    SignalAssertion,
    SourceSpan,
    Thread,
    ThreadStakes,
)
from iceberg.store import deserialize_record, serialize_record

FIXTURES = json.loads(
    (Path(__file__).parent / "fixtures" / "v06_validator_parity_fixtures.json").read_text(encoding="utf-8")
)
RECORD_TYPES = (
    Char,
    Place,
    Object,
    Event,
    Thread,
    Fact,
    Group,
    Constraint,
    EdgeAssertion,
    DeliveryRecord,
    BeliefAssertion,
    ReaderAssertion,
    SignalAssertion,
)
AUTHOR = CommitContext(
    max_provenance="author_stated",
    allow_trust_override=True,
    allow_formal_spec_write=True,
    allow_anachrony_exemption=True,
)

# Fields a restricted view never shows, and fields it shows only without what is hidden.
_HIDDEN_BASE = {"disposition_reason", "scaffolding", "meta", "supersedes"}
_HIDDEN_NODE = _HIDDEN_BASE | {"tags"}
HIDDEN = {
    Char: _HIDDEN_NODE | {"description", "social_role", "public_name"},
    Place: _HIDDEN_NODE,
    Object: _HIDDEN_NODE,
    Event: _HIDDEN_NODE | {"description"},
    Thread: _HIDDEN_NODE
    | {
        "description",
        "projected_outcome",
        "closure_note",
        "stakes",
        "commitment",
        "target_payoff_page",
        "last_touched_page",
        "needs_plant_before_page",
    },
    Fact: _HIDDEN_NODE | {"description", "role", "mutability", "decay_after_story"},
    Group: _HIDDEN_NODE
    | {
        "description",
        "frame_id",
        "variance",
        "attestation",
        "valid_from_story",
        "valid_until_story",
        "valid_from_page",
        "valid_until_page",
        "aliases",
        "lang",
        "impulse",
        "leader_id",
        "home_place_id",
        "dissolved",
    },
    Constraint: _HIDDEN_NODE | {"locked_hashes", "formal_spec"},
    **dict.fromkeys(RECORD_TYPES[8:], _HIDDEN_BASE),
}
FILTERED = {
    **dict.fromkeys(RECORD_TYPES, {"spans", "frame_id"}),
    Group: {"spans"},
    Char: {"spans", "frame_id", "skills_and_limits", "boundaries", "voice_notes", "wants", "motive", "wound",
           "blind_spots"},
    Place: {"spans", "frame_id", "parent_place_id"},
    Event: {
        "spans",
        "frame_id",
        "location_id",
        "referenced_event_id",
        "actors",
        "participants",
        "observers",
        "kills",
        "posthumous_actors",
        "mentions",
    },
    Thread: {"spans", "frame_id", "parent_id", "setup_event_id", "payoff_event_id", "closed_by"},
    Constraint: {"spans", "frame_id", "enforced_by", "forbids_tags"},
    EdgeAssertion: {"spans", "frame_id", "props"},
    DeliveryRecord: {"spans", "frame_id", "event_id", "addressed_to"},
    BeliefAssertion: {"spans", "frame_id", "source_event", "origin_event_id", "delivery_id"},
    ReaderAssertion: {"spans", "frame_id", "narrator_id"},
}


@pytest.mark.parametrize("kind", RECORD_TYPES, ids=lambda t: t.__name__)
def test_every_field_is_classified(kind) -> None:
    fields = set(kind.model_fields)
    assert set(RATING_RULES[kind]) == fields, "classify the field in redaction.RATING_RULES"
    public, filtered, hidden = _PUBLIC_FIELDS[kind], FILTERED[kind], HIDDEN[kind]
    assert public | filtered | hidden == fields, "decide what restricted views do with the field"
    assert not (public & hidden or filtered & hidden or public & filtered)


PROSE = "UNSPEAKABLE"
SPAN = (SourceSpan(doc_id="ch1", quote=PROSE),)
COMMON = {"content_rating": "explicit", "disposition_reason": PROSE, "spans": SPAN, "meta": {"note": PROSE}}


def _explicit_records():
    node = {**COMMON, "description": PROSE}
    return (
        Char(id="c:a", name="Ann", voice_notes=(PROSE,), motive=PROSE, wound=PROSE, wants=(PROSE,),
             boundaries=(PROSE,), blind_spots=(PROSE,), skills_and_limits=(PROSE,), social_role=PROSE, **node),
        Place(id="p:1", name="Hall", **node),
        Object(id="o:1", name="Key", **node),
        Event(id="e:1", summary=PROSE, t_story=1, t_page=1, location_id="p:1", actors=("c:a",), mentions=("o:1",),
              staging_mode="flashback", staging_pos=2, temporal_rel=PROSE, duration_mode=PROSE, **node),
        Fact(id="f:1", text=PROSE, observable_sign=PROSE, visibility="secret", role="clue", **node),
        Thread(id="t:1", summary=PROSE, projected_outcome=PROSE, visible_sign=PROSE, closure_note=PROSE,
               setup_event_id="e:1", target_payoff_page=9,
               stakes=ThreadStakes(at_risk=("c:a",), cost_if_fail=PROSE, gain_if_succeed=PROSE), **node),
        Group(id="g:1", name="Watch", group_kind=PROSE, public_face=PROSE, impulse=PROSE, leader_id="c:a", **node),
        Constraint(id="k:1", name="Law", statement=PROSE, cost_or_consequence=PROSE, observable_sign=PROSE,
                   exception_or_dissent=PROSE, forbids_tags=("x",), locked_hashes={"ch1:0:3": PROSE}, **node),
        EdgeAssertion(id="^v", src="e:1", rel="violates", dst="k:1",
                      props={"cost_paid": True, "waiver_ref": "f:1", "waiver_scope": PROSE, "cost_note": PROSE,
                             "someone_elses_key": PROSE}, **COMMON),
        EdgeAssertion(id="^rel", src="c:a", rel="relates_to", dst="g:1",
                      props={"trust": -1, "public": True, "status_label": PROSE, "frame": PROSE}, **COMMON),
        DeliveryRecord(id="^d", recipient_id="c:a", fact_id="f:1", channel="private_speech", summary=PROSE,
                       speech=PROSE, **COMMON),
        BeliefAssertion(id="^b", holder="c:a", target="f:1", epistemic_state="knows_true", value=PROSE,
                        acquisition="told_by", delivery_id="^d", **COMMON),
        ReaderAssertion(id="^r", target="f:1", revealed_at_page=1, framing=PROSE, **COMMON),
        SignalAssertion(id="^s", concept="dread", value=0.5, phase_label=PROSE, note=PROSE, **COMMON),
    )


def test_redaction_clears_prose_and_keeps_structure() -> None:
    for rec in _explicit_records():
        out = redact_for_rating(rec, "mature")
        assert PROSE in serialize_record(rec) and PROSE not in serialize_record(out)
        assert deserialize_record(_map(rec), serialize_record(out)) == out
        assert redact_for_rating(rec, "explicit") is rec
        for name in ("id", "canon_status", "provenance", "content_rating"):
            assert getattr(out, name) == getattr(rec, name)
    by_id = {r.id: redact_for_rating(r, "general") for r in _explicit_records()}
    assert by_id["e:1"].summary == by_id["^d"].speech == by_id["k:1"].cost_or_consequence == REDACTED
    assert by_id["e:1"].mentions == ("o:1",) and by_id["e:1"].staging_mode == "flashback"
    assert by_id["t:1"].stakes.at_risk == ("c:a",) and by_id["t:1"].target_payoff_page == 9
    assert by_id["^v"].props == {"cost_paid": True, "waiver_ref": "f:1"}
    assert by_id["^rel"].props == {"trust": -1, "public": True}


def test_empty_prose_stays_empty() -> None:
    silent = DeliveryRecord(id="^d", recipient_id="c:a", channel="private_speech", summary="s", speech="  ",
                            content_rating="explicit")
    assert redact_for_rating(silent, "teen").speech is None
    free = Constraint(id="k:1", name="K", statement="s", content_rating="explicit")
    assert redact_for_rating(free, "teen").cost_or_consequence == ""


def _map(rec) -> str:
    return {
        EdgeAssertion: "edges",
        DeliveryRecord: "deliveries",
        BeliefAssertion: "beliefs",
        ReaderAssertion: "reader",
        SignalAssertion: "signals",
    }.get(type(rec), "nodes")


def test_redaction_keeps_every_diagnostic() -> None:
    """Over every parity fixture: rate all records explicit, redact, and validate again."""
    compared = 0
    for case in FIXTURES["cases"]:
        try:
            records = {
                name: {rid: deserialize_record(name, raw) for rid, raw in entries.items()}
                for name, entries in case["maps"].items()
            }
        except ValueError:
            continue  # Malformed on purpose; it never reaches a snapshot.
        if any(r == "E2_INVALID_SPAN" for r, _, _ in case["expected_rule_ids"]):
            continue
        rated = {
            name: {rid: r.model_copy(update={"content_rating": "explicit"}) for rid, r in entries.items()}
            for name, entries in records.items()
        }
        results = []
        for clean in (lambda r: r, lambda r: redact_for_rating(r, "general")):
            maps = {name: {rid: serialize_record(clean(r)) for rid, r in e.items()} for name, e in rated.items()}
            found = validator.validate_raw_maps(
                maps, pack=case["pack"], historical_status=case.get("historical_status")
            )
            results.append([(d.code, d.severity, d.subject_id, d.field, d.witness_ids) for d in found.diagnostics])
        assert results[0] == results[1], case["name"]
        compared += bool(results[0])
    assert compared > 40


@pytest.fixture
def store(tmp_path):
    with LoroKBStore(tmp_path / "main.loro") as kb:
        yield kb


def _op(rec):
    match rec:
        case EdgeAssertion():
            return AssertEdgeOp(edge=rec)
        case DeliveryRecord():
            return RecordDeliveryOp(delivery=rec)
        case ReaderAssertion():
            return AssertReaderKnowledgeOp(assertion=rec)
        case SignalAssertion():
            return AssertSignalOp(signal=rec)
    return UpsertNodeOp(node=rec)


def _commit(store, *records, ctx=AUTHOR):
    result = store.commit(WriteOpBatch(ops=tuple(_op(r) for r in records)), ctx)
    assert result.ok, result.diagnostics
    return result


def _key(store, mode="author", **kw):
    return ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode=mode, **kw)


def test_ceiling_holds_on_every_read_path(store) -> None:
    hidden = Fact(id="f:trace", text=PROSE, visibility="secret", observable_sign=PROSE, content_rating="explicit")
    # Beliefs need no op of their own here; the rest covers every other map.
    _commit(store, hidden, *(r for r in _explicit_records() if not isinstance(r, BeliefAssertion)))
    ceiling = {"max_content_rating": "mature"}
    snap = store.snapshot(QueryContext(**ceiling))
    assert snap.nodes["f:1"].text == REDACTED
    assert PROSE not in snap.model_dump_json()
    assert PROSE in store.snapshot(QueryContext(max_content_rating="explicit")).model_dump_json()
    assert PROSE in store.snapshot().model_dump_json()
    for mode in ({"mode": "author"}, {"mode": "pov", "pov_char_id": "c:a"}, {"mode": "reader", "as_of_syuzhet_page": 5}):
        view = project_snapshot(store, _key(store, **mode, **ceiling))
        assert view.nodes and PROSE not in view.model_dump_json()
    packet = build_world_packet(store, "p:1", ("c:a",), QueryContext(**ceiling), pov_char_id="c:a")
    assert packet.traces == () and PROSE not in packet.render()
    assert build_world_packet(store, "p:1", ("c:a",), pov_char_id="c:a").traces

    full, capped = (project_graph(store, _key(store, **kw)) for kw in ({}, ceiling))
    assert [d.code for d in full.diagnostics.diagnostics] == [d.code for d in capped.diagnostics.diagnostics]


def test_formal_rule_is_neither_stale_nor_quoted_under_a_ceiling(store) -> None:
    pytest.importorskip("clingo")
    from iceberg.formal.runner import verify
    from iceberg.formal.schema import ScenarioSpec

    _commit(
        store,
        Event(id="e:plant", summary="A gun on the wall", t_story=0),
        Thread(id="t:gun", summary=PROSE, setup_event_id="e:plant", content_rating="explicit"),
        Constraint(id="k:close", name="Closure", statement="Every gun fires"),
    )
    snap = store.snapshot()
    spec = build_confirmed_formal_spec(
        snap.nodes["k:close"], snap, "story.chekhov_closure", {"thread": "t:gun", "deadline": 1}
    )
    assert PROSE in spec.plain_english_gloss
    assert store.commit(WriteOpBatch(ops=(SetFormalSpecOp(target_id="k:close", formal_spec=spec),)), AUTHOR).ok
    redacted = store.snapshot(QueryContext(max_content_rating="general"))
    assert redacted.nodes["k:close"].formal_spec.plain_english_gloss == REDACTED

    def check(ceiling):
        scenario = ScenarioSpec(
            scenario_id="s",
            projection=_key(store, max_content_rating=ceiling),
            horizon=2,
            allowed_action_schemas=(),
            check_kind="chekhov_closure",
            goal_or_violation_id="k:close",
        )
        return verify(store, scenario)

    full, capped = check(None), check("general")
    assert (full.status, capped.status) == ("FAIL", "FAIL"), (full, capped)
    assert PROSE in full.model_dump_json() and PROSE not in capped.model_dump_json()
    _commit(store, snap.nodes["t:gun"].model_copy(update={"commitment": "dropped"}))
    assert check(None).inconclusive_reason == "not_exercised"


def test_restricted_views_hide_planning_and_hidden_references(store) -> None:
    plan = {"disposition_reason": PROSE, "scaffolding": True}
    secret = Fact(id="f:secret", text=PROSE, visibility="secret", provenance="author_stated")
    _commit(
        store,
        Char(id="c:a", name="Ann"),
        Char(id="c:b", name="Bob"),
        Place(id="p:1", name="Hall"),
        secret,
        Fact(id="f:open", text="known", visibility="common", mutability="invariant", provenance="author_stated", role="tombstone", **plan),
        Fact(id="f:rots", text="fresh", visibility="common", valid_from_story=0, decay_after_story=4),
        Constraint(id="k:1", name="Law", statement="No", locked_hashes={"ch1:0:3": PROSE}),
        Event(id="e:1", summary="s", t_story=1, t_page=2, location_id="p:1", actors=("c:a",),
              mentions=("c:b", "f:secret", "p:1")),
        Thread(id="t:1", summary="t", setup_event_id="e:1", commitment="promised", target_payoff_page=40,
               last_touched_page=2, needs_plant_before_page=3, **plan),
        EdgeAssertion(id="^v1", src="e:1", rel="violates", dst="k:1", valid_from_page=2,
                      props={"public": True, "waiver_ref": "f:secret", "cost_note": PROSE, "waiver_scope": PROSE,
                             "author_note": PROSE}),
        EdgeAssertion(id="^v2", src="c:a", rel="violates", dst="k:1", valid_from_page=2,
                      props={"waiver_ref": "k:1", "cost_note": "an arm"}),
    )
    for mode in ({"mode": "pov", "pov_char_id": "c:a"}, {"mode": "reader", "as_of_syuzhet_page": 9}):
        view = project_snapshot(store, _key(store, **mode))
        text = view.model_dump_json()
        assert PROSE not in text and "f:secret" not in text
        assert view.edges["^v1"].props == {"public": True}
        assert view.edges["^v2"].props == {"waiver_ref": "k:1", "cost_note": "an arm"}
        assert "f:secret" not in view.nodes["e:1"].mentions and "p:1" in view.nodes["e:1"].mentions
        thread = view.nodes["t:1"]
        assert (thread.commitment, thread.target_payoff_page, thread.last_touched_page) == ("ambient", None, None)
        assert thread.needs_plant_before_page is None and not thread.scaffolding
        assert view.nodes["k:1"].locked_hashes == {}
    pov = project_snapshot(store, _key(store, "pov", pov_char_id="c:a"))
    assert (pov.nodes["f:open"].mutability, pov.nodes["f:open"].role) == ("evolving", None)
    assert pov.nodes["f:rots"].decay_after_story is None
    # Nobody told Ann's view what the reader knows, so it cannot say a waiver was unforeshadowed.
    assert not project_graph(store, _key(store, "pov", pov_char_id="c:a")).alerts
    assert project_graph(store, _key(store)).alerts


@pytest.mark.parametrize("mode", [{"mode": "pov", "pov_char_id": "c:a"}, {"mode": "reader", "as_of_syuzhet_page": 9}])
def test_tags_and_frames_name_no_hidden_record(store, mode) -> None:
    shown = {"t_story": 1, "t_page": 2, "actors": ("c:a",)}
    law = Constraint(id="k:1", name="Law", statement="No", layer="contract", rigor="soft",
                     forbids_tags=("gore", "speak_for:c:twist", "speak_for:c:a"))
    _commit(
        store,
        Char(id="c:a", name="Ann"),
        Char(id="c:twist", name="Twist"),
        Event(id="e:unseen", summary="s", t_story=3, t_page=30, actors=("c:twist",)),
        law,
        Event(id="e:tale", summary="s", **shown),
        Event(id="e:in_tale", summary="s", frame_id="e:tale", **shown),
        Event(id="e:in_unseen", summary="s", frame_id="e:unseen", **shown),
        Event(id="e:in_person", summary="s", frame_id="c:twist", **shown),
        EdgeAssertion(id="^v", src="e:tale", rel="violates", dst="k:1", frame_id="c:twist", valid_from_page=2,
                      props={"public": True}),
    )
    view = project_snapshot(store, _key(store, **mode))
    text = view.model_dump_json()
    assert "twist" not in text and "e:unseen" not in text
    # A lock on speech is the author's business even when its character is in view.
    assert view.nodes["k:1"].forbids_tags == ("gore",)
    assert view.nodes["e:in_tale"].frame_id == "e:tale"
    assert view.nodes["e:in_unseen"].frame_id is None and view.edges["^v"].frame_id is None
    assert project_snapshot(store, _key(store)).nodes["k:1"].forbids_tags == law.forbids_tags


def test_mentions_and_dreams_witness_nothing(store) -> None:
    _commit(
        store,
        *(Char(id=f"c:{x}", name=x) for x in "abd"),
        Event(id="e:talk", summary="gossip", actors=("c:a",), mentions=("c:b",)),
        Event(id="e:dream", summary="nightmare", actors=("c:a", "c:b", "c:d"), staging_mode="dream"),
        DeliveryRecord(id="^d", recipient_id="c:d", event_id="e:dream", channel="visual_action", summary="dreams it"),
    )
    seen = {
        c: {n for n in project_snapshot(store, _key(store, "pov", pov_char_id=c)).nodes if n.startswith("e:")}
        for c in ("c:a", "c:b", "c:d")
    }
    assert seen == {"c:a": {"e:talk"}, "c:b": set(), "c:d": {"e:dream"}}
