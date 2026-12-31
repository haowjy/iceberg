"""What `to_mermaid` draws, and that a hidden record never changes a byte of a diagram or a search."""

from __future__ import annotations

import json

import pytest
from helpers import put

from iceberg import (
    ProjectionKey,
    TransactionValidationResult,
    project_snapshot,
    service,
)
from iceberg import validator as validator_module
from iceberg.errors import IcebergServiceError
from iceberg.mermaid import to_mermaid
from iceberg.store_loro import MemoryKBStore

BASE = """
:: c:ann [Char committed] {"name":"Ann"}
:: c:bob [Char committed] {"name":"Bob"}
:: c:cat [Char committed] {"name":"Cat"}
:: p:hall [Place committed] {"name":"Hall"}
:: p:port [Place committed] {"name":"Port"}
:: g:watch [Group committed] {"name":"Watch"}
:: o:lamp [Object committed] {"name":"Lamp"}
:: f:oil [Fact committed] {"spans":[{"doc_id":"ch1","end":4,"quote":"lamp","start":0}],"text":"The lamp burns oil"}
:: f:tide [Fact committed] {"text":"The tide is out","visibility":"common"}
:: t:who [Thread committed] {"setup_event_id":"e:meet","summary":"Who did it?"}
:: e:meet [Event committed] {"actors":["c:ann","c:bob"],"location_id":"p:hall","summary":"They meet","t_page":2,"t_story":6}
:: e:past [Event committed] {"actors":["c:ann"],"location_id":"p:port","summary":"Years before","t_page":3,"t_story":1}
:: e:trip [Event committed] {"actors":["c:ann","c:cat"],"location_id":"p:port","summary":"They sail","t_page":4,"t_story":8}
c:ann -located_at-> p:hall ^at_ann [committed] {"valid_from_page":1}
c:bob -located_at-> p:hall ^at_bob [committed] {"valid_from_page":1}
c:cat -located_at-> p:port ^at_cat [committed] {"valid_from_page":1}
o:lamp -located_at-> p:hall ^lamp [committed] {"valid_from_page":1}
p:hall -connected_to-> p:port ^road [committed] {"props":{"door":"open"},"valid_from_page":1}
f:oil -about-> o:lamp ^oil [committed] {"valid_from_page":1}
f:tide -about-> p:port ^tide [committed] {"valid_from_page":1}
c:cat -member_of-> g:watch ^watch [committed] {"valid_from_page":1}
e:meet -foreshadows-> e:trip ^sets_up [committed] {"valid_from_page":1}
believes(c:ann, f:oil, knows_true) ^b_oil [committed] {"acquisition":"assumed","valid_from_page":1}
believes(c:ann, f:tide, unaware) ^b_tide [committed] {"acquisition":"assumed","valid_from_page":1}
reader_knows(f:oil, 3, reliable) ^r_oil [committed] {}
reader_knows(f:tide, 4, reliable) ^r_tide [committed] {"exposure":"buried"}
reader_knows(^road, 2, reliable) ^r_road [committed] {}
reader_knows(o:lamp, 3, reliable) ^r_lamp [committed] {}
signal(tension, -, 0.4) ^sig_tension [committed] {"note":"Meeting opens","t_page":2,"t_story":6}
signal(fortune, c:ann, 0.7) ^sig_fortune [committed] {"note":"Ann gains footing","t_page":3,"t_story":1}
"""
# Each hidden record is tied to one both views can see, so a filter that runs too late shows.
HIDDEN = {
    "secret_fact": """
:: f:killer [Fact committed] {"observable_sign":"UNSEEN smell","text":"UNSEEN killer","visibility":"secret"}
f:killer -about-> o:lamp ^killer [committed] {"valid_from_page":1}
f:killer -about-> p:port ^killer_port [committed] {"valid_from_page":1}
reader_knows(f:killer, 40, reliable) ^r_killer [committed] {}
believes(c:ann, f:killer, suspects) ^guess [committed] {"acquisition":"assumed","valid_from_page":1}
delivery(c:ann, private_speech) ^told [committed] {"fact_id":"f:killer","speech":"UNSEEN","summary":"UNSEEN","valid_from_page":1}
""",
    "secret_thread": """
:: t:a_plot [Thread committed] {"parent_id":"t:who","payoff_event_id":"e:trip","setup_event_id":"e:meet","summary":"UNSEEN plot","visibility":"secret"}
t:a_plot -depends_on-> e:past ^plot [committed] {"valid_from_page":1}
""",
    "covert_and_private_ties": """
:: g:cult [Group committed] {"home_place_id":"p:hall","name":"UNSEEN Cult"}
c:bob -member_of-> g:watch ^spy [committed] {"props":{"covert":true},"valid_from_page":1}
c:bob -relates_to-> c:cat ^affair [committed] {"props":{"frame":"UNSEEN affair","public":false},"valid_from_page":1}
""",
    "concealed_object": """
:: o:knife [Object committed] {"concealed":true,"name":"UNSEEN knife"}
c:bob -holds-> o:knife ^knife [committed] {"valid_from_page":1}
o:knife -located_at-> p:port ^knife_at [committed] {"valid_from_page":1}
f:oil -about-> o:knife ^oil_knife [committed] {"valid_from_page":1}
""",
    "unseen_events": """
:: e:draft [Event committed] {"actors":["c:bob"],"location_id":"p:hall","summary":"UNSEEN draft"}
:: e:late [Event committed] {"actors":["c:bob"],"location_id":"p:port","summary":"UNSEEN future","t_page":50,"t_story":7}
e:late -payoff_for-> e:meet ^late [committed] {"valid_from_page":1}
reader_knows(f:oil, -, reliable) ^r_withheld [committed] {"exposure":"withheld"}
reader_knows(f:oil, 45, reliable) ^r_later [committed] {"exposure":"flagged"}
""",
    "unreferenced_place": """
:: p:lair [Place committed] {"name":"UNSEEN Lair","parent_place_id":"p:hall"}
""",
    "hidden_signals": """
:: c:ghost [Char committed] {"name":"UNSEEN Ghost"}
signal(tension, c:ann, 0.99) ^sig_secret [committed] {"note":"UNSEEN secret","secret":true,"t_page":2}
signal(dread, -, 0.9) ^sig_secret_global [committed] {"note":"UNSEEN dread","secret":true,"t_page":2}
signal(tension, c:ann, 0.95) ^sig_future [committed] {"note":"UNSEEN future","t_page":40}
signal(tension, -, 0.5) ^sig_undated [committed] {"note":"UNSEEN undated","t_story":6}
signal(fortune, c:ghost, -0.8) ^sig_ghost [committed] {"note":"UNSEEN ghost","t_page":2}
""",
}
# These leak only across the two audiences: a reader's view has no beliefs, and Ann's has no trace
# of what the reader was told.
OTHER_AUDIENCE = {
    "pov": """
:: f:irony [Fact committed] {"text":"UNSEEN irony","visibility":"secret"}
reader_knows(f:irony, 3, reliable) ^r_irony [committed] {}
reader_knows(f:oil, 5, reliable) ^r_oil2 [committed] {"exposure":"flagged"}
believes(c:bob, f:oil, misremembers) ^b_bob [committed] {"acquisition":"assumed"}
""",
    "reader": """
believes(c:bob, f:oil, misremembers) ^b_bob [committed] {"acquisition":"assumed"}
believes(c:cat, f:tide, suspects) ^b_cat [committed] {"acquisition":"assumed"}
""",
}
RESTRICTED = {
    "pov": {"mode": "pov", "pov": "c:ann", "page": 10},
    "reader": {"mode": "reader", "page": 10},
}
HIDDEN_IDS = ("f:killer", "t:a_plot", "g:cult", "o:knife", "e:draft", "e:late", "p:lair", "c:ghost")


def _story(*batches):
    return put(MemoryKBStore(), "\n".join((BASE, *batches)))


@pytest.fixture(scope="module")
def stores():
    opened = {
        "public": _story(),
        "all_classes": _story(*HIDDEN.values()),
        **{name: _story(text) for name, text in HIDDEN.items()},
        **{f"other_audience_{mode}": _story(text) for mode, text in OTHER_AUDIENCE.items()},
    }
    yield opened
    for store in opened.values():
        store.close()


def _respond(call, *args, **kw):
    try:
        return json.dumps(call(*args, **kw))
    except IcebergServiceError as exc:
        return f"refused: {exc}"


def _transcript(store, **scope):
    """Every search and diagram a caller could ask for, probes for hidden and missing IDs alike."""
    log = {}
    for text in ("lamp", "lamp p", "Ann Bob Cat Hall", "UNSEEN killer knife lair cult", "e:", "t:a_plot", ""):
        for limit in (1, 3, 15):
            log["find", text, limit] = _respond(service.find_in_kb, store, text, limit=limit, **scope)
        for offset in (0, 1, 3, 20):
            log["find_offset", text, offset] = _respond(
                service.find_in_kb, store, text, limit=2, offset=offset, **scope
            )
        log["find_kinds", text] = _respond(service.find_in_kb, store, text, kinds=("Fact", "Object"), limit=1, **scope)
    for view in ("cluster", "causal", "dynamics"):
        for max_nodes in (2, 35):
            log[view, max_nodes] = _respond(service.export_mermaid, store, view=view, max_nodes=max_nodes, **scope)
        for center in ("c:ann", "c:bob", "p:hall", "o:lamp", "e:meet", "t:who", "x:missing", *HIDDEN_IDS):
            for hops in (0, 1, 2):
                log[view, center, hops] = _respond(
                    service.export_mermaid, store, view=view, center_id=center, hops=hops, **scope
                )
    return log


@pytest.mark.parametrize("mode", RESTRICTED)
@pytest.mark.parametrize("case", (*HIDDEN, "all_classes", "other_audience"))
def test_hidden_records_change_no_search_and_no_diagram(stores, case, mode):
    hiding = stores[f"{case}_{mode}" if case == "other_audience" else case]
    public = _transcript(stores["public"], **RESTRICTED[mode])
    assert _transcript(hiding, **RESTRICTED[mode]) == public
    assert "UNSEEN" not in json.dumps(list(public.values()))
    assert len({public["cluster", c, 1] for c in ("x:missing", *HIDDEN_IDS)}) == 1
    assert "c_ann" in public["cluster", 35] and "o:lamp" in public["find", "lamp", 15]


@pytest.mark.parametrize("case", HIDDEN)
def test_every_hidden_class_would_show_up_if_it_leaked(stores, case):
    assert _transcript(stores[case]) != _transcript(stores["public"])


def _key(store, mode="author", **kw):
    return ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode=mode, **kw)


def test_diagrams_are_plain_text_and_draw_warrants_and_signals():
    with MemoryKBStore() as store:
        put(store, """
:: p:港-1 [Place committed] {"name":"<b>Harbor</b>\\n\\"North\\""}
:: c:林渊 [Char committed] {"name":"Lin Yuan"}
:: f:ev [Fact committed] {"text":"Oil slick"}
:: f:claim [Fact committed] {"text":"Arson"}
:: f:warrant [Fact committed] {"text":"Lamp oil burns <hot>"}
c:林渊 -located_at-> p:港-1 ^at [committed] {}
f:ev -implies-> f:claim ^imp [committed] {}
f:warrant -implies-> ^imp ^war [committed] {}
signal(tension, -, 0.3) ^s1 [committed] {"t_page":1}
signal(tension, -, 0.9) ^s2 [committed] {"t_page":3}
""")
        boxes = to_mermaid(store, _key(store), view="cluster", direction="LR")
        assert boxes.startswith("flowchart LR\n") and "subgraph " in boxes
        assert "<b>" not in boxes and "Harbor 'North'" in boxes

        causal = to_mermaid(store, _key(store), view="causal", direction="TD")
        assert causal.startswith("flowchart TD\n") and '{"warrant: Lamp oil burns"}' in causal
        assert all(link in causal for link in ("-.->|warrants|", "-.->|on|", "-.->|supports|"))

        chart = to_mermaid(store, _key(store), view="dynamics")
        assert chart.startswith("xychart-beta\n") and "x-axis [1, 3]" in chart
        assert 'line "tension" [0.3, 0.9]' in chart

        cut = to_mermaid(store, _key(store), view="causal", max_nodes=2)
        assert "%% Truncated: showing 2 of 5 nodes; pass --center --hops to narrow" in cut


def test_a_broken_rule_is_drawn_in_red(monkeypatch):
    # The store refuses this, so stand in for a file an older validator accepted.
    monkeypatch.setattr(validator_module, "validate_transaction", lambda *a, **k: TransactionValidationResult(ok=True))
    with MemoryKBStore() as store:
        put(store, """
:: e:1 [Event committed] {"summary":"First","t_page":1,"t_story":5}
:: e:2 [Event committed] {"summary":"Second","t_page":2,"t_story":4}
e:2 -caused_by-> e:1 ^bad [committed] {}
""")
        drawn = to_mermaid(store, _key(store), view="cluster")
        assert "R3_TEMPORAL_PARADOX" in drawn and "linkStyle 1 stroke:#dc2626" in drawn


def test_undated_reveals_are_opt_in_and_covert_violations_stay_private():
    with MemoryKBStore() as store:
        put(store, """
:: c:ann [Char committed] {"name":"Ann"}
:: c:bob [Char committed] {"name":"Bob"}
:: g:guild [Group committed] {"name":"Guild"}
:: k:law [Constraint committed] {"name":"Law","statement":"No smuggling."}
:: e:undated [Event committed] {"summary":"Undated scene","actors":["c:ann"]}
:: f:undated [Fact committed] {"text":"Undated clue","visibility":"secret"}
signal(tension, -, 0.5) ^sig_undated [committed] {}
reader_knows(f:undated, -, reliable) ^r_undated [committed] {}
c:bob -violates-> k:law ^v_char_covert [committed] {"props":{"public":false,"cost_paid":true}}
g:guild -violates-> k:law ^v_group_default [committed] {"props":{"cost_paid":true}}
g:guild -violates-> k:law ^v_group_public [committed] {"props":{"public":true,"cost_paid":true}}
c:ann -member_of-> g:guild ^ann_guild [committed] {}
c:bob -member_of-> g:guild ^bob_guild [committed] {}
""")
        undated = {"e:undated", "f:undated", "^sig_undated"}
        reader = {"mode": "reader", "as_of_page": 1}
        assert not undated & project_snapshot(store, _key(store, **reader)).records.keys()
        assert undated <= project_snapshot(store, _key(store, include_undated_reveals=True, **reader)).records.keys()

        ann = project_snapshot(store, _key(store, "pov", pov_char_id="c:ann")).edges
        assert "^v_group_public" in ann and not {"^v_char_covert", "^v_group_default"} & ann.keys()
        assert "^v_char_covert" in project_snapshot(store, _key(store, "pov", pov_char_id="c:bob")).edges


def test_find_pagination_and_zero_leak_parity(stores):
    # Check offset + limit slicing, truncated flag, past-end offset, and negative offset rejection.
    public = stores["public"]
    full = service.find_in_kb(public, "Ann Bob Cat Hall", limit=15)
    ids = [n["node_id"] for n in full["nodes"]]
    assert len(ids) >= 3 and full["truncated"] is False

    page1 = service.find_in_kb(public, "Ann Bob Cat Hall", limit=2, offset=0)
    assert [n["node_id"] for n in page1["nodes"]] == ids[:2] and page1["truncated"] is True

    page2 = service.find_in_kb(public, "Ann Bob Cat Hall", limit=2, offset=2)
    assert [n["node_id"] for n in page2["nodes"]] == ids[2:4]
    assert page2["truncated"] is (len(ids) > 4)

    past = service.find_in_kb(public, "Ann Bob Cat Hall", limit=2, offset=len(ids))
    assert past["nodes"] == [] and past["truncated"] is False

    with pytest.raises(IcebergServiceError, match="offset"):
        service.find_in_kb(public, "Ann", offset=-1)
    with pytest.raises(IcebergServiceError, match="offset"):
        service.find_in_kb(public, "Ann", offset=True)

    # Hidden records must not affect offset, limit, items, or truncated under any restricted scope.
    for mode, scope in RESTRICTED.items():
        base = [
            service.find_in_kb(public, "Ann Bob Cat Hall", limit=1, offset=i, **scope)
            for i in range(4)
        ]
        hidden = [
            service.find_in_kb(stores["all_classes"], "Ann Bob Cat Hall", limit=1, offset=i, **scope)
            for i in range(4)
        ]
        assert hidden == base, f"pagination leaked hidden records in {mode}"
