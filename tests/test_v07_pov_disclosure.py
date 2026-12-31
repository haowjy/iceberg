"""What reaches a character's view, and when: nothing without a reason, and nothing before its time."""

from __future__ import annotations

import pytest
from fastmcp import Client

from iceberg import MemoryKBStore, ProjectionKey, build_world_packet, project_snapshot, service
from iceberg.mcp_server import create_mcp_server
from iceberg.schema import CommitContext, QueryContext
from iceberg.validator import validate_raw_maps

AUTHOR = CommitContext(max_provenance="author_stated", allow_trust_override=True)
CAST = """
:: c:ann [Char committed] {"name":"Ann"}
:: c:bob [Char committed] {"name":"Bob"}
:: p:hall [Place committed] {"name":"Hall"}
"""


@pytest.fixture
def story():
    opened = []

    def make(text):
        store = MemoryKBStore()
        opened.append(store)
        service.apply_batch(store, CAST + text, commit_ctx=AUTHOR)
        return store

    yield make
    for store in opened:
        store.close()


def _view(store, mode="pov", **kw):
    who = {"pov_char_id": kw.pop("who", "c:bob")} if mode == "pov" else {}
    key = ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode=mode, **who, **kw)
    return project_snapshot(store, key)


def _ids(snap):
    return set(snap.records)


def _pov(store, **kw):
    """Everything `ikb pov` can print for Bob, alone and in the hall with Ann."""
    return [
        service.get_pov(store, "c:bob", detail=detail, **scene, **kw)
        for detail in ("full", "compact", "names_only")
        for scene in ({}, {"place_id": "p:hall", "char_ids": ["c:ann"]})
    ]


def test_only_common_records_reach_a_character_without_a_reason(story):
    store = story("""
:: f:local [Fact committed] {"text":"UNSEEN fact"}
:: f:common [Fact committed] {"text":"Water is wet","visibility":"common"}
:: e:elsewhere [Event committed] {"summary":"UNSEEN event","actors":["c:ann"]}
:: e:here [Event committed] {"summary":"Bob waits","actors":["c:bob"]}
:: t:local [Thread committed] {"summary":"UNSEEN thread"}
:: t:elsewhere [Thread committed] {"summary":"UNSEEN question","setup_event_id":"e:elsewhere"}
:: t:witnessed [Thread committed] {"summary":"Who is late?","setup_event_id":"e:here"}
:: t:secret [Thread committed] {"summary":"UNSEEN plot","setup_event_id":"e:here","visibility":"secret"}
:: t:common [Thread committed] {"summary":"Will the war end?","visibility":"common"}
f:local -about-> c:bob ^about [committed] {}
""")
    assert {i for i in _ids(_view(store)) if i[:2] in ("f:", "t:", "e:")} == {
        "f:common", "e:here", "t:witnessed", "t:common"}
    assert "UNSEEN" not in str(_pov(store))


def test_secret_threads_wait_for_an_explicit_reader_reveal(story):
    store = story("""
:: e:setup [Event committed] {"summary":"Ann waits","t_page":1}
:: t:question [Thread committed] {"summary":"Who will arrive?","visibility":"secret","setup_event_id":"e:setup"}
:: t:other [Thread committed] {"summary":"Why?","visibility":"secret"}
reader_knows(t:question, 2, reliable) ^r1 [committed] {}
reader_knows(t:other, 2, reliable) ^r2 [committed] {}
""")
    revealed = {"t:question", "t:other", "^r1", "^r2"}
    assert not revealed & _ids(_view(store, "reader", as_of_syuzhet_page=1))
    assert revealed <= _ids(_view(store, "reader", as_of_syuzhet_page=2))
    assert not revealed & _ids(_view(store, as_of_syuzhet_page=2))


def test_other_characters_get_the_public_name_and_role_only(story):
    store = story("""
:: c:amber [Char committed] {"name":"UNSEEN clone","aliases":["UNSEEN alias"],"public_name":"Amber","public_role":"Clerk","social_role":"UNSEEN role","skills_and_limits":["UNSEEN skill"],"boundaries":["UNSEEN boundary"],"voice_notes":["UNSEEN voice"]}
c:amber -located_at-> p:hall ^at [committed] {"valid_from_page":1}
c:bob -located_at-> p:hall ^bob_at [committed] {"valid_from_page":1}
reader_knows(c:amber, 1, reliable) ^r [committed] {}
""")
    for view in (_view(store), _view(store, "reader", as_of_syuzhet_page=1)):
        amber = view.nodes["c:amber"]
        assert (amber.name, amber.public_role, amber.aliases) == ("Amber", "Clerk", ())
        assert "UNSEEN" not in view.model_dump_json()
    own = _view(store, who="c:amber").nodes["c:amber"]
    assert own.skills_and_limits and own.boundaries and own.voice_notes
    assert "UNSEEN clone" not in own.model_dump_json()


def test_a_hunch_of_their_own_is_theirs_to_see(story):
    store = story("""
:: f:bob_hunch [Fact committed] {"text":"The cook is hiding something"}
:: f:sure [Fact committed] {"text":"The door was open"}
believes(c:bob, f:bob_hunch, suspects) ^b1 [committed] {"acquisition":"inferred"}
believes(c:bob, f:sure, knows_true) ^b2 [committed] {"acquisition":"assumed"}
""")
    assert {"f:bob_hunch", "f:sure", "^b1", "^b2"} <= _ids(_view(store))
    assert not {"f:bob_hunch", "f:sure"} & _ids(_view(store, who="c:ann"))
    shown = service.get_pov(store, "c:bob", detail="compact")["rendered"]
    assert "certain" in shown and "knows_true" not in shown


BLIND = ("suspects", "uncertain", "believes_false", "misremembers", "unaware")


@pytest.mark.parametrize("state", BLIND)
def test_a_secret_changes_nothing_in_the_view_of_someone_who_does_not_know_it(story, state):
    secret = """
:: f:secret [Fact committed] {"text":"%s","observable_sign":"%s","visibility":"secret"}
:: t:secret [Thread committed] {"summary":"%s","visible_sign":"%s","visibility":"secret"}
f:secret -about-> c:bob ^about [committed] {}
believes(c:bob, f:secret, %s) ^b [committed] {"acquisition":"assumed","value":"%s"}
"""
    one, other = (story(secret % (*[t] * 4, state, t)) for t in ("UNSEEN one", "UNSEEN and rather longer"))
    bare = story("")
    assert _pov(one) == _pov(other) == _pov(bare)


@pytest.mark.parametrize("state", ("believes_false", "misremembers", "unaware"))
def test_being_wrong_or_unaware_never_shows_the_record(story, state):
    store = story(f"""
:: f:truth [Fact committed] {{"text":"UNSEEN truth"}}
:: t:truth [Thread committed] {{"summary":"UNSEEN question"}}
believes(c:bob, f:truth, {state}) ^b1 [committed] {{"acquisition":"assumed"}}
believes(c:bob, t:truth, {state}) ^b2 [committed] {{"acquisition":"assumed"}}
""")
    assert not {"f:truth", "t:truth", "^b1", "^b2"} & _ids(_view(store))
    assert "UNSEEN" not in str(_pov(store))


@pytest.mark.parametrize("state", BLIND)
def test_the_author_is_told_a_belief_aims_at_a_secret(story, state):
    text = """
:: f:secret [Fact committed] {"text":"x","visibility":"%s"}
believes(c:bob, f:secret, %s) ^b [committed] {"acquisition":"assumed"}
"""
    def codes(visibility):
        found = validate_raw_maps(story(text % (visibility, state)).raw_maps()).diagnostics
        return [(d.code, d.severity) for d in found]

    assert codes("secret") == ([] if state == "unaware" else [("belief-on-hidden-secret", "warning")])
    assert codes("local") == []


CUTS = {"page": {"as_of_syuzhet_page": 101}, "story": {"as_of_fabula_story": 101}}


def test_a_record_waits_for_the_latest_of_its_dates(story):
    store = story("""
:: e:late [Event committed] {"summary":"LATER","valid_from_page":1,"t_page":301,"actors":["c:bob"]}
:: f:told [Fact committed] {"text":"LATER told","valid_from_page":1}
:: t:late [Thread committed] {"summary":"LATER thread","valid_from_page":1,"setup_event_id":"e:late"}
delivery(c:bob, audible_speech) ^d [committed] {"valid_from_page":1,"event_id":"e:late","fact_id":"f:told","speech":"LATER","summary":"LATER"}
believes(c:bob, f:told, knows_true) ^b [committed] {"valid_from_page":1,"acquisition":"told_by","delivery_id":"^d"}
reader_knows(f:told, 1, reliable) ^r [committed] {}
""")
    late = {"e:late", "f:told", "t:late", "^d", "^b"}
    assert not late & _ids(_view(store, **CUTS["page"]))
    assert late <= _ids(_view(store, as_of_syuzhet_page=301))
    assert not {"e:late", "t:late"} & _ids(_view(store, "reader", **CUTS["page"]))
    assert not {"e:late", "t:late", "^d", "^b"} & _ids(store.snapshot(QueryContext(as_of_page=101)))


@pytest.mark.parametrize("cut", CUTS)
def test_undated_records_are_left_out_of_a_cut_view(story, cut):
    store = story("""
:: f:axiom [Fact committed] {"text":"Magic costs blood","visibility":"common"}
:: f:other [Fact committed] {"text":"Magic is free","visibility":"common"}
:: f:when [Fact committed] {"text":"LATER fact"}
:: t:when [Thread committed] {"summary":"LATER thread","visibility":"common"}
believes(c:bob, f:when, knows_true) ^belief [committed] {"acquisition":"assumed"}
f:other -refutes-> f:axiom ^refutes [committed] {}
c:bob -located_at-> p:hall ^at [committed] {}
c:bob -relates_to-> c:ann ^bond [committed] {"props":{"status_label":"LATER married"}}
""")
    undated = {"f:when", "t:when", "^belief", "^refutes", "^at", "^bond"}
    assert undated <= _ids(_view(store))
    view = _view(store, **CUTS[cut])
    assert _ids(view) == {"c:bob", "f:axiom", "f:other"} and "LATER" not in view.model_dump_json()
    if cut == "page":
        assert not undated & _ids(_view(store, "reader", **CUTS[cut]))
    # The author is planning, so their own cut view still shows what has no date.
    assert undated <= _ids(_view(store, "author", **CUTS[cut]))


FLASHBACK = CAST + """
:: e:confession [Event committed] {"summary":"LATER confession","t_story":100,"t_page":5,"actors":["c:ann","c:bob"]}
:: e:childhood [Event committed] {"summary":"They play in the hall","t_story":1,"t_page":10,"location_id":"p:hall","actors":["c:ann","c:bob"]}
:: f:secret [Fact committed] {"text":"LATER: Ann is the heir","visibility":"secret"}
delivery(c:bob, private_speech) ^told [committed] {"event_id":"e:confession","fact_id":"f:secret","speech":"LATER","summary":"LATER"}
believes(c:bob, f:secret, knows_true) ^knows [committed] {"acquisition":"told_by","delivery_id":"^told"}
"""


async def test_a_flashback_hides_what_was_learned_later(tmp_path):
    kb = tmp_path / "kb.loro"
    service.init_kb(kb)
    store = service.open_store(kb)
    service.apply_batch(store, FLASHBACK)
    now, then = (str(_pov(store, as_of_page=10, **story)) for story in ({}, {"as_of_story": 1}))
    assert "Ann is the heir" in now
    assert "They play in the hall" in then and "LATER" not in then

    server = create_mcp_server(kb, profile="pov-read", lock_mode="pov", lock_pov="c:bob", lock_story=1)
    async with Client(server) as client:
        answers = [
            str(await client.call_tool(name, args))
            for name, args in (("ikb_pov", {}), ("ikb_find", {"query": "Ann heir confession"}),
                               ("ikb_expand", {"cluster_id": "place:p:hall"}))
        ]
    assert "They play in the hall" in answers[0] and "LATER" not in "".join(answers)


def test_signs_of_hidden_records_are_not_shown(story):
    store = story("""
:: f:local [Fact committed] {"text":"UNSEEN","observable_sign":"UNSEEN smell"}
:: f:secret [Fact committed] {"text":"UNSEEN","observable_sign":"UNSEEN stain","visibility":"secret"}
:: t:secret [Thread committed] {"summary":"UNSEEN","visible_sign":"UNSEEN flicker","visibility":"secret"}
:: f:common [Fact committed] {"text":"It rains","observable_sign":"Wet cloaks","visibility":"common"}
""")
    packet = build_world_packet(store, "p:hall", ["c:ann"], pov_char_id="c:bob", limit=6)
    assert [t.text for t in packet.traces] == ["Wet cloaks"] and not packet.truncated
    assert "UNSEEN" not in packet.model_dump_json() + packet.render()
