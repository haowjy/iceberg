"""Parity against schema 4's SQLite and export_jsonl wire formats."""

import json
import sqlite3
from contextlib import closing

import pytest

from iceberg.migrate_v04_to_v05 import (
    migrate_jsonl_to_loro,
    migrate_sqlite_to_loro,
)
from iceberg.schema import (
    Constraint,
    EdgeAssertion,
    Place,
    QueryContext,
)
from iceberg.store import LoroKBStore


def _source(path, main, *, fork=None):
    with closing(sqlite3.connect(path)) as db:
        db.executescript("""
            PRAGMA user_version=4;
            CREATE TABLE branches(branch_id TEXT PRIMARY KEY, head_revision INTEGER NOT NULL,
                parent_branch TEXT, fork_revision INTEGER, created_at TEXT NOT NULL);
            CREATE TABLE revisions(branch_id TEXT NOT NULL, revision_id INTEGER NOT NULL,
                created_at TEXT NOT NULL, max_provenance TEXT NOT NULL, allow_trust_override INTEGER NOT NULL,
                op_count INTEGER NOT NULL, PRIMARY KEY(branch_id,revision_id));
            CREATE TABLE records(branch_id TEXT NOT NULL, id TEXT NOT NULL, revision_id INTEGER NOT NULL,
                record_kind TEXT NOT NULL, payload_json TEXT NOT NULL, PRIMARY KEY(branch_id,id,revision_id));
        """)
        branches = {"main": main}
        if fork:
            base = {p["id"]: p for rows in main[:fork] for p in rows}
            branches["alt"] = [list(base.values())]
        for name, revisions in branches.items():
            db.execute(
                "INSERT INTO branches VALUES (?,?,?,?, '2026-01-01')",
                (
                    name,
                    len(revisions),
                    None if name == "main" else "main",
                    None if name == "main" else fork,
                ),
            )
            for i, rows in enumerate(revisions, 1):
                db.execute(
                    "INSERT INTO revisions VALUES (?,?, '2026-01-01','author_stated',1,?)",
                    (name, i, len(rows)),
                )
                for p in rows:
                    kind = "node" if "kind" in p else "edge" if "rel" in p else "belief"
                    db.execute(
                        "INSERT INTO records VALUES (?,?,?,?,?)",
                        (name, p["id"], i, kind, json.dumps(p)),
                    )
        db.commit()
        db.row_factory = sqlite3.Row
        lines = []
        for table, kind in (
            ("branches", "branch"),
            ("revisions", "revision"),
            ("records", "record"),
        ):
            for row in db.execute(f"SELECT * FROM {table}"):
                data = dict(row)
                if kind == "record":
                    data["payload"] = json.loads(data.pop("payload_json"))
                lines.append(json.dumps(dict(type=kind, **data)))
        return "\n".join(lines)


def _node(kind, rid, **kwargs):
    return dict(kind=kind, id=rid, name=rid, view="W", **kwargs)


def _edge(rid, rel, src, dst, view="W", **props):
    return {
        "id": "^" + rid,
        "rel": rel,
        "src": src,
        "dst": dst,
        "view": view,
        "props": props,
    }


def _thread(reason, status):
    return {
        "kind": "Thread",
        "id": reason,
        "view": "D",
        "summary": "Question",
        "status": status,
        "closure": {"reason": reason, "closed_by": ["cause"], "note": "remember"},
    }


def test_history_and_export(tmp_path):
    src, out = tmp_path / "old.sqlite", tmp_path / "main.loro"
    cause = {"kind": "Event", "id": "cause", "summary": "Clue", "view": "W"}
    draft = dict(cause, id="draft", view="H")
    text = _source(
        src,
        [
            [cause, draft, _thread("confounded", "abandoned")],
            [
                dict(cause, id="new", supersedes="cause"),
                dict(draft, canon_status="rejected"),
            ],
        ],
        fork=1,
    )
    before = src.read_bytes()
    report = migrate_sqlite_to_loro(src, out)
    assert src.read_bytes() == before
    assert report.ok and report.records_migrated == 8
    assert any(d["rule_id"] == "R7_REOPENABLE_BRANCH" for d in report.validation["main"]["diagnostics"])
    assert not report.validation["alt"]["diagnostics"]
    assert json.loads((tmp_path / "migration_report.json").read_text()) == json.loads(report.to_json())
    second = tmp_path / "json" / "new.loro"
    assert migrate_jsonl_to_loro(text, second) == report
    with LoroKBStore(out) as store, LoroKBStore(second) as other:
        assert store.export_jsonl() == other.export_jsonl()
        assert store.export_jsonl("alt") == other.export_jsonl("alt")
        base = store.raw_maps(as_of_frontier=report.revision_map["main:1"])
        assert base == store.raw_maps("alt", as_of_frontier=report.revision_map["alt:1"])
        assert json.loads(base["nodes"]["draft"])["canon_status"] == "hypothetical"
        raw = store.raw_maps(as_of_frontier=report.revision_map["main:2"])["nodes"]
        assert json.loads(raw["draft"])["canon_status"] == "rejected"
        assert "cause" in raw and "cause" not in store.snapshot().nodes
        assert store.snapshot().nodes["confounded"].closure_note == "remember [migrated: confounded]"


@pytest.mark.parametrize(
    "rel,src,dst,props,rule",
    [
        ("located_at", "a", "y", {}, "R4_"),
        ("controls", "b", "x", {"exclusive": True}, "F2_"),
        ("contains", "y", "x", {}, "R4_"),
    ],
)
def test_collision_across_revisions(tmp_path, rel, src, dst, props, rule):
    nodes = [
        _node("Char", "a"),
        _node("Char", "b"),
        _node("Place", "x"),
        _node("Place", "y"),
    ]
    first = _edge(
        "old",
        rel,
        "x" if rel == "contains" else "a",
        "y" if rel == "contains" else "x",
        "D",
        **props,
    )
    path = tmp_path / "db"
    _source(path, [nodes + [first], [_edge("new", rel, src, dst, **props)]])
    report = migrate_sqlite_to_loro(path, tmp_path / "main.loro")
    assert report.ok
    (q,) = report.quarantined_records
    assert q["reason"] == "view_d_r4_f2_collision" and q["payload"] == first
    assert q["diagnostic"]["rule_id"].startswith(rule)
    with LoroKBStore(tmp_path / "main.loro") as store:
        assert list(store.snapshot().edges) == ["^new"]
        assert "^old" in store.raw_maps(as_of_frontier=report.revision_map["main:1"])["edges"]


def test_fields(tmp_path):
    event = {
        "kind": "Event",
        "id": "cause",
        "summary": "发现",
        "view": "W",
        "actors": ["a"],
        "participants": ["a"],
        "observers": ["a"],
        "kills": ["b"],
        "posthumous_actors": ["a"],
        "spans": [{"doc_id": "book", "start": 1, "end": 3, "text": "发现"}],
    }
    records = [
        event,
        {"kind": "Event", "id": "effect", "summary": "Effect"},
        _node("Char", "a"),
        _node("Char", "b"),
        _node("Object", "key"),
        _thread("resolved", "payoff"),
        _thread("refuted", "abandoned"),
        _thread("parked", "abandoned"),
        dict(_thread("parked", "deferred"), id="later"),
        {
            "id": "^belief",
            "view": "B",
            "holder": "a",
            "target": "cause",
            "epistemic_state": "suspects",
            "acquisition": "inferred",
            "source_event": "cause",
            "origin_event_id": "effect",
        },
        _edge("good", "owns", "a", "key"),
        _edge("bad", "owns", "key", "a"),
    ]
    records.extend(_edge(r, r, "cause", "effect") for r in ("precondition_for", "complicates", "thwarts"))
    _source(tmp_path / "db", [records])
    report = migrate_sqlite_to_loro(tmp_path / "db", tmp_path / "main.loro")
    assert report.ok, report.validation
    assert [q["reason"] for q in report.quarantined_records] == ["owns_invalid_endpoints"]
    snap = LoroKBStore(tmp_path / "main.loro").snapshot()
    assert "^bad" not in snap.edges
    assert snap.edges["^good"].rel == "controls" and snap.edges["^good"].meta["migrated_from_rel"] == "owns"
    assert snap.edges["^precondition_for"].rel == "enables"
    for key, value in [("^complicates", "partial"), ("^thwarts", "full")]:
        assert snap.edges[key].rel == "hinders" and snap.edges[key].props["severity"] == value
    for tid in ("resolved", "refuted", "parked", "later"):
        thread = snap.nodes[tid]
        assert thread.status == ("parked" if tid == "later" else tid)
        assert thread.commitment == ("promised" if tid in ("resolved", "refuted") else "ambient")
        assert thread.closed_by == ("cause",) and thread.closure_note == "remember"
    cause = snap.nodes["cause"]
    (span,) = cause.spans
    assert (span.block_id, span.start, span.end, span.quote) == (None, 1, 3, "发现")
    for field in ("actors", "participants", "observers", "kills", "posthumous_actors"):
        assert list(getattr(cause, field)) == event[field]
    belief = snap.beliefs["^belief"]
    assert (belief.source_event, belief.origin_event_id) == ("cause", "effect")


# Generated by origin/bench-v0 build_confirmed_formal_spec, including the passage in both hashes.
_SPEC = {
    "template_id": "core4.locked_door",
    "template_version": "1",
    "slot_bindings": {"side_a": "hall", "side_b": "room"},
    "confirmed_dep_hashes": {
        "door": "0db1117f39f7d00a1c71994c465a7be054be52be7c300c7d9cabd27bcb04e142",
        "hall": "5be4d04f1832f04cc0018e603cf0ae797bfe0347c793e55175d0a9287a923293",
        "room": "19d2ae13da96503a4547a820619b9a625e17a7e6e36a2e8fcca5fb53a533af05",
    },
    "confirmed_rule_sha256": "13782c9f75887bb905c4d592d9514587bd40922217ef8a78a86455999b4dfa53",
    "plain_english_gloss": "Lock it",
    "state": "active",
    "proposed_by": "author",
    "confirmed_at_revision": 2,
}


def _v04_payload(record):
    return record.model_dump(mode="json", exclude={"disposition_reason", "scaffolding", "content_rating"})


def _rule_history(spec):
    door = _v04_payload(Constraint(id="door", name="Door", statement="Lock it"))
    del door["description"]
    door["view"] = "W"
    places = [dict(_v04_payload(Place(id=x, name=x)), view="W") for x in ("hall", "room")]
    passage = dict(
        _v04_payload(EdgeAssertion(id="^link", src="hall", dst="room", rel="connected_to")), view="W"
    )
    return [[door, *places], [passage], [dict(door, formal_spec=spec)]]


def test_confirmation_fork_and_later_staleness(tmp_path):
    from iceberg.formal.runner import (
        SEMANTIC_HASH_VERSION,
        is_formal_spec_stale,
    )

    history = _rule_history(_SPEC)
    history.append([dict(history[0][1], name="New hall")])
    history.append([history[0][1]])  # Reverting the edit does not authorize a suspended rule.
    _source(tmp_path / "db", history, fork=3)
    report = migrate_sqlite_to_loro(tmp_path / "db", tmp_path / "main.loro")
    assert report.ok
    store = LoroKBStore(tmp_path / "main.loro")
    for query in (
        QueryContext(branch_id="alt"),
        QueryContext(as_of_frontier=report.revision_map["main:3"]),
    ):
        snap = store.snapshot(query)
        rule = snap.nodes["door"]
        spec = rule.formal_spec
        assert spec.state == "active" and spec.confirmed_at_frontier == report.revision_map["main:2"]
        assert SEMANTIC_HASH_VERSION == 2 and not is_formal_spec_stale(rule, snap)
        assert spec.confirmed_rule_sha256 != _SPEC["confirmed_rule_sha256"]
    assert store.snapshot().nodes["door"].formal_spec.state == "suspended"
    assert any(a["reason"] == "stale_v04" for a in report.formal_spec_audit)


@pytest.mark.parametrize(
    "edit,reason",
    [
        ("digest", "stale_v04"),
        ("deps", "stale_v04"),
        ("past", "stale_v04"),
        ("missing", "unresolved_confirmation"),
        ("owns", "altered_dependency"),
        ("quarantine", "altered_dependency"),
    ],
)
def test_no_silent_reauthorization(tmp_path, edit, reason):
    spec = _SPEC.copy()
    history = _rule_history(spec)
    if edit == "digest":
        spec["confirmed_rule_sha256"] = "invalid"
    elif edit == "deps":
        spec["confirmed_dep_hashes"] = {}
    elif edit == "past":
        spec["confirmed_at_revision"] = 1  # passage absent then, even though fresh now
    elif edit == "missing":
        spec["confirmed_at_revision"] = 99
    else:
        history[1].extend(
            [
                _node("Char", "a"),
                _edge("owner", "owns", "a" if edit == "owns" else "room", "hall"),
            ]
        )
    _source(tmp_path / "db", history)
    report = migrate_sqlite_to_loro(tmp_path / "db", tmp_path / "main.loro")
    result = LoroKBStore(tmp_path / "main.loro").snapshot().nodes["door"].formal_spec
    assert result.state == "suspended" and result.confirmed_at_frontier is None
    assert report.formal_spec_audit[0]["reason"] == reason


@pytest.mark.parametrize(
    "layer,provenance,counts",
    [("contract", "model_inferred", False), ("contract", "author_stated", True), ("norm", "model_inferred", True)],
)
def test_a_confirmed_exemption_that_no_longer_counts(tmp_path, layer, provenance, counts):
    from iceberg.formal.runner import is_formal_spec_stale
    from iceberg.migrate_v04_to_v05 import _OWN, _VALIDITY, _sha

    spec = _SPEC.copy()
    history = _rule_history(spec)
    door = history[0][0]
    door.update(layer=layer, rigor="hard")
    exempt = _v04_payload(
        EdgeAssertion(
            id="^exempt", rel="bound_by", src="ann", dst="door", props={"exempt": True}, provenance=provenance
        )
    )
    history[1].extend([_node("Char", "ann"), dict(exempt, view="W")])
    own = {k: v for k, v in door.items() if k in _OWN}
    who = ["ann", {"exempt": True}, {k: v for k, v in exempt.items() if k in _VALIDITY}]
    deps = {**spec["confirmed_dep_hashes"], "door": _sha([own, [who]])}
    spec["confirmed_dep_hashes"] = deps
    spec["confirmed_rule_sha256"] = _sha(
        [spec["template_id"], spec["template_version"], spec["slot_bindings"], sorted(deps.items())]
    )
    history[2] = [dict(door, formal_spec=spec)]
    history.append([_node("Char", "bystander")])
    _source(tmp_path / "db", history)
    report = migrate_sqlite_to_loro(tmp_path / "db", tmp_path / "main.loro")
    assert report.ok, report.validation
    snap = LoroKBStore(tmp_path / "main.loro").snapshot()
    rule = snap.nodes["door"]
    assert rule.formal_spec.state == ("active" if counts else "suspended")
    assert is_formal_spec_stale(rule, snap) is not counts
    assert [a["reason"] for a in report.formal_spec_audit] == ["verified" if counts else "exemption_not_counted"]


def test_destination_must_be_named_loro(tmp_path):
    _source(tmp_path / "db", [[_node("Char", "ann")]])
    with pytest.raises(ValueError, match="must be named"):
        migrate_sqlite_to_loro(tmp_path / "db", tmp_path / "out" / "new.kb")
    assert [p.name for p in tmp_path.iterdir()] == ["db"]
