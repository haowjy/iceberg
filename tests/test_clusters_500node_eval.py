"""Can an agent answer multi-hop questions about a 500-node novel in four tool calls?

Measures how much of the needed evidence the calls return and what they cost, against
dumping the whole graph. Run with `-s` to print the table.

Gold evidence comes from the generator's own records, never from the tools. An `Agent` may
only name IDs that an earlier response in the same question showed it.
"""

from __future__ import annotations

import json
import random
from dataclasses import dataclass, field

import pytest

from iceberg import (
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    Char,
    CommitContext,
    Constraint,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    KBStore,
    MemoryKBStore,
    Object,
    Place,
    ProjectionKey,
    ReaderAssertion,
    SourceSpan,
    SupersedeOp,
    Thread,
    UpsertNodeOp,
    WriteOpBatch,
    render_dsl,
)
from iceberg.clusters import (
    ViewQuery,
    build_cluster_index,
    expand_cluster,
    find_nodes,
    get_spans,
    list_clusters,
    neighbors,
)

MAX_TURNS = 4
HEADS = "Ar Bel Cor Dra El Fen Gal Hes Il Jor Kel Lor Mar Nev Or Pel Quil Ros Sar Tam".split()
TAILS = "adan beth crin dowe esk fira goth hild".split()
DEEDS = "ambush wedding trial auction voyage duel feast burial theft siege".split()
THINGS = "lantern dagger ledger compass mirror goblet cipher flute".split()
TRAITS = "debt oath scar exile".split()
MOVE_AT = 80  # story time when some characters relocate


class Novel:
    """Five regions, twelve guilds and eight arcs, 500 active nodes, over three revisions."""

    def __init__(self) -> None:
        rng = random.Random(500)
        names = [h + t for h in HEADS for t in TAILS]
        rng.shuffle(names)
        name = iter(names)
        self.nodes, self.edges, self.readers = {}, {}, []

        self.regions = [self.add(Place(id=f"p:r{r}", name=f"{next(name)} March")) for r in range(5)]
        self.towns = [
            self.add(Place(id=f"p:r{r}t{t}", name=f"{next(name)} Town", parent_place_id=f"p:r{r}"))
            for r in range(5) for t in range(3)
        ]
        self.sites = [
            self.add(Place(id=f"p:s{i}", name=f"{next(name)} Yard", parent_place_id=self.towns[i % 15]))
            for i in range(40)
        ]
        self.chars = [self.add(Char(id=f"c:{i}", name=next(name))) for i in range(80)]
        self.groups = [
            self.add(Group(id=f"g:{i}", name=f"{next(name)} Guild", leader_id=self.chars[i * 6])) for i in range(12)
        ]
        self.objects = [
            self.add(Object(id=f"o:{i}", name=f"{HEADS[i % 20]}ish {THINGS[i % 8]}")) for i in range(48)
        ]
        self.rules = [
            self.add(Constraint(id=f"k:{i}", name=f"Law of {DEEDS[i % 10]} {i}", statement=f"No {DEEDS[i % 10]} by night."))
            for i in range(20)
        ]

        self.home = {c: rng.choice(self.sites) for c in self.chars}
        self.moved = {}
        for i, c in enumerate(self.chars):
            if i % 5 == 0:
                self.moved[c] = rng.choice([s for s in self.sites if s != self.home[c]])
                self.edge(c, "located_at", self.home[c], valid_until_story=MOVE_AT)
                self.edge(c, "located_at", self.moved[c], valid_from_story=MOVE_AT)
            else:
                self.edge(c, "located_at", self.home[c])
        self.member = {c: self.groups[min(i // 6, 11)] for i, c in enumerate(self.chars)}
        for c, g in self.member.items():
            self.edge(c, "member_of", g)
        self.holder = {o: self.chars[(i * 7) % 80] for i, o in enumerate(self.objects)}
        for o, c in self.holder.items():
            self.edge(c, "holds", o)
        self.controller = {s: rng.choice(self.groups) for s in self.sites[::2]}
        for s, g in self.controller.items():
            self.edge(g, "controls", s)
        self.bound = {self.sites[i * 2]: k for i, k in enumerate(self.rules)}
        for s, k in self.bound.items():
            self.edge(s, "bound_by", k)

        # Eight arcs of twenty events. Each arc is a causal chain cut into five threads.
        self.events, self.arcs, self.subs = [], [], []
        for a in range(8):
            chain = []
            cast = rng.sample(self.chars, 8)
            for i in range(20):
                t = a + i * 8 + 1
                chain.append(
                    self.add(
                        Event(
                            id=f"e:a{a}n{i}",
                            summary=f"{self.label(cast[i % 8])} at the {DEEDS[(a + i) % 10]} of {HEADS[i]}mas",
                            t_page=t, t_story=t, location_id=rng.choice(self.sites),
                            actors=(cast[i % 8],), observers=(cast[(i + 3) % 8],),
                        )
                    )
                )
                if i:
                    self.edge(chain[i], "caused_by", chain[i - 1])
            self.events.append(chain)
            root = f"t:a{a}"
            self.arcs.append(
                self.add(Thread(id=root, summary=f"Who betrayed {self.label(cast[0])}?", setup_event_id=chain[0]))
            )
            for s in range(4):
                self.subs.append(
                    self.add(
                        Thread(
                            id=f"{root}s{s}", summary=f"The {DEEDS[s]} promise to {self.label(cast[s + 1])}",
                            parent_id=root, setup_event_id=chain[s * 4 + 1],
                            status="planted" if s % 2 else "advanced",
                        )
                    )
                )
                self.edge(chain[s * 4 + 1], "foreshadows", chain[s * 4 + 4])

        self.about = {}
        for i in range(80):
            subject = self.chars[(i * 11) % 80]
            self.about[f"f:{i}"] = subject
            self.add(
                Fact(
                    id=f"f:{i}", text=f"{self.label(subject)} hides a {TRAITS[i % 4]} from year {900 + i}",
                    spans=(SourceSpan(doc_id=f"ch{i % 12 + 1}", start=i, end=i + 9, quote="hides a …"),),
                )
            )
            self.edge(f"f:{i}", "about", subject, valid_from_page=i * 2)
            self.readers.append(ReaderAssertion(id=f"^r{i}", target=f"f:{i}", revealed_at_page=i * 2))

        self.retcons = {f"f:{i}": f"f:{i}v2" for i in range(0, 80, 8)}

    def add(self, node):
        self.nodes[node.id] = node
        return node.id

    def edge(self, src, rel, dst, **interval):
        eid = f"^x{len(self.edges)}"
        self.edges[eid] = EdgeAssertion(id=eid, src=src, rel=rel, dst=dst, **interval)

    def label(self, nid):
        n = self.nodes[nid]
        return getattr(n, "name", None) or getattr(n, "text", None) or n.summary

    def region_of(self, site):
        return self.nodes[self.nodes[site].parent_place_id].parent_place_id

    def commit(self, store):
        ctx = CommitContext()
        res1 = store.commit(
            WriteOpBatch(
                ops=(
                    *(UpsertNodeOp(node=n) for n in self.nodes.values()),
                    *(AssertEdgeOp(edge=e) for e in self.edges.values()),
                    *(AssertReaderKnowledgeOp(assertion=r) for r in self.readers),
                )
            ),
            ctx,
        )
        assert res1.ok, res1.diagnostics
        # Revision 2 replaces ten facts; revision 3 rewrites one of the replacements in place.
        ops = []
        for old, new in self.retcons.items():
            text = self.label(old).replace("hides", "openly admits")
            ops.append(SupersedeOp(target_id=old, replacement=Fact(id=new, text=text)))
            for e in self.edges.values():
                if e.src == old:
                    ops.append(AssertEdgeOp(edge=e.model_copy(update={"src": new})))
            index = int(old[2:])
            ops.append(
                AssertReaderKnowledgeOp(assertion=self.readers[index].model_copy(update={"target": new}))
            )
        res2 = store.commit(WriteOpBatch(ops=tuple(ops)), ctx)
        assert res2.ok, res2.diagnostics
        text = f"{self.label(self.about['f:0'])} repaid the debt"
        rewrite = Fact(id=self.retcons["f:0"], text=text, supersedes="f:0")
        res3 = store.commit(WriteOpBatch(ops=(UpsertNodeOp(node=rewrite),)), ctx)
        assert res3.ok, res3.diagnostics


@pytest.fixture(scope="module")
def novel():
    return Novel()


@pytest.fixture(scope="module")
def store(novel):
    with MemoryKBStore() as st:
        novel.commit(st)
        yield st


def _strings(value):
    if isinstance(value, dict):
        for k, v in value.items():
            yield k
            yield from _strings(v)
    elif isinstance(value, list):
        for v in value:
            yield from _strings(v)
    elif isinstance(value, str):
        yield value


@dataclass
class Agent:
    """Runs tool calls, holding them to the turn budget and to IDs it has been shown."""

    store: KBStore
    query: ViewQuery
    seen: set[str] = field(default_factory=set)
    turns: int = 0
    chars: int = 0

    def _call(self, tool, *args, **kw):
        self.turns += 1
        assert self.turns <= MAX_TURNS
        result = tool(self.store, self.query, *args, **kw)
        text = result.model_dump_json()
        self.chars += len(text)
        self.seen.update(_strings(json.loads(text)))
        return result

    def find(self, text, *kinds):
        return self._call(find_nodes, text, kinds or None, limit=5).nodes

    def clusters(self, lens, **kw):
        return self._call(list_clusters, lens, **kw)

    def expand(self, cluster_id, *kinds, **kw):
        assert cluster_id in self.seen
        return self._call(expand_cluster, cluster_id, kinds=kinds or None, **kw)

    def near(self, node_id, *rels, **kw):
        assert node_id in self.seen
        return self._call(neighbors, node_id, rel_filter=rels or None, **kw)

    def spans(self, ids):
        assert set(ids) <= self.seen
        return self._call(get_spans, ids)


AUTHOR = {"projection_mode": "author"}


def _questions(n: Novel):
    """(question, view, evidence IDs, how an agent would look it up)."""
    label = n.label

    obj = n.objects[10]
    holder = n.holder[obj]
    yield (
        f"Who holds the {label(obj)}, and where are they?", AUTHOR,
        {obj, holder, n.moved.get(holder, n.home[holder])},
        lambda a, q: a.near(a.find(q, "Object")[0].node_id, "holds", "located_at", depth=2),
    )

    chain = n.events[3]
    yield (
        f"What chain of four events led to {label(chain[12])}?", AUTHOR, set(chain[8:13]),
        lambda a, q: (
            hit := a.find(q, "Event")[0].node_id,
            near := a.near(hit, "caused_by", depth=2),
            # Causes sit on earlier pages than their effects, so follow the earliest one back.
            a.near(min(near.nodes, key=_page).node_id, "caused_by", depth=2),
        ),
    )

    arc = n.arcs[2]
    yield (
        f"Which promises inside '{label(arc)}' are still open?", AUTHOR, {arc, *(s for s in n.subs if s.startswith(arc))},
        lambda a, q: a.expand(a.find(q, "Thread")[0].cluster_ids_by_lens["arc"][0], "Thread"),
    )

    group = n.groups[4]
    leader = n.nodes[group].leader_id
    yield (
        f"What facts are known about the leader of the {label(group)}?", AUTHOR,
        {group, leader, *(n.retcons.get(f, f) for f, c in n.about.items() if c == leader)},
        lambda a, q: a.near(a.near(a.find(q, "Group")[0].node_id, "leader_id").nodes[0].node_id, "about"),
    )

    region = n.regions[1]
    sites = [s for s in n.sites if n.region_of(s) == region]
    yield (
        f"Which guilds control yards in {label(region)}?", AUTHOR,
        {x for s in sites if s in n.controller for x in (s, n.controller[s])},
        lambda a, q: _all_pages(a, a.find(q, "Place")[0].cluster_ids_by_lens["place"][0], "Place"),
    )
    yield (
        f"Which laws apply in {label(region)}?", AUTHOR, {n.bound[s] for s in sites if s in n.bound},
        lambda a, q: a.expand(a.find(q, "Place")[0].cluster_ids_by_lens["place"][0], "Constraint"),
    )
    yield (
        f"Everything that happens in {label(region)}, with who acts?", AUTHOR,
        {x for ch in n.events for e in ch if n.region_of(n.nodes[e].location_id) == region for x in (e, *n.nodes[e].actors)},
        lambda a, q: _all_pages(a, a.find(q, "Place")[0].cluster_ids_by_lens["place"][0], "Event"),
    )

    cast = _arc_cast(n, 2)
    yield (
        f"Which guilds have members in '{label(arc)}' or its subplots?", AUTHOR, cast | {n.member[c] for c in cast},
        lambda a, q: _all_pages(a, a.find(q, "Thread")[0].cluster_ids_by_lens["arc"][0], "Char"),
    )

    mover = next(iter(n.moved))
    yield (
        f"Where was {label(mover)} at story time 20?", {**AUTHOR, "as_of_fabula_story": 20}, {mover, n.home[mover]},
        lambda a, q: a.near(a.find(q, "Char")[0].node_id, "located_at"),
    )
    yield (
        f"Where is {label(mover)} at story time 100, and in which town?", {**AUTHOR, "as_of_fabula_story": 100},
        {mover, n.moved[mover], n.nodes[n.moved[mover]].parent_place_id},
        lambda a, q: a.near(a.find(q, "Char")[0].node_id, "located_at", "parent_place_id", depth=2),
    )

    subject = n.about["f:0"]
    facts = {f for f, c in n.about.items() if c == subject}
    yield (
        f"What did the first draft say about {label(subject)}?", {**AUTHOR, "frontier": "0:1"}, {subject, *facts},
        lambda a, q: a.near(a.find(q, "Char")[0].node_id, "about"),
    )
    yield (
        f"What does canon now say about {label(subject)}, and where in the text?", AUTHOR,
        {subject, *(n.retcons.get(f, f) for f in facts)},
        lambda a, q: a.spans([x.node_id for x in a.near(a.find(q, "Char")[0].node_id, "about").nodes]),
    )

    seen_by_page = n.chars[33]
    told = {f for f, c in n.about.items() if c == seen_by_page and int(f[2:]) * 2 <= 120}
    yield (
        f"By page 120, what has the reader learned about {label(seen_by_page)}?",
        {"projection_mode": "reader", "as_of_syuzhet_page": 120},
        {seen_by_page, *(n.retcons.get(f, f) for f in told)},
        lambda a, q: a.near(a.find(q, "Char")[0].node_id, "about"),
    )

    yield (
        "Which regions make up the world, and which are most entangled?", AUTHOR, {f"place:{r}" for r in n.regions},
        lambda a, q: a.clusters("place", page_size=5),
    )


def _page(card):
    return int(card.detail.split(";")[0].removeprefix("page "))


def _arc_cast(n, a):
    """Who takes part in the events that open or echo the arc's threads."""
    events = {n.nodes[t].setup_event_id for t in (*n.arcs, *n.subs) if t.startswith(n.arcs[a])}
    events |= {e.dst for e in n.edges.values() if e.rel == "foreshadows" and e.src in events}
    return {c for e in events for c in (*n.nodes[e].actors, *n.nodes[e].observers)}


def _all_pages(agent, cluster_id, *kinds):
    cursor = None
    while agent.turns < MAX_TURNS:
        cursor = agent.expand(cluster_id, *kinds, limit=100, cursor=cursor).next_cursor
        if cursor is None:
            return


def _tokens(chars):
    return round(chars / 4)


def _query(view):
    return ViewQuery(projection=ProjectionKey(**{"branch_id": "main", "frontier": "0:3", **view}))


def _fixed_policy(agent, text):
    """No planning at all: search, then open two hops around the three best hits."""
    for hit in agent.find(text)[:3]:
        agent.near(hit.node_id, depth=2)


def test_recall_and_token_budget(novel, store):
    graph = build_cluster_index(store, _query(AUTHOR).projection, "place").graph
    assert len(graph.snap.nodes) == 500
    dsl, dump = len(render_dsl(graph.snap)), len(graph.snap.model_dump_json(exclude_defaults=True))
    flat = min(dsl, dump)

    rows, untuned = [], []
    for text, view, gold, look_up in _questions(novel):
        agent = Agent(store, _query(view))
        look_up(agent, text)
        rows.append((len(gold & agent.seen) / len(gold), agent.turns, agent.chars, text))
        plain = Agent(store, _query(view))
        _fixed_policy(plain, text)
        untuned.append((len(gold & plain.seen) / len(gold), plain.chars))

    count = len(rows)
    recall = sum(r[0] for r in rows) / count
    mean, worst = sum(r[2] for r in rows) / count, max(r[2] for r in rows)
    print(f"\n{'recall':>6} {'turns':>5} {'tokens':>6}  question")
    for r, turns, chars, text in rows:
        print(f"{r:>6.0%} {turns:>5} {_tokens(chars):>6}  {text}")
    print(f"flat dump: {_tokens(dsl)} tokens as Line-DSL, {_tokens(dump)} as JSON (4 characters per token)")
    print(f"tools: recall {recall:.1%}, mean {_tokens(mean)} tokens ({1 - mean / flat:.1%} below the smaller dump), "
          f"worst {_tokens(worst)} ({1 - worst / flat:.1%} below)")
    print(f"fixed policy: recall {sum(r for r, _ in untuned) / count:.1%}, "
          f"mean {_tokens(sum(c for _, c in untuned) / count)} tokens")

    assert count >= 10
    assert min(r[0] for r in rows) >= 0.9 and recall >= 0.95
    assert mean <= 0.1 * flat and worst <= 0.35 * flat


def test_every_cluster_fits_the_turn_budget_or_splits_into_ones_that_do(store):
    """CPM-Leiden would earn its place if a cluster needed over three pages and had no children."""
    print()
    query = _query(AUTHOR)
    for lens in ("place", "group", "arc"):
        index = build_cluster_index(store, query.projection, lens)
        authored = [c for c in index.clusters.values() if not index.is_remainder(c)]
        rest = len(index.graph.snap.nodes.keys() - frozenset().union(*(c.members for c in authored)))
        pages = {}
        for c in authored:
            cursor, pages[c.cluster_id] = None, 0
            while cursor is not None or not pages[c.cluster_id]:
                cursor = expand_cluster(store, query, c.cluster_id, limit=100, cursor=cursor).next_cursor
                pages[c.cluster_id] += 1
        largest = max(len(c.members) for c in authored)
        print(f"{lens}: {len(authored)} clusters, largest {largest} nodes and {max(pages.values())} pages, "
              f"{rest} nodes in no authored cluster")
        for c in authored:
            children = [pages[x.cluster_id] for x in authored if x.parent_cluster_id == c.cluster_id]
            assert pages[c.cluster_id] < MAX_TURNS or (children and max(children) < MAX_TURNS)
