"""Hidden records must not change one byte of what a restricted view returns.

Each case compares a public story with the same story plus hidden records, over every
endpoint, page and error path.
"""

from __future__ import annotations

import json

import pytest

from iceberg import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    BeliefAssertion,
    Char,
    CommitContext,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    FormalRuleSpec,
    Group,
    MemoryKBStore,
    Object,
    Place,
    ProjectionKey,
    ReaderAssertion,
    RecordDeliveryOp,
    SetFormalSpecOp,
    SourceSpan,
    Thread,
    UpsertNodeOp,
    WriteOpBatch,
    project_snapshot,
)
from iceberg.clusters import (
    ClusterError,
    ViewQuery,
    build_cluster_index,
    expand_cluster,
    find_nodes,
    get_spans,
    list_clusters,
    neighbors,
)

LENSES = ("place", "group", "arc")


def _node(node):
    return UpsertNodeOp(node=node)


def _edge(eid, src, rel, dst, **props):
    return AssertEdgeOp(edge=EdgeAssertion(id=eid, src=src, rel=rel, dst=dst, props=props, valid_from_page=1))


def _shown(rid, target, page=None, exposure="prominent"):
    return AssertReaderKnowledgeOp(
        assertion=ReaderAssertion(id=rid, target=target, revealed_at_page=page, exposure=exposure)
    )


def _law(formal_spec=None):
    return _node(Constraint(id="k:law", name="Law", statement="No blades indoors.", formal_spec=formal_spec))


BASE = (
    _node(Char(id="c:ann", name="Ann")),
    _node(Char(id="c:bob", name="Bob")),
    _node(Char(id="c:cat", name="Cat")),
    _node(Place(id="p:town", name="Town")),
    _node(Place(id="p:hall", name="Hall", parent_place_id="p:town")),
    _node(Place(id="p:port", name="Port")),
    _node(Group(id="g:guild", name="Guild")),
    _node(Group(id="g:watch", name="Watch")),
    _node(Object(id="o:lamp", name="Lamp")),
    _node(
        Fact(
            id="f:oil",
            text="The lamp burns oil",
            visibility="common",
            spans=(SourceSpan(doc_id="ch1", start=0, end=4, quote="lamp"), SourceSpan(doc_id="ch1", start=9, end=12)),
        )
    ),
    _node(Thread(id="t:who", summary="Who did it?", setup_event_id="e:meet")),
    _node(Thread(id="t:why", summary="Why the lamp?", parent_id="t:who", setup_event_id="e:trip")),
    _node(
        Event(
            id="e:meet", summary="They meet", t_page=2, t_story=2, location_id="p:hall",
            actors=("c:ann", "c:bob"), observers=("c:cat",),
        )
    ),
    _node(Event(id="e:trip", summary="They sail", t_page=4, t_story=4, location_id="p:port", actors=("c:ann", "c:cat"))),
    _edge("^at_ann", "c:ann", "located_at", "p:hall"),
    _edge("^at_bob", "c:bob", "located_at", "p:hall"),
    _edge("^at_cat", "c:cat", "located_at", "p:port"),
    _edge("^lamp", "o:lamp", "located_at", "p:hall"),
    _edge("^road", "p:hall", "connected_to", "p:port", door="open"),
    _edge("^guild", "c:ann", "member_of", "g:guild"),
    _edge("^watch", "c:cat", "member_of", "g:watch"),
    _edge("^rivals", "g:guild", "relates_to", "g:watch", public=True),
    _edge("^oil", "f:oil", "about", "o:lamp"),
    _edge("^oil_meet", "f:oil", "about", "e:meet"),
    _edge("^law", "c:ann", "bound_by", "k:law"),
    _edge("^broke", "e:meet", "violates", "k:law", cost_paid=True),
    _edge("^sets_up", "e:meet", "foreshadows", "e:trip"),
    _shown("^r_oil", "f:oil", 3),
    _shown("^r_lamp", "o:lamp", 3),
    _shown("^r_guild", "^guild", 2),
    _shown("^r_watch", "^watch", 2),
    _shown("^r_road", "^road", 2),
    _shown("^r_town", "p:town", 2),
)

# Everything below is attached to records both views can see, so a filter that runs too
# late shows up in a count, a port, a bridge or a rank.
HIDDEN = {
    "secret_fact": (
        _node(Fact(id="f:killer", text="UNSEEN lamp killer", visibility="secret", observable_sign="UNSEEN smell")),
        _edge("^killer", "f:killer", "about", "c:bob"),
        _edge("^killer_oil", "f:killer", "implies", "f:oil"),
        _shown("^r_killer", "f:killer", 40),
        # Ann was told and suspects it, but does not know it to be true.
        RecordDeliveryOp(
            delivery=DeliveryRecord(
                id="^told", recipient_id="c:ann", fact_id="f:killer", channel="private_speech",
                speech="UNSEEN", summary="UNSEEN", valid_from_page=1,
            )
        ),
        AssertBeliefOp(
            belief=BeliefAssertion(
                id="^guess", holder="c:ann", target="f:killer", epistemic_state="suspects", acquisition="assumed",
                valid_from_page=1,
            )
        ),
    ),
    "secret_thread": (
        _node(Thread(id="t:plot", summary="UNSEEN plot", visibility="secret", parent_id="t:who", setup_event_id="e:meet",
                     visible_sign="UNSEEN flicker")),
        _edge("^plot", "t:plot", "depends_on", "e:trip"),
    ),
    "covert_membership": (
        _node(Group(id="g:cult", name="UNSEEN Cult", home_place_id="p:hall")),
        _edge("^spy", "c:bob", "member_of", "g:watch", covert=True),
        _edge("^cultist", "c:bob", "member_of", "g:cult", covert=True),
        _edge("^cult_law", "g:cult", "bound_by", "k:law"),
    ),
    "private_relation": (
        _edge("^affair", "c:bob", "relates_to", "c:cat", public=False, frame="UNSEEN affair"),
        _edge("^pact", "g:guild", "relates_to", "c:cat", frame="UNSEEN pact"),
    ),
    "concealed_object": (
        _node(Object(id="o:knife", name="UNSEEN lamp knife", concealed=True)),
        _edge("^knife", "c:bob", "holds", "o:knife"),
        _edge("^knife_at", "o:knife", "located_at", "p:hall"),
        _edge("^oil_knife", "f:oil", "about", "o:knife"),
    ),
    "formal_spec": (
        SetFormalSpecOp(
            target_id="k:law",
            formal_spec=FormalRuleSpec(
                template_id="t", template_version="1", slot_bindings={}, confirmed_dep_hashes={},
                confirmed_rule_sha256="x", plain_english_gloss="UNSEEN gloss", state="proposed", proposed_by="author",
            ),
        ),
    ),
    "unseen_events": (
        _node(Event(id="e:draft", summary="UNSEEN unplaced", location_id="p:hall", actors=("c:bob",))),
        _node(Event(id="e:late", summary="UNSEEN future", t_page=50, t_story=50, location_id="p:port",
                    actors=("c:ann", "c:bob"))),
        _edge("^late", "e:late", "payoff_for", "e:meet"),
        _shown("^r_withheld", "f:oil", exposure="withheld"),
        _shown("^r_draft", "e:draft", exposure="withheld"),
    ),
    "unreferenced_place": (
        _node(Place(id="p:lair", name="UNSEEN Lair", parent_place_id="p:hall")),
        _node(Place(id="p:isle", name="UNSEEN Isle")),
        _edge("^tunnel", "p:isle", "connected_to", "p:lair"),
    ),
}
HIDDEN_IDS = sorted(
    {
        getattr(op, field).id
        for ops in HIDDEN.values()
        for op in ops
        for field in ("node", "edge", "delivery", "belief", "assertion")
        if hasattr(op, field)
    }
    - {"k:law"}
)
CASES = {**{name: (name,) for name in HIDDEN}, "all_classes": tuple(HIDDEN)}

RESTRICTED = {
    "pov": {"projection_mode": "pov", "pov_char_id": "c:ann", "as_of_syuzhet_page": 10},
    "reader": {"projection_mode": "reader", "as_of_syuzhet_page": 10},
}


def _story(names=()):
    store = MemoryKBStore()
    ctx = CommitContext(allow_formal_spec_write=True)
    res1 = store.commit(WriteOpBatch(ops=(_law(),)), ctx)
    assert res1.ok, res1.diagnostics
    ops = {}
    for op in (*BASE, *(op for name in names for op in HIDDEN[name])):
        ops[op.model_dump_json() if not isinstance(op, UpsertNodeOp) else op.node.id] = op
    res2 = store.commit(WriteOpBatch(ops=tuple(ops.values())), ctx)
    assert res2.ok, res2.diagnostics
    return store


@pytest.fixture(scope="module")
def stores():
    opened = {"public": _story(), **{case: _story(names) for case, names in CASES.items()}}
    yield opened
    for store in opened.values():
        store.close()


@pytest.fixture(scope="module")
def transcript(stores):
    seen = {}

    def get(name, query):
        key = (name, query.model_dump_json())
        if key not in seen:
            seen[key] = _transcript(stores[name], query)
        return seen[key]

    return get


def _view(frontier="0:2", conflicts_only=False, **kw):
    projection = ProjectionKey(**{"branch_id": "main", "frontier": frontier, **kw})
    return ViewQuery(projection=projection, conflicts_only=conflicts_only)


AUTHOR = _view(projection_mode="author")


def _respond(call, *args, **kw):
    try:
        return call(*args, **kw).model_dump_json()
    except ClusterError as exc:
        return json.dumps(exc.to_dict())


def _pages(call, *args, size="limit", **kw):
    """Every page in turn, following cursors."""
    out, cursor = [], None
    while True:
        out.append(_respond(call, *args, **{size: 2}, cursor=cursor, **kw))
        cursor = json.loads(out[-1]).get("next_cursor")
        if cursor is None:
            return out


def _transcript(store, query):
    """Everything a caller could learn through the five tools, valid requests and probes alike."""
    probes = ["x:missing", "not an id", *HIDDEN_IDS]
    nodes = [op.node.id for op in BASE if isinstance(op, UpsertNodeOp)] + ["k:law"]
    records = nodes + [op.edge.id for op in BASE if isinstance(op, AssertEdgeOp)] + ["^r_oil", "^r_guild"]
    log = {}
    # "lamp" and the ID prefix "p" are equally rare in public; hidden lamps would reorder the hits.
    for text in ("lamp", "lamp p", "Bob Cat Hall", "UNSEEN killer knife lair cult", ""):
        log["find", text] = _respond(find_nodes, store, query, text)
        log["find_top_fact", text] = _respond(find_nodes, store, query, text, ("Fact", "Object"), 1)
    for lens in LENSES:
        log["list", lens] = _respond(list_clusters, store, query, lens)
        log["list_paged", lens] = _pages(list_clusters, store, query, lens, size="page_size")
        for cid in [f"{lens}:{n}" for n in nodes + probes]:
            log["expand", cid] = _respond(expand_cluster, store, query, cid)
        for rest in ("place:__unassigned__", "group:__unaffiliated__", "arc:__unthreaded__"):
            log["expand", rest] = _respond(expand_cluster, store, query, rest)
    for cid in ("place:p:town", "group:g:guild", "group:g:watch", "arc:t:who"):
        log["expand_paged", cid] = _pages(expand_cluster, store, query, cid)
        log["expand_chars", cid] = _respond(expand_cluster, store, query, cid, kinds=("Char",))
        log["expand_plans", cid] = _respond(expand_cluster, store, query, cid, views=("D",))
    for nid in nodes + probes:
        for depth in (1, 2):
            log["near", nid, depth] = _respond(neighbors, store, query, nid, depth)
        log["near_filtered", nid] = _respond(neighbors, store, query, nid, 2, ("actors", "member_of"))
    for nid in ("c:ann", "c:bob", "p:hall", "e:meet"):
        log["near_paged", nid] = _pages(neighbors, store, query, nid, depth=2)
    for rid in records + probes:
        log["spans", rid] = _respond(get_spans, store, query, [rid])
    log["spans_all"] = _respond(get_spans, store, query, records)
    log["spans_mixed"] = _pages(get_spans, store, query, ["f:oil", "^oil", *probes])
    log["spans_none"] = _respond(get_spans, store, query, [])
    return log


@pytest.mark.parametrize("conflicts_only", (False, True))
@pytest.mark.parametrize("mode", RESTRICTED)
@pytest.mark.parametrize("case", CASES)
def test_hidden_records_change_nothing(stores, transcript, case, mode, conflicts_only):
    query = _view(conflicts_only=conflicts_only, **RESTRICTED[mode])
    public, hiding = transcript("public", query), transcript(case, query)
    assert hiding == public
    assert "UNSEEN" not in json.dumps(list(hiding.values()))
    # The hidden records really are there: the author's snapshot shows them.
    assert project_snapshot(stores[case], AUTHOR.projection) != project_snapshot(stores["public"], AUTHOR.projection)


@pytest.mark.parametrize("case", [c for c in CASES if c != "formal_spec"])
def test_every_hidden_class_would_show_up_if_it_leaked(transcript, case):
    assert transcript(case, AUTHOR) != transcript("public", AUTHOR)


@pytest.mark.parametrize("mode", RESTRICTED)
def test_the_public_story_gives_every_endpoint_something_to_leak(stores, mode):
    query, store = _view(**RESTRICTED[mode]), stores["all_classes"]
    for lens in LENSES:
        assert list_clusters(store, query, lens).clusters
    assert list_clusters(store, query, "place").bridges
    town = expand_cluster(store, query, "place:p:town")
    assert town.ports and town.relations and town.constraints
    assert neighbors(store, query, "c:bob", rel_filter=("located_at",)).omitted_visible_link_counts == {"actors": 1}
    assert find_nodes(store, query, "lamp").nodes
    assert get_spans(store, query, ["f:oil"]).spans[0].quote is None


@pytest.mark.parametrize("mode", RESTRICTED)
@pytest.mark.parametrize("probe", ["x:missing", *HIDDEN_IDS])
def test_hidden_and_missing_ids_fail_alike(stores, mode, probe):
    query, store = _view(**RESTRICTED[mode]), stores["all_classes"]
    calls = [(neighbors, probe), (get_spans, [probe]), *((expand_cluster, f"{lens}:{probe}") for lens in LENSES)]
    for call, target in calls:
        with pytest.raises(ClusterError) as err:
            call(store, query, target)
        assert err.value.code == "NOT_FOUND_OR_HIDDEN"


@pytest.mark.parametrize("mode", RESTRICTED)
def test_cursors_work_only_for_the_request_that_issued_them(stores, mode):
    restricted = _view(**RESTRICTED[mode])
    requests = {
        "list": lambda st, q, c: list_clusters(st, q, "place", 1, c),
        "list_group": lambda st, q, c: list_clusters(st, q, "group", 1, c),
        "expand": lambda st, q, c: expand_cluster(st, q, "place:p:town", limit=1, cursor=c),
        "expand_kinds": lambda st, q, c: expand_cluster(st, q, "place:p:town", kinds=("Char",), limit=1, cursor=c),
        "near": lambda st, q, c: neighbors(st, q, "c:ann", limit=1, cursor=c),
        "near_deep": lambda st, q, c: neighbors(st, q, "c:ann", 2, limit=1, cursor=c),
        "near_hidden": lambda st, q, c: neighbors(st, q, "o:knife", limit=1, cursor=c),
        "spans": lambda st, q, c: get_spans(st, q, ["c:ann", "f:oil"], 1, c),
        "spans_more": lambda st, q, c: get_spans(st, q, ["f:oil", "^oil"], 1, c),
    }
    others = [
        AUTHOR,
        restricted,
        _view(**{**RESTRICTED[mode], "as_of_syuzhet_page": 9}),
        _view(**RESTRICTED[mode], conflicts_only=True),
    ]
    issued = {
        (name, i): requests[name](stores["all_classes"], q, None).next_cursor
        for name in requests
        for i, q in enumerate(others[:2])
        if not (name == "near_hidden" and q is restricted)
    }
    assert all(issued.values())
    accepted = set()
    for (name, i), cursor in issued.items():
        for target, call in requests.items():
            for j, query in enumerate(others):
                answers = {_respond(call, stores[s], query, cursor) for s in ("public", "all_classes")}
                if query is not AUTHOR:
                    assert len(answers) == 1
                if '"INVALID_CURSOR"' not in "".join(answers):
                    accepted.add((name, i, target, j))
    assert accepted == {(name, i, name, i) for name, i in issued}

    good = issued["near", 1]
    for bad in ("", "é", "AAAA", good[:-2], good + "=", "B" + good[1:]):
        with pytest.raises(ClusterError, match="INVALID_CURSOR"):
            requests["near"](stores["public"], restricted, bad)
    with pytest.raises(ClusterError, match="INVALID_CURSOR"):
        neighbors(stores["public"], restricted, "c:ann", limit=1, cursor=good, cursor_key=b"another key")


def test_unavailable_snapshots_fail_without_naming_what_exists(stores):
    for bad in (
        _view(projection_mode="pov", pov_char_id="c:nobody"),
        _view(projection_mode="pov", pov_char_id="p:lair"),
        _view(frontier="0:9", **RESTRICTED["reader"]),
        _view(branch_id="nope", **RESTRICTED["reader"]),
    ):
        answers = {_respond(list_clusters, stores[s], bad) for s in ("public", "all_classes")}
        assert len(answers) == 1 and "NOT_FOUND_OR_HIDDEN" in answers.pop()
    with pytest.raises(ClusterError, match="EMPTY_SLICE"):
        list_clusters(stores["all_classes"], _view(projection_mode="reader", as_of_syuzhet_page=0))
    with pytest.raises(ClusterError, match="PROJECTION_CURSOR_REQUIRED"):
        ViewQuery.from_request(
            {"projection": {"branch_id": "main", "frontier": "0:1", "projection_mode": "reader", "as_of_fabula_story": 3}}
        )


@pytest.mark.parametrize("mode", RESTRICTED)
@pytest.mark.parametrize("lens", LENSES)
def test_solver_scopes_ignore_hidden_records(stores, mode, lens):
    key = _view(**RESTRICTED[mode]).projection
    public, hiding = (build_cluster_index(stores[s], key, lens) for s in ("public", "all_classes"))
    assert public.clusters == hiding.clusters
    assert public.node_ids_for_clusters(public.clusters) == hiding.node_ids_for_clusters(hiding.clusters)


def test_rollups_count_shared_members_once(stores):
    index = build_cluster_index(stores["public"], AUTHOR.projection, "place")
    # The fact is about both the lamp and the meeting, and the hall sits inside the town.
    assert index.member_counts(index.get("place:p:town")) == {
        "Char": 2, "Constraint": 1, "Event": 1, "Fact": 1, "Object": 1, "Place": 2,
    }
    union = index.node_ids_for_clusters(["place:p:town", "place:p:hall"])
    assert union == index.node_ids_for_clusters(["place:p:town"])
    assert "^road" not in union.edge_ids and {"^at_ann", "^oil", "^broke"} <= set(union.edge_ids)
    # Four links join the two regions: the road, the foreshadowing and Ann's and Cat's visits.
    (bridge,) = index.bridges()
    assert bridge.relation_counts == {"actors": 1, "connected_to": 1, "foreshadows": 1, "observers": 1}


def test_pages_add_up_to_the_whole(stores):
    def ids(pages, field, key):
        return [x[key] for p in pages for x in json.loads(p)[field]]

    def links(pages):
        return sorted((r["src"], r["rel"], d) for p in pages for r in json.loads(p)["relations"] for d in r["dst"])

    store = stores["all_classes"]
    whole = [_respond(expand_cluster, store, AUTHOR, "place:p:town", limit=100)]
    paged = _pages(expand_cluster, store, AUTHOR, "place:p:town")
    for field in ("nodes", "constraints", "open_threads", "ports"):
        assert ids(paged, field, "node_id") == ids(whole, field, "node_id")
    assert links(paged) == links(whole)
    near = _pages(neighbors, store, AUTHOR, "c:bob", depth=2)
    assert links(near) == links([_respond(neighbors, store, AUTHOR, "c:bob", 2, limit=100)])
    assert json.loads(near[-1])["omitted_visible_link_counts"] == {}


def test_hard_caps(stores):
    store = stores["public"]
    for call in (
        lambda: find_nodes(store, AUTHOR, "lamp", limit=16),
        lambda: list_clusters(store, AUTHOR, page_size=101),
        lambda: expand_cluster(store, AUTHOR, "place:p:town", limit=101),
        lambda: neighbors(store, AUTHOR, "c:ann", limit=0),
        lambda: neighbors(store, AUTHOR, "c:ann", depth=3),
        lambda: get_spans(store, AUTHOR, [f"f:{i}" for i in range(101)]),
    ):
        with pytest.raises(ValueError):
            call()
