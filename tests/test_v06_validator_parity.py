"""Parity, transaction, merge-plan, and schema tests for Iceberg v0.6."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

import iceberg_core
import pytest
from pydantic import ValidationError

from iceberg import ops, schema, validator
from iceberg.schema import (
    REOPENABLE_THREAD_STATUSES,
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
    Object,
    Place,
    QueryContext,
    ReaderAssertion,
    SignalAssertion,
    Snapshot,
    SourceSpan,
    Thread,
    ValidationSnapshot,
)
from iceberg.store import deserialize_record, serialize_record

_FIXTURES_PATH = Path(__file__).parent / "fixtures" / "v06_validator_parity_fixtures.json"
_FIXTURES_DATA: dict[str, Any] = json.loads(_FIXTURES_PATH.read_text(encoding="utf-8"))
_PARITY_CASES: list[dict[str, Any]] = _FIXTURES_DATA["cases"]


def _empty_maps() -> dict[str, dict[str, str]]:
    return {"nodes": {}, "edges": {}, "deliveries": {}, "beliefs": {}, "reader": {}, "signals": {}}


def _char_json(
    cid: str,
    name: str,
    *,
    provenance: str = "model_inferred",
    description: str = "",
) -> str:
    return Char(id=cid, name=name, provenance=provenance, description=description).model_dump_json()


# ---------------------------------------------------------------------------
# 1. Golden parity suite; rust/iceberg-core/tests/parity.rs runs the same fixtures
# ---------------------------------------------------------------------------


def test_parity_fixture_count() -> None:
    assert _FIXTURES_DATA["version"] == "0.7.0"
    assert len(_PARITY_CASES) == 116
    assert len(_FIXTURES_DATA["transactions"]) == 64
    assert len(_FIXTURES_DATA["wire"]) == 58


@pytest.mark.parametrize("case", _PARITY_CASES, ids=[c["name"] for c in _PARITY_CASES])
def test_golden_parity_case(case: dict[str, Any]) -> None:
    result = validator.validate_raw_maps(
        case["maps"],
        pack=case["pack"],
        source_texts=case.get("source_texts"),
        historical_status=case.get("historical_status"),
    )
    assert result.abi_version == validator.ABI_VERSION == 5
    got = sorted((d.rule_id, d.severity, d.subject_id) for d in result.diagnostics)
    expected = sorted((r, s, subj) for r, s, subj in case["expected_rule_ids"])
    assert got == expected, f"{case['name']}: got {got}, expected {expected}"


    _check_repairable(result.diagnostics)


def _check_repairable(diagnostics: tuple[schema.Diagnostic, ...]) -> None:
    """Every diagnostic carries a published code and advice that names a record it is about."""
    published = {(rule, code) for rule, code, _ in iceberg_core.diagnostic_codes()}
    for d in diagnostics:
        assert (d.rule_id, d.code) in published
        assert d.advice and any(rid in d.advice for rid in (d.subject_id, *d.witness_ids)), d


@pytest.mark.parametrize("case", _FIXTURES_DATA["transactions"], ids=lambda c: c["name"])
def test_golden_transaction(case: dict[str, Any]) -> None:
    ctx = CommitContext(**case["ctx"])
    result = validator.validate_transaction(case["before"], case["after"], ctx)
    got = sorted([d.rule_id, d.code, d.severity, d.subject_id, d.field] for d in result.all_diagnostics)
    assert got == sorted(case["expected"])
    assert result.ok == all(e[2] == "warning" for e in case["expected"])
    _check_repairable(result.all_diagnostics)
    # The same change arriving by merge meets the same gate.
    plan = validator.plan_merge(case["before"], case["before"], case["after"], ctx)
    assert plan.conflicts == ()
    assert plan.ok == result.ok
    assert plan.validation.new_errors == result.new_errors


@pytest.mark.parametrize("wire", _FIXTURES_DATA["wire"], ids=lambda w: w["record"][:90])
def test_python_and_rust_accept_the_same_records(wire: dict[str, Any]) -> None:
    rid = json.loads(wire["record"])["id"]
    result = validator.validate_raw_maps({wire["map"]: {rid: wire["record"]}}, pack="core")
    assert wire["valid"] == all(d.code != "record-invalid" for d in result.diagnostics)
    if wire["valid"]:
        full = serialize_record(deserialize_record(wire["map"], wire["record"]))
        again = validator.validate_raw_maps({wire["map"]: {rid: full}}, pack="core")
        assert again.diagnostics == result.diagnostics
    else:
        with pytest.raises(ValidationError):
            deserialize_record(wire["map"], wire["record"])


def test_validate_raw_maps_rejects_unknown_map() -> None:
    with pytest.raises(ValueError, match="Unknown map"):
        validator.validate_raw_maps({"bogus": {}})


# ---------------------------------------------------------------------------
# 2. Typed Snapshot & ValidationSnapshot round-trip via validator.validate
# ---------------------------------------------------------------------------


def test_validate_snapshot_clean_roundtrip() -> None:
    snap = Snapshot(
        branch_id="main",
        frontier="1:1",
        nodes={
            "c:alice": Char(id="c:alice", name="Alice", description="Detective", tags=("lead",)),
            "p:hall": Place(id="p:hall", name="Hall"),
            "o:key": Object(id="o:key", name="Brass Key", unique=True),
            "f:secret": Fact(
                id="f:secret",
                text="The lock was picked",
                role="clue",
                visibility="secret",
                observable_sign="Scratch marks on the brass lock",
            ),
            "e:arrive": Event(
                id="e:arrive",
                summary="Alice arrives",
                location_id="p:hall",
                actors=("c:alice",),
                t_story=10,
                t_page=1,
                tags=("opening",),
            ),
            "t:case": Thread(
                id="t:case",
                summary="Solve the break-in",
                status="open",
                setup_event_id="e:arrive",
            ),
            "g:guild": Group(id="g:guild", name="Watch", description="City watch", leader_id="c:alice"),
            "k:law": Constraint(id="k:law", name="Law", statement="No trespass", rigor="soft"),
        },
        edges={
            "^loc1": EdgeAssertion(id="^loc1", src="c:alice", rel="located_at", dst="p:hall", valid_from_story=10),
            "^hold1": EdgeAssertion(id="^hold1", src="c:alice", rel="holds", dst="o:key", valid_from_story=10),
            "^hin1": EdgeAssertion(
                id="^hin1", src="k:law", rel="hinders", dst="t:case", props={"severity": "partial"}
            ),
        },
        deliveries={
            "^d1": DeliveryRecord(
                id="^d1",
                recipient_id="c:alice",
                event_id="e:arrive",
                fact_id="f:secret",
                channel="private_speech",
                summary="Informant whispers about the lock",
                speech="The lock was picked.",
                t_story=10,
            ),
        },
        beliefs={
            "^b1": BeliefAssertion(
                id="^b1",
                holder="c:alice",
                target="f:secret",
                epistemic_state="knows_true",
                acquisition="observed",
                source_event="e:arrive",
                delivery_id="^d1",
                valid_from_story=10,
            ),
        },
        reader_assertions={
            "^r1": ReaderAssertion(id="^r1", target="e:arrive", exposure="prominent", revealed_at_page=None),
        },
        signals={
            "^s1": SignalAssertion(
                id="^s1",
                concept="tension",
                target="t:case",
                value=0.6,
                phase=0.25,
                cycle=0,
                spans=(SourceSpan(doc_id="ch1", quote="She turned the brass handle."),),
            ),
        },
    )
    res = validator.validate(snap)
    assert res.ok
    assert res.diagnostics == ()


def test_validate_validation_snapshot_reopenable_warning_and_dangling_error() -> None:
    vsnap = ValidationSnapshot(
        branch_id="main",
        frontier="1:2",
        nodes={
            "t:lead": Thread(
                id="t:lead",
                summary="Suspect alibi",
                status="refuted",
                closed_by=("f:alibi",),
                closure_note="Disproved by watch log",
            ),
        },
        historical_status={"f:alibi": "rejected"},
    )
    res = validator.validate(vsnap)
    assert res.ok
    assert len(res.warnings) == 1
    assert res.warnings[0].rule_id == "R7_REOPENABLE_BRANCH"
    assert res.warnings[0].subject_id == "t:lead"

    bad = Snapshot(
        branch_id="main",
        nodes={"e:1": Event(id="e:1", summary="Ghost meeting", location_id="p:missing")},
    )
    bad_res = validator.validate(bad)
    assert not bad_res.ok
    assert len(bad_res.errors) == 1
    assert bad_res.errors[0].rule_id == "R1_DANGLING_REF"
    assert bad_res.errors[0].field == "location_id"
    assert bad_res.errors[0].actual_kind == "missing"


# ---------------------------------------------------------------------------
# 3. Transaction validation (fast path, error-delta gating, trust boundary)
# ---------------------------------------------------------------------------


def test_validate_transaction_clean_fast_path() -> None:
    before = _empty_maps()
    after = _empty_maps()
    after["nodes"]["c:alice"] = _char_json("c:alice", "Alice")
    res = validator.validate_transaction(before, after, CommitContext())
    assert res.ok
    assert res.new_errors == ()
    assert res.pre_existing_errors == ()


def test_validate_transaction_pre_existing_error_does_not_block_clean_edit() -> None:
    before = _empty_maps()
    before["nodes"]["e:bad"] = Event(id="e:bad", summary="Broken", location_id="p:missing").model_dump_json()
    after = {k: dict(v) for k, v in before.items()}
    after["nodes"]["c:alice"] = _char_json("c:alice", "Alice")

    res = validator.validate_transaction(before, after, CommitContext())
    assert res.ok
    assert res.new_errors == ()
    assert len(res.pre_existing_errors) == 1
    assert res.pre_existing_errors[0].rule_id == "R1_DANGLING_REF"
    assert res.pre_existing_errors[0].subject_id == "e:bad"


def test_validate_transaction_new_error_blocks_with_op_index() -> None:
    before = _empty_maps()
    after = _empty_maps()
    after["nodes"]["e:bad"] = Event(id="e:bad", summary="Broken", location_id="p:missing").model_dump_json()

    res = validator.validate_transaction(
        before,
        after,
        CommitContext(),
        op_indices={"e:bad": 2},
    )
    assert not res.ok
    assert len(res.new_errors) == 1
    assert res.new_errors[0].rule_id == "R1_DANGLING_REF"
    assert res.new_errors[0].op_index == 2


def test_validate_transaction_e1_trust_violation_always_blocks() -> None:
    before = _empty_maps()
    before["nodes"]["c:alice"] = _char_json("c:alice", "Alice", provenance="author_stated")

    # 1) Incoming provenance exceeds caller ceiling
    after_ceiling = _empty_maps()
    after_ceiling["nodes"]["c:alice"] = _char_json("c:alice", "Alice", provenance="author_stated")
    after_ceiling["nodes"]["c:bob"] = _char_json("c:bob", "Bob", provenance="author_stated")
    res_ceiling = validator.validate_transaction(
        before, after_ceiling, CommitContext(max_provenance="model_inferred")
    )
    assert not res_ceiling.ok
    assert any(d.rule_id == "E1_TRUST_VIOLATION" and d.subject_id == "c:bob" for d in res_ceiling.new_errors)

    # 2) Downgrading higher provenance without allow_trust_override
    after_downgrade = _empty_maps()
    after_downgrade["nodes"]["c:alice"] = _char_json("c:alice", "Alice edited", provenance="model_inferred")
    res_downgrade = validator.validate_transaction(
        before, after_downgrade, CommitContext(max_provenance="model_inferred", allow_trust_override=False)
    )
    assert not res_downgrade.ok
    assert any(d.rule_id == "E1_TRUST_VIOLATION" and d.subject_id == "c:alice" for d in res_downgrade.new_errors)

    # 3) Anachrony exemption blocked when allow_anachrony_exemption=False
    after_ana = _empty_maps()
    after_ana["nodes"]["e:1"] = Event(id="e:1", summary="First", t_story=10).model_dump_json()
    after_ana["nodes"]["e:2"] = Event(id="e:2", summary="Second", t_story=5).model_dump_json()
    after_ana["edges"]["^c1"] = EdgeAssertion(
        id="^c1", src="e:2", rel="caused_by", dst="e:1", props={"anachrony": True}
    ).model_dump_json()
    res_ana = validator.validate_transaction(
        _empty_maps(), after_ana, CommitContext(allow_anachrony_exemption=False)
    )
    assert not res_ana.ok
    assert any(d.rule_id == "E1_TRUST_VIOLATION" and d.subject_id == "^c1" for d in res_ana.new_errors)


# ---------------------------------------------------------------------------
# 4. 3-way semantic merge planning (clean, key conflict, lineage conflict)
# ---------------------------------------------------------------------------


def test_plan_merge_clean() -> None:
    base = _empty_maps()
    base["nodes"]["c:a"] = _char_json("c:a", "A")
    target = {k: dict(v) for k, v in base.items()}
    target["nodes"]["c:b"] = _char_json("c:b", "B")
    branch = {k: dict(v) for k, v in base.items()}
    branch["nodes"]["c:c"] = _char_json("c:c", "C")

    plan = validator.plan_merge(base, target, branch, CommitContext())
    assert plan.ok
    assert plan.conflicts == ()
    assert plan.validation.ok
    assert set(plan.merged_maps["nodes"]) == {"c:a", "c:b", "c:c"}


def test_plan_merge_key_conflict() -> None:
    base = _empty_maps()
    base["nodes"]["c:a"] = _char_json("c:a", "A", description="original")
    target = _empty_maps()
    target["nodes"]["c:a"] = _char_json("c:a", "A", description="target edit")
    branch = _empty_maps()
    branch["nodes"]["c:a"] = _char_json("c:a", "A", description="branch edit")

    plan = validator.plan_merge(base, target, branch, CommitContext())
    assert not plan.ok
    assert len(plan.conflicts) == 1
    conflict = plan.conflicts[0]
    assert conflict.kind == "key_conflict"
    assert conflict.map_name == "nodes"
    assert conflict.record_id == "c:a"
    assert conflict.base_json is not None
    assert conflict.target_json is not None
    assert conflict.branch_json is not None


def test_plan_merge_dual_successor_lineage_conflict() -> None:
    base = _empty_maps()
    base["nodes"]["f:v1"] = Fact(id="f:v1", text="Original claim").model_dump_json()

    target = {k: dict(v) for k, v in base.items()}
    target["nodes"]["f:v2"] = Fact(id="f:v2", text="Target revision", supersedes="f:v1").model_dump_json()

    branch = {k: dict(v) for k, v in base.items()}
    branch["nodes"]["f:v3"] = Fact(id="f:v3", text="Branch revision", supersedes="f:v1").model_dump_json()

    plan = validator.plan_merge(base, target, branch, CommitContext())
    assert not plan.ok
    assert any(c.kind == "lineage_conflict" and c.record_id == "f:v1" for c in plan.conflicts)


# ---------------------------------------------------------------------------
# 5. Schema invariants & WriteOpBatch JSON schema export
# ---------------------------------------------------------------------------


def test_v05_view_removed_from_wire_and_computed_property() -> None:
    char = Char(id="c:1", name="Hero")
    thread = Thread(id="t:1", summary="Arc")
    edge = EdgeAssertion(id="^e1", src="c:1", rel="located_at", dst="p:1")
    delivery = DeliveryRecord(id="^d1", recipient_id="c:1", channel="initial_fact", summary="Knows")
    belief = BeliefAssertion(
        id="^b1", holder="c:1", target="f:1", epistemic_state="knows_true", acquisition="initial"
    )
    reader = ReaderAssertion(id="^r1", target="f:1")
    signal = SignalAssertion(id="^s1", concept="tension", value=0.5)
    hypo = Char(id="c:2", name="WhatIf", canon_status="hypothetical")

    assert char.view == "W"
    assert edge.view == "W"
    assert delivery.view == "B"
    assert belief.view == "B"
    assert reader.view == "R"
    assert thread.view == "D"
    assert signal.view == "D"
    assert hypo.view == "H"

    for rec in (char, thread, edge, delivery, belief, reader, signal, hypo):
        assert "view" not in rec.model_dump()
        assert "view" not in json.loads(rec.model_dump_json())

    with pytest.raises(ValidationError):
        Char(id="c:bad", name="Bad", view="W")  # type: ignore[call-arg]


def test_v05_uniform_node_fields_flat_thread_and_relaxed_reader() -> None:
    grp = Group(id="g:1", name="Guild", description="Secret order", tags=("faction",))
    ev = Event(id="e:1", summary="Duel", description="At dawn", tags=("climax",))
    assert grp.description == "Secret order"
    assert ev.tags == ("climax",)

    for exp in ("withheld", "buried", "prominent", "flagged"):
        ra = ReaderAssertion(id="^r1", target="e:1", exposure=exp, revealed_at_page=None)
        assert ra.revealed_at_page is None

    assert REOPENABLE_THREAD_STATUSES == frozenset({"blocked", "refuted"})
    assert not hasattr(schema, "ThreadClosure")
    assert not hasattr(schema, "CLOSURE_REASONS_BY_STATUS")

    for status in ("planted", "open", "advanced", "resolved", "blocked", "refuted", "parked"):
        t = Thread(id="t:1", summary="Quest", status=status, closed_by=("e:1",), closure_note="Note")
        assert t.status == status


def test_v05_dual_anchored_source_span_and_quote_stripping() -> None:
    # Flat-file offset span
    sp_off = SourceSpan(doc_id="ch1", start=0, end=10, quote="Hello text")
    stripped = sp_off.model_copy(update={"quote": None})
    assert stripped.quote is None
    assert stripped.start == 0 and stripped.end == 10

    # Quote-only span can strip quote under STRICT_CONFIG (commit-time E2 enforces anchor presence)
    sp_quote = SourceSpan(doc_id="ch1", quote="Only quote")
    stripped_empty = sp_quote.model_copy(update={"quote": None})
    assert stripped_empty.quote is None

    # Flow block + cursor span
    sp_cursor = SourceSpan(doc_id="doc1", block_id="blk1", cursor_start="Y3Vx", cursor_end="Y3Uy")
    assert sp_cursor.block_id == "blk1"

    # Pair invariant violations
    with pytest.raises(ValidationError):
        SourceSpan(doc_id="ch1", start=0, end=None)
    with pytest.raises(ValidationError):
        SourceSpan(doc_id="ch1", start=5, end=5)
    with pytest.raises(ValidationError):
        SourceSpan(doc_id="ch1", cursor_start="abc", cursor_end=None)
    with pytest.raises(ValidationError):
        SourceSpan(doc_id="ch1", cursor_start="", cursor_end="abc")


def test_v05_consolidated_edge_rels_and_props() -> None:
    e_hinder = EdgeAssertion(id="^e1", src="c:1", rel="hinders", dst="t:1", props={"severity": "full"})
    assert e_hinder.props["severity"] == "full"

    e_viol = EdgeAssertion(
        id="^e2", src="g:1", rel="violates", dst="k:1", props={"detected": True, "cost_paid": False, "public": False}
    )
    assert e_viol.props["public"] is False

    for rel in ("caused_by", "enables", "depends_on", "foreshadows", "payoff_for", "simultaneous_with"):
        EdgeAssertion(id="^e3", src="e:1", rel=rel, dst="e:2", props={"anachrony": True})

    for removed_rel in ("precondition_for", "owns", "complicates", "thwarts"):
        with pytest.raises(ValidationError):
            EdgeAssertion(id="^e4", src="c:1", rel=removed_rel, dst="o:1")  # type: ignore[arg-type]


def test_v05_frontier_and_formal_rule_spec_and_belief_descriptions() -> None:
    q = QueryContext(as_of_frontier="1:5,2:3", include_undated_reveals=True)
    assert q.as_of_frontier == "1:5,2:3"
    assert q.include_undated_reveals is True

    with pytest.raises(ValidationError):
        FormalRuleSpec(
            template_id="t1",
            template_version="1",
            slot_bindings={},
            confirmed_dep_hashes={},
            confirmed_rule_sha256="abc",
            plain_english_gloss="gloss",
            state="active",
            proposed_by="author",
            confirmed_at_frontier=None,
        )

    spec = FormalRuleSpec(
        template_id="t1",
        template_version="1",
        slot_bindings={},
        confirmed_dep_hashes={},
        confirmed_rule_sha256="abc",
        plain_english_gloss="gloss",
        state="active",
        proposed_by="author",
        confirmed_at_frontier="1:1",
    )
    assert spec.confirmed_at_frontier == "1:1"

    belief_fields = BeliefAssertion.model_fields
    assert "R6" in (belief_fields["source_event"].description or "")
    assert "Archival" in (belief_fields["origin_event_id"].description or "")


def test_export_write_op_schema_v05() -> None:
    exported = ops.export_write_op_schema()
    defs = exported["$defs"]
    assert "SetFormalSpecOp" not in defs
    assert "FormalRuleSpec" not in defs
    assert "formal_spec" not in defs["Constraint"]["properties"]
    assert "ThreadClosure" not in defs
    for model_name in ("Char", "Thread", "EdgeAssertion", "DeliveryRecord", "BeliefAssertion", "ReaderAssertion"):
        assert "view" not in defs[model_name]["properties"]


def test_runtime_core_dependency():
    import tomllib
    from importlib.metadata import files, requires

    import iceberg
    import iceberg_core
    from packaging.requirements import Requirement

    assert iceberg.ABI_VERSION == 5
    assert iceberg_core.abi_version() == iceberg.ABI_VERSION

    dist_files = [str(f) for f in (files("meridian-iceberg") or ())]
    assert any("iceberg_core" in f for f in dist_files)

    forbidden_ml = {
        "datasets",
        "numpy",
        "peft",
        "pyarrow",
        "pydantic-ai",
        "pydantic-ai-slim",
        "scikit-learn",
        "spacy",
        "torch",
        "transformers",
        "trl",
        "unsloth",
        "vllm",
        "xgboost-cpu",
    }
    dep_names = {Requirement(r).name.lower() for r in (requires("meridian-iceberg") or ())}
    assert dep_names.isdisjoint(forbidden_ml), f"Unexpected ML deps: {dep_names & forbidden_ml}"

    lock_path = Path(__file__).resolve().parents[1] / "uv.lock"
    if lock_path.is_file():
        lock_data = tomllib.loads(lock_path.read_text(encoding="utf-8"))
        lock_names = {pkg["name"].lower() for pkg in lock_data.get("package", [])}
        assert lock_names.isdisjoint(forbidden_ml), f"Unexpected ML deps in uv.lock: {lock_names & forbidden_ml}"


def test_strict_native_context():
    import iceberg_core

    with pytest.raises(ValueError, match="unknown field"):
        iceberg_core.validate_transaction({}, {}, '{"allow_trust_overide":true}')
    ctx = CommitContext(expected_frontier="0:1", now_iso="2026-12-28T00:00:00Z")
    assert validator.validate_transaction({}, {}, ctx).ok
    assert validator.plan_merge({}, {}, {}, ctx).ok


def test_one_sided_lineage_correction():
    old = Fact(id="f:old", text="original")
    x = Fact(id="f:x", text="first", supersedes=old.id)
    y = Fact(id="f:y", text="corrected", supersedes=old.id)
    base = {"nodes": {r.id: r.model_dump_json() for r in (old, x)}}
    rejected = x.model_copy(update={"canon_status": "rejected"})
    corrected = {"nodes": {r.id: r.model_dump_json() for r in (old, rejected, y)}}
    for target, branch in ((base, corrected), (corrected, base)):
        plan = validator.plan_merge(base, target, branch, CommitContext())
        assert plan.ok and plan.merged_maps["nodes"] == corrected["nodes"]


def test_duplicate_across_maps_error_delta():
    original = {
        "nodes": {"f:a": Fact(id="f:a", text="target").model_dump_json()},
        "reader": {"^same": ReaderAssertion(id="^same", target="f:a").model_dump_json()},
    }
    signals = {"^same": SignalAssertion(id="^same", concept="fear", value=1.0).model_dump_json()}
    before = {**original, "signals": signals}
    after = {**before, "nodes": {**before["nodes"], "c:a": _char_json("c:a", "Alice")}}
    result = validator.validate_transaction(before, after, CommitContext())
    assert result.ok
    assert [d.rule_id for d in result.pre_existing_errors] == ["E4_KIND_IMMUTABILITY"]
    assert not validator.validate_transaction(original, before, CommitContext()).ok
    moved = {"nodes": original["nodes"], "signals": signals}
    assert not validator.validate_transaction(original, moved, CommitContext()).ok
