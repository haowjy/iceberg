"""Replay a GraphKB v0.4.1 SQLite store or full JSONL export into the current Iceberg schema.

    python -m iceberg.migrate_v04_to_v05 OLD.sqlite NEW.loro

Use a fresh output directory: sibling branches belong to the same project. Migration
does not write through the live transaction gate: an old revision can contain errors,
and quarantine can require removing a previously valid edge.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sqlite3
from collections import Counter
from collections.abc import Iterable
from contextlib import closing
from dataclasses import dataclass, field
from graphlib import TopologicalSorter
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from ._store_format import (
    MAP_NAMES,
    Maps,
    deserialize_record,
    legacy_thread_commitment,
    serialize_record,
    set_visibility,
)
from .schema import Constraint, QueryContext, Snapshot
from .store import STORE_SCHEMA_VERSION, _branch_directory, _snapshot, store_path
from .store_loro import LoroKBStore, format_frontiers
from .validator import Pack, validate_raw_maps

type Payload = dict[str, Any]
type Rows = dict[str, tuple[str, Payload]]
_NAMES = dict(
    zip(
        ("node", "edge", "delivery", "belief", "reader", "signal"),
        MAP_NAMES,
        strict=True,
    )
)


@dataclass
class MigrationReport:
    source_schema_version: int = 4
    target_schema_version: str = STORE_SCHEMA_VERSION
    records_migrated: int = 0
    changes: Counter[str] = field(default_factory=Counter)
    revision_map: dict[str, str] = field(default_factory=dict)
    quarantined_records: list[Payload] = field(default_factory=list)
    formal_spec_audit: list[Payload] = field(default_factory=list)
    validation: dict[str, Payload] = field(default_factory=dict)

    @property
    def ok(self) -> bool:
        return all(v["ok"] for v in self.validation.values())

    def to_json(self) -> str:
        return json.dumps(vars(self), ensure_ascii=False, sort_keys=True, indent=2)


@dataclass
class _Branch:
    parent: str | None
    fork: int | None
    head: int
    revisions: dict[int, Rows] = field(default_factory=dict)


def _history(lines: Iterable[Payload]) -> dict[str, _Branch]:
    branches: dict[str, _Branch] = {}
    for row in lines:
        branch = row["branch_id"]
        match row["type"]:
            case "branch":
                branches[branch] = _Branch(row["parent_branch"], row["fork_revision"], row["head_revision"])
            case "revision":
                branches[branch].revisions[row["revision_id"]] = {}
            case "record":
                record = row["payload"]
                if record["id"] != row["id"]:
                    raise ValueError(f"Record ID mismatch: {row['id']}")
                rows = branches[branch].revisions[row["revision_id"]]
                rows[row["id"]] = (_NAMES[row["record_kind"]], record)
            case _:
                raise ValueError(f"Unexpected export row: {row['type']}")
    if "main" not in branches:
        raise ValueError("Expected a full v0.4 export including main")
    for name, b in branches.items():
        if sorted(b.revisions) != list(range(1, b.head + 1)):
            raise ValueError(f"Incomplete revisions on {name}")
    return branches


def _sqlite_rows(db: sqlite3.Connection) -> Iterable[Payload]:
    db.row_factory = sqlite3.Row
    db.execute("BEGIN")
    if db.execute("PRAGMA user_version").fetchone()[0] != 4:
        raise ValueError("Expected GraphKB SQLite user_version 4")
    for kind, table in (("branch", "branches"), ("revision", "revisions"), ("record", "records")):
        for row in db.execute(f"SELECT * FROM {table}"):
            data = dict(row)
            if kind == "record":
                data["payload"] = json.loads(data.pop("payload_json"))
            yield {"type": kind, **data}


@dataclass
class _State:
    raw: Rows = field(default_factory=dict)
    maps: Maps = field(default_factory=lambda: {name: {} for name in MAP_NAMES})
    origins: dict[str, tuple[str, str | None]] = field(default_factory=dict)
    altered: set[str] = field(default_factory=set)

    def fork(self) -> _State:
        # Raw payloads are immutable; preserve the branch that first acquired each spec.
        return _State(
            self.raw.copy(),
            {k: v.copy() for k, v in self.maps.items()},
            self.origins.copy(),
            self.altered.copy(),
        )


def _convert(raw: Payload, state: _State, changes: Counter[str]) -> Payload | None:
    p = raw.copy()
    view = p.pop("view", None)
    if view is not None:
        changes["view_dropped"] += 1
    if view == "D" and (("kind" in p and p["kind"] != "Thread") or "rel" in p):
        state.altered.add(p["id"])
    if view == "H" and p.get("canon_status") not in ("hypothetical", "rejected"):
        p["canon_status"] = "hypothetical"
        changes["hypothetical"] += 1
        state.altered.add(p["id"])
    if p.get("spans"):
        p["spans"] = [span.copy() for span in p["spans"]]
        for span in p["spans"]:
            span.update(block_id=None, quote=span.pop("text", None))
            changes["text_to_quote"] += 1
    if "kind" in p:
        set_visibility(p)
    if p.get("kind") == "Thread":
        closure = p.pop("closure", None) or {}
        status = p.get("status", "open")
        new = {"payoff": "resolved", "deferred": "parked", "abandoned": "parked"}.get(status, status)
        reason = closure.get("reason")
        if status == "abandoned" and reason in ("refuted", "confounded"):
            new = "refuted"
        note = closure.get("note", "")
        if reason == "confounded":
            note = f"{note} [migrated: confounded]".strip()
        p.update(
            status=new,
            closed_by=closure.get("closed_by", []),
            closure_note=note,
            commitment=legacy_thread_commitment(new),
        )
        if closure or status != new:
            changes[f"{status}_to_{new}"] += 1
            state.altered.add(p["id"])
    rel = p.get("rel")
    if rel in ("precondition_for", "complicates", "thwarts", "owns"):
        state.altered.add(p["id"])
        if rel == "owns":
            src, dst = (state.raw.get(p[k], ("", {}))[1].get("kind") for k in ("src", "dst"))
            if src not in ("Char", "Group") or dst not in ("Place", "Object"):
                return None
            p["rel"] = "controls"
            p["meta"] = {**p.get("meta", {}), "migrated_from_rel": "owns"}
        elif rel == "precondition_for":
            p["rel"] = "enables"
        else:
            p["rel"] = "hinders"
            p["props"] = dict(p.get("props", {}))
            p["props"].setdefault("severity", "partial" if rel == "complicates" else "full")
        changes[f"{rel}_to_{p['rel']}"] += 1
    p.pop("formal_spec", None)
    return p


def _collisions(state: _State, pack: Pack) -> Iterable[tuple[str, Payload]]:
    edges = state.maps["edges"]
    discourse = {
        rid
        for rid in edges
        if state.raw[rid][1].get("view") == "D"
        and state.raw[rid][1]["rel"] in {"contains", "located_at", "controls", "owns"}
    }
    while discourse:
        errors = validate_raw_maps(state.maps, pack=pack).errors
        for d in errors:
            if not d.rule_id.startswith(("R4_", "F2_")):
                continue
            candidates = set(d.witness_ids) & discourse
            if candidates and set(d.witness_ids) - discourse:
                rid = min(candidates)
                break
            # Cycle diagnostics name places, not edges. Only quarantine a contains
            # edge if removing it actually breaks the cycle at its source.
            if d.field == "parent_place_id":
                for rid in sorted(discourse):
                    edge = state.raw[rid][1]
                    if edge["rel"] != "contains" or edge["src"] != d.subject_id:
                        continue
                    without = {k: v for k, v in edges.items() if k != rid}
                    if d not in validate_raw_maps({**state.maps, "edges": without}, pack=pack).errors:
                        break
                else:
                    continue
                break
        else:
            return
        discourse.remove(rid)
        del edges[rid]
        state.altered.add(rid)
        yield rid, d.model_dump(mode="json")


def _sha(value: Any) -> str:
    return hashlib.sha256(
        json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


# Frozen v0.4 runner contract. SQLite contains full model_dump_json payloads:
# in particular, view was a subclass field and *was* hashed, unlike frame_id.
_BOOKKEEPING = {
    "frame_id",
    "canon_status",
    "provenance",
    "variance",
    "attestation",
    "supersedes",
    "spans",
    "meta",
    "external_id",
}
_OWN = {
    "statement",
    "layer",
    "rigor",
    "cost_or_consequence",
    "enforced_by",
    "exception_or_dissent",
    "forbids_tags",
    "locked_hashes",
}
_VALIDITY = {
    "valid_from_story",
    "valid_until_story",
    "valid_from_page",
    "valid_until_page",
}


def _verify_old(state: _State, snap: Snapshot, cid: str, spec: Payload) -> str | None:
    from .formal.asp_compiler import exemptions
    from .formal.runner import RULE_TEMPLATES, _slot_nodes, _slot_problem

    tid, slots = spec["template_id"], spec["slot_bindings"]
    if (
        cid not in snap.nodes
        or _slot_problem(tid, slots, snap)
        or RULE_TEMPLATES[tid].version != spec["template_version"]
    ):
        return "stale_v04"
    active = {
        rid: p
        for rid, (_, p) in state.raw.items()
        if p.get("canon_status", "committed") == "committed" and p.get("view") != "H"
    }
    hidden = {p.get("supersedes") for p in active.values()}
    edges = [e for rid, e in active.items() if rid not in hidden and "rel" in e]

    def semantic(p: Payload) -> Payload:
        return {k: v for k, v in p.items() if k not in _BOOKKEEPING}

    excused = [
        e
        for e in edges
        if e["rel"] == "bound_by" and e["dst"] == cid and e.get("props", {}).get("exempt") is True
    ]
    exempt = sorted(
        ([e["src"], e["props"], {k: v for k, v in e.items() if k in _VALIDITY}] for e in excused),
        key=_sha,
    )
    own = {k: v for k, v in active[cid].items() if k in _OWN}
    deps = {cid: _sha([own, exempt])}
    for nid in _slot_nodes(tid, slots, snap):
        incident = sorted(
            (
                semantic(e)
                for e in edges
                if (e["rel"] == "located_at" and e["src"] == nid)
                or (e["rel"] == "connected_to" and nid in (e["src"], e["dst"]))
            ),
            key=_sha,
        )
        deps[nid] = (
            "absent" if nid not in active or nid in hidden else _sha([semantic(active[nid]), incident])
        )
    digest = _sha([tid, spec["template_version"], slots, sorted(deps.items())])
    if deps != spec["confirmed_dep_hashes"] or digest != spec["confirmed_rule_sha256"]:
        return "stale_v04"
    bound = set(deps) | {x[0] for x in exempt}
    if bound & state.altered or any(
        e["id"] in state.altered and bound.intersection((e["src"], e["dst"])) for e in edges
    ):
        return "altered_dependency"
    constraint = snap.nodes[cid]
    assert isinstance(constraint, Constraint)
    # The author confirmed a rule that excused these. It now holds them to it.
    if {e["id"] for e in excused} != {e.id for e in exemptions(constraint, snap)}:
        return "exemption_not_counted"
    return None


def _formal(state: _State, saved: dict[str, _State], key: str, report: MigrationReport) -> None:
    if not state.origins:
        return
    from .formal.runner import SEMANTIC_HASH_VERSION, _dependency_hashes, _rule_sha

    snap = _snapshot("", state.maps, QueryContext())[0]
    for cid, (origin, suspended) in sorted(state.origins.items()):
        spec = state.raw[cid][1]["formal_spec"].copy()
        rev = spec.pop("confirmed_at_revision", None)
        source = f"{origin}:{rev}"
        frontier = report.revision_map.get(source)
        spec["confirmed_at_frontier"] = None
        if spec["state"] != "active":
            reason = "already_inactive"
        elif suspended:
            reason = suspended
        elif source not in saved or frontier is None:
            reason = "unresolved_confirmation"
        else:
            old = saved[source]
            reason = _verify_old(old, _snapshot(frontier, old.maps, QueryContext())[0], cid, spec)
            # A later edit may have staled the rule without ever rewriting its row.
            reason = reason or _verify_old(state, snap, cid, spec)
        if reason and spec["state"] == "active":
            # Only a new source confirmation may lift a suspension, not a later
            # coincidental hash match or a fork copying the same old row.
            state.origins[cid] = (origin, reason)
            spec["state"] = "suspended"
        elif not reason:
            constraint = snap.nodes[cid]
            assert isinstance(constraint, Constraint)
            tid, slots = spec["template_id"], spec["slot_bindings"]
            deps = _dependency_hashes(constraint, tid, slots, snap)
            spec.update(
                confirmed_at_frontier=frontier,
                confirmed_dep_hashes=deps,
                confirmed_rule_sha256=_rule_sha(tid, spec["template_version"], slots, deps),
            )
        current = json.loads(state.maps["nodes"][cid])
        if current.get("formal_spec") == spec:
            continue
        current["formal_spec"] = spec
        state.maps["nodes"][cid] = serialize_record(deserialize_record("nodes", json.dumps(current)))
        report.formal_spec_audit.append(
            {
                "id": cid,
                "revision": key,
                "confirmation": source,
                "state": spec["state"],
                "reason": reason or "verified",
                "confirmed_at_frontier": spec["confirmed_at_frontier"],
                "semantic_hash_version": SEMANTIC_HASH_VERSION if not reason else None,
            }
        )


def _replay(branches: dict[str, _Branch], store: LoroKBStore, validate_result: bool) -> MigrationReport:
    report = MigrationReport()
    order = TopologicalSorter({name: [b.parent] if b.parent else [] for name, b in sorted(branches.items())})
    forks = {(b.parent, b.fork) for b in branches.values() if b.parent}
    confirmations = {
        p["formal_spec"].get("confirmed_at_revision")
        for b in branches.values()
        for rows in b.revisions.values()
        for _, p in rows.values()
        if p.get("formal_spec")
    }
    saved: dict[str, _State] = {}
    for branch in order.static_order():
        b = branches[branch]
        state = _State()
        if b.parent:
            base = f"{b.parent}:{b.fork}"
            store.create_branch(branch, from_branch=b.parent, at_frontier=report.revision_map[base])
            state = saved[base].fork()
        doc = store._load(branch)
        # Reproducible frontier IDs for this input, independent of Loro's random
        # writer IDs for project initialization and branch registry operations.
        doc.peer_id = int(_sha([store.pack, branch, b.parent, b.fork, b.revisions])[:16], 16)
        for rev, rows in sorted(b.revisions.items()):
            key = f"{branch}:{rev}"
            for rid, (_, p) in sorted(rows.items()):
                if not p.get("formal_spec"):
                    state.origins.pop(rid, None)
                elif p["formal_spec"] != state.raw.get(rid, ("", {}))[1].get("formal_spec"):
                    state.origins[rid] = (branch, None)
            state.raw.update(rows)
            state.altered.difference_update(rows)
            changed = set(rows)
            for rid, (name, raw) in sorted(rows.items()):
                payload = _convert(raw, state, report.changes)
                if payload is None:
                    state.maps[name].pop(rid, None)
                    report.quarantined_records.append(
                        {
                            "id": rid,
                            "revision": key,
                            "reason": "owns_invalid_endpoints",
                            "payload": raw,
                        }
                    )
                else:
                    state.maps[name][rid] = serialize_record(deserialize_record(name, json.dumps(payload)))
            for rid, diagnostic in _collisions(state, store.pack):
                changed.add(rid)
                report.quarantined_records.append(
                    {
                        "id": rid,
                        "revision": key,
                        "reason": "view_d_r4_f2_collision",
                        "diagnostic": diagnostic,
                        "payload": state.raw[rid][1],
                    }
                )
            _formal(state, saved, key, report)
            report.records_migrated += sum(rid in state.maps[name] for rid, (name, _) in rows.items())
            for rid in sorted(changed | state.origins.keys()):
                name = state.raw[rid][0]
                collection = doc.get_map(name)
                if rid in state.maps[name]:
                    collection.insert(rid, state.maps[name][rid])
                elif rid in collection:
                    collection.delete(rid)
            # Empty and fully quarantined revisions still have a distinct checkout.
            doc.get_map("meta").insert("migration_revision", key)
            doc.set_next_commit_message(json.dumps({"actor": "migrate_v04", "revision": key}))
            doc.commit()
            report.revision_map[key] = format_frontiers(doc.oplog_frontiers)
            if (branch, rev) in forks or rev in confirmations:
                saved[key] = state.fork()
        if (branch, 0) in forks:
            saved[f"{branch}:0"] = _State()
            report.revision_map[f"{branch}:0"] = ""
        store._publish(branch, doc)
        if validate_result:
            result = validate_raw_maps(store.raw_maps(branch), pack=store.pack)
            report.validation[branch] = dict(ok=result.ok, **result.model_dump(mode="json"))
    return report


def _migrate(
    branches: dict[str, _Branch],
    out: Path,
    pack: Pack,
    report_path: Path | None,
    validate_result: bool,
) -> MigrationReport:
    path = report_path or out.with_name("migration_report.json")
    branch_dir = _branch_directory(store_path(out))
    if out.exists() or (len(branches) > 1 and branch_dir.exists()):
        raise FileExistsError("Use a fresh destination for the migrated project")
    if path.resolve() == out.resolve() or (
        len(branches) > 1 and path.resolve().is_relative_to(branch_dir.resolve())
    ):
        raise ValueError("Report and store must have distinct paths")
    out.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=out.parent) as tmp:
        staged = Path(tmp) / "main.loro"
        with LoroKBStore(staged, pack=pack) as store:
            report = _replay(branches, store, validate_result)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(report.to_json() + "\n", encoding="utf-8")
        staged_branches = _branch_directory(staged)
        if staged_branches.exists():
            staged_branches.rename(branch_dir)
        staged.rename(out)
    return report


def migrate_sqlite_to_loro(
    sqlite_path: Path,
    out_loro_path: Path,
    *,
    pack: Pack = "fiction",
    report_path: Path | None = None,
    validate_result: bool = True,
) -> MigrationReport:
    path = report_path or out_loro_path.with_name("migration_report.json")
    if path.exists() and path.samefile(sqlite_path):
        raise ValueError("Report would overwrite source")
    with closing(sqlite3.connect(sqlite_path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        branches = _history(_sqlite_rows(db))
    return _migrate(branches, out_loro_path, pack, path, validate_result)


def migrate_jsonl_to_loro(
    jsonl_text: str,
    out_loro_path: Path,
    *,
    pack: Pack = "fiction",
    validate_result: bool = True,
) -> MigrationReport:
    return _migrate(_jsonl_history(jsonl_text), out_loro_path, pack, None, validate_result)


def _jsonl_history(text: str) -> dict[str, _Branch]:
    return _history(json.loads(line) for line in text.splitlines() if line.strip())


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--format", choices=("sqlite", "jsonl"), default="sqlite")
    parser.add_argument("--pack", choices=("fiction", "core"), default="fiction")
    parser.add_argument("--report", type=Path)
    parser.add_argument("--no-validate", action="store_true")
    args = parser.parse_args()
    path = args.report or args.output.with_name("migration_report.json")
    if path.exists() and path.samefile(args.source):
        parser.error("Report would overwrite source")
    if args.format == "sqlite":
        report = migrate_sqlite_to_loro(
            args.source,
            args.output,
            pack=args.pack,
            report_path=path,
            validate_result=not args.no_validate,
        )
    else:
        branches = _jsonl_history(args.source.read_text(encoding="utf-8"))
        report = _migrate(branches, args.output, args.pack, path, not args.no_validate)
    print(path)
    return int(not report.ok)


if __name__ == "__main__":
    raise SystemExit(main())
