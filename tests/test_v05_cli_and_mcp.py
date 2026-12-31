"""Comprehensive tests for Iceberg v0.5 service layer, `iceberg`/`ikb` CLI, and `fastmcp` server."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest
from fastmcp import Client

from iceberg import service
from iceberg.mcp_server import create_mcp_server
from iceberg.ops import SetFormalSpecOp, UpsertNodeOp, WriteOpBatch
from iceberg.schema import CommitContext, Constraint, FormalRuleSpec
from iceberg.store import LoroKBStore


def _run_ikb(
    *args: str,
    kb: Path | None = None,
    stdin: str | None = None,
    env: dict[str, str] | None = None,
    prog: str = "ikb",
) -> subprocess.CompletedProcess[str]:
    cmd = [sys.executable, "-m", "iceberg.cli"] if prog == "module" else [prog]
    if kb is not None:
        cmd.extend(["--kb", str(kb)])
    cmd.extend(args)
    run_env = os.environ.copy()
    run_env.pop("IKB_TRUST_MODE", None)
    run_env.pop("IKB_PATH", None)
    if env:
        run_env.update(env)
    return subprocess.run(cmd, input=stdin, text=True, capture_output=True, env=run_env, check=False)


def _json_out(proc: subprocess.CompletedProcess[str]) -> dict[str, Any]:
    return json.loads(proc.stdout)


def _seed_story_kb(kb: Path) -> None:
    """Create a rich, valid story KB via CLI commands."""
    assert _run_ikb("init", "--pack", "fiction", kb=kb).returncode == 0
    assert _run_ikb("node", "p:hall", "--kind", "Place", "--set", "name=Great Hall", kb=kb).returncode == 0
    assert _run_ikb("node", "p:vault", "--kind", "Place", "--set", "name=Secret Vault", kb=kb).returncode == 0
    assert _run_ikb(
        "node", "c:alice", "--kind", "Char", "--set", "name=Alice", "--set", "motive=Find the key", kb=kb
    ).returncode == 0
    assert _run_ikb("node", "c:bob", "--kind", "Char", "--set", "name=Bob", kb=kb).returncode == 0
    assert _run_ikb(
        "node", "o:key", "--kind", "Object", "--set", "name=Brass Key", "--set", "unique=true", kb=kb
    ).returncode == 0
    assert _run_ikb(
        "node",
        "e:meeting",
        "--kind",
        "Event",
        "--set",
        "summary=Alice and Bob meet in the hall",
        "--set",
        "t_story=1",
        "--set",
        "t_page=1",
        "--set",
        "location_id=p:hall",
        "--set",
        'actors=["c:alice","c:bob"]',
        kb=kb,
    ).returncode == 0
    assert _run_ikb(
        "node",
        "f:secret_map",
        "--kind",
        "Fact",
        "--set",
        "text=The vault hides a map",
        "--set",
        "visibility=secret",
        "--set",
        "observable_sign=Dusty footprints lead behind the tapestry",
        kb=kb,
    ).returncode == 0
    assert _run_ikb(
        "node",
        "t:quest",
        "--kind",
        "Thread",
        "--set",
        "summary=Recover the brass key",
        "--set",
        "status=open",
        "--set",
        "setup_event_id=e:meeting",
        kb=kb,
    ).returncode == 0
    assert _run_ikb(
        "node",
        "g:guild",
        "--kind",
        "Group",
        "--set",
        "name=Archivists",
        "--set",
        "description=Keepers of the vault",
        kb=kb,
    ).returncode == 0
    assert _run_ikb(
        "node",
        "k:no_steal",
        "--kind",
        "Constraint",
        "--set",
        "name=Guild Oath",
        "--set",
        "statement=Never steal from the vault",
        kb=kb,
    ).returncode == 0
    assert _run_ikb("edge", "c:alice", "located_at", "p:hall", "--id", "^loc_a", kb=kb).returncode == 0
    assert _run_ikb("edge", "c:bob", "located_at", "p:hall", "--id", "^loc_b", kb=kb).returncode == 0
    assert _run_ikb(
        "edge", "p:hall", "connected_to", "p:vault", "--id", "^conn1", "--props", '{"door":"open"}', kb=kb
    ).returncode == 0
    assert _run_ikb("edge", "p:hall", "sightline_to", "p:vault", "--id", "^sight1", kb=kb).returncode == 0


def test_cli_entrypoints_init_and_pack_core(tmp_path: Path) -> None:
    kb = tmp_path / "story.loro"
    # Both `iceberg` and `ikb` entrypoints work
    p_help = _run_ikb("--help", prog="iceberg")
    assert p_help.returncode == 0
    assert "Iceberg v0.7 CLI" in p_help.stdout

    p_init = _run_ikb("init", "--pack", "core", "--json", kb=kb)
    assert p_init.returncode == 0
    data = _json_out(p_init)
    assert data["ok"] is True
    assert data["pack"] == "core"

    # Refuses overwrite without --force
    p_dup = _run_ikb("init", "--pack", "fiction", "--json", kb=kb)
    assert p_dup.returncode == 1
    assert _json_out(p_dup)["ok"] is False

    # --force overwrites cleanly
    p_force = _run_ikb("init", "--pack", "fiction", "--force", "--json", kb=kb)
    assert p_force.returncode == 0
    assert _json_out(p_force)["pack"] == "fiction"


def test_cli_node_patch_upsert_formal_spec_and_spans(tmp_path: Path) -> None:
    kb = tmp_path / "kb.loro"
    assert _run_ikb("init", kb=kb).returncode == 0

    # --quote without --doc fails cleanly
    p_bad_span = _run_ikb(
        "node", "c:hero", "--kind", "Char", "--set", "name=Hero", "--quote", "She entered.", "--json", kb=kb
    )
    assert p_bad_span.returncode == 1
    assert "doc" in _json_out(p_bad_span)["error"]

    # Create with --doc + --quote + JSON array tags
    p_create = _run_ikb(
        "node",
        "c:hero",
        "--kind",
        "Char",
        "--set",
        "name=Hero",
        "--set",
        "motive=Survive",
        "--set",
        'tags=["protagonist","scout"]',
        "--doc",
        "ch1.md",
        "--quote",
        "She entered the hall.",
        "--json",
        kb=kb,
    )
    assert p_create.returncode == 0
    assert _json_out(p_create)["created"] is True

    # Patch-upsert preserves omitted fields (motive, tags, spans)
    p_patch = _run_ikb("node", "c:hero", "--set", "social_role=Ranger", "--json", kb=kb)
    assert p_patch.returncode == 0
    assert _json_out(p_patch)["created"] is False

    store = service.open_store(kb)
    hero = store.get_record("c:hero")
    assert hero is not None
    assert hero.name == "Hero"
    assert hero.motive == "Survive"
    assert hero.social_role == "Ranger"
    assert hero.tags == ("protagonist", "scout")
    assert len(hero.spans) == 1 and hero.spans[0].doc_id == "ch1.md"

    # Constraint with formal_spec: patch-upsert preserves formal_spec, explicit edit rejected
    author_ctx = CommitContext(
        branch_id="main",
        max_provenance="author_stated",
        allow_trust_override=True,
        allow_formal_spec_write=True,
    )
    rule = Constraint(id="k:law", name="Law", statement="Original law", provenance="author_stated")
    spec = FormalRuleSpec(
        template_id="no_teleport",
        template_version="1.0",
        slot_bindings={"max_speed": 10},
        confirmed_dep_hashes={},
        confirmed_rule_sha256="abc123",
        plain_english_gloss="No teleportation",
        state="active",
        proposed_by="author",
        confirmed_at_frontier=store.head_frontier("main"),
    )
    assert store.commit(WriteOpBatch(ops=(UpsertNodeOp(node=rule),)), author_ctx).ok
    assert store.commit(WriteOpBatch(ops=(SetFormalSpecOp(target_id="k:law", formal_spec=spec),)), author_ctx).ok

    # Patch statement without touching formal_spec -> succeeds and preserves formal_spec
    p_law = _run_ikb(
        "node",
        "k:law",
        "--set",
        "statement=Updated law",
        "--json",
        kb=kb,
        env={"IKB_TRUST_MODE": "author"},
    )
    assert p_law.returncode == 0
    updated_law = service.open_store(kb).get_record("k:law")
    assert isinstance(updated_law, Constraint)
    assert updated_law.statement == "Updated law"
    assert updated_law.formal_spec == spec

    # Attempting to overwrite formal_spec via `ikb node` -> exit code 2 E1_TRUST_VIOLATION
    bad_spec = spec.model_copy(update={"plain_english_gloss": "Hacked"}).model_dump_json()
    p_hack = _run_ikb("node", "k:law", "--set", f"formal_spec={bad_spec}", "--json", kb=kb)
    assert p_hack.returncode == 2
    err = _json_out(p_hack)
    assert err["ok"] is False
    assert any(d["rule_id"] == "E1_TRUST_VIOLATION" for d in err["new_errors"])


def test_cli_edge_belief_delivery_reader_signal_retract_supersede(tmp_path: Path) -> None:
    kb = tmp_path / "kb.loro"
    _seed_story_kb(kb)

    # Edge auto-ID + idempotency key
    p_e1 = _run_ikb("edge", "c:alice", "holds", "o:key", "--json", kb=kb)
    assert p_e1.returncode == 0
    eid1 = _json_out(p_e1)["id"]
    assert eid1.startswith("^e_") and len(eid1) == 35  # ^e_ + 32 hex chars

    p_idem1 = _run_ikb(
        "edge", "c:alice", "relates_to", "c:bob", "--idempotency-key", "alice-bob-rel", "--props", '{"trust":1}', "--json", kb=kb
    )
    p_idem2 = _run_ikb(
        "edge", "c:alice", "relates_to", "c:bob", "--idempotency-key", "alice-bob-rel", "--props", '{"trust":1}', "--json", kb=kb
    )
    assert p_idem1.returncode == 0 and p_idem2.returncode == 0
    assert _json_out(p_idem1)["id"] == _json_out(p_idem2)["id"]

    # Delivery with --speech + belief with distinct --source-event vs --origin-event
    p_del = _run_ikb(
        "delivery",
        "c:alice",
        "audible_speech",
        "--id",
        "^d1",
        "--summary",
        "Bob tells Alice about the secret map",
        "--speech",
        "There is a map in the vault.",
        "--event",
        "e:meeting",
        "--fact",
        "f:secret_map",
        "--t-story",
        "1",
        "--json",
        kb=kb,
    )
    assert p_del.returncode == 0

    p_bel = _run_ikb(
        "belief",
        "c:alice",
        "knows_true",
        "f:secret_map",
        "--id",
        "^b1",
        "--via",
        "told_by",
        "--source-event",
        "e:meeting",
        "--origin-event",
        "e:meeting",
        "--delivery",
        "^d1",
        "--modality",
        "factual",
        "--value",
        "true",
        "--json",
        kb=kb,
    )
    assert p_bel.returncode == 0

    # Reader without --page (optional in v0.5!)
    p_rd = _run_ikb(
        "reader",
        "e:meeting",
        "--id",
        "^r1",
        "--exposure",
        "prominent",
        "--narrator",
        "c:alice",
        "--reliability",
        "reliable",
        "--framing",
        "Opening scene",
        "--json",
        kb=kb,
    )
    assert p_rd.returncode == 0
    assert _json_out(p_rd)["revealed_at_page"] is None

    # Signal
    p_sig = _run_ikb(
        "signal",
        "tension",
        "0.75",
        "--id",
        "^s1",
        "--target",
        "c:alice",
        "--page",
        "1",
        "--story",
        "1",
        "--phase",
        "0.25",
        "--cycle",
        "1",
        "--note",
        "Rising suspense",
        "--json",
        kb=kb,
    )
    assert p_sig.returncode == 0

    # Supersede via --with-json - (stdin) and via --set patch mode
    assert _run_ikb("node", "f:clue", "--kind", "Fact", "--set", "text=Initial clue", kb=kb).returncode == 0
    replacement_fact = json.dumps(
        {
            "id": "f:clue_v2",
            "kind": "Fact",
            "text": "Revised clue with new detail",
        }
    )
    p_sup = _run_ikb("supersede", "f:clue", "--with-json", "-", "--json", stdin=replacement_fact, kb=kb)
    assert p_sup.returncode == 0
    assert _json_out(p_sup)["new_id"] == "f:clue_v2"

    p_sup_patch = _run_ikb("supersede", "f:clue_v2", "--set", "text=Final clue", "--json", kb=kb)
    assert p_sup_patch.returncode == 0
    assert _json_out(p_sup_patch)["new_id"] == "f:clue_v2_v2"

    # Retract reports dependent R7_REOPENABLE_BRANCH warnings
    assert _run_ikb("node", "f:blocker", "--kind", "Fact", "--set", "text=Bridge washed out", kb=kb).returncode == 0
    assert _run_ikb(
        "node",
        "t:crossing",
        "--kind",
        "Thread",
        "--set",
        "summary=Cross the river",
        "--set",
        "status=blocked",
        "--set",
        'closed_by=["f:blocker"]',
        kb=kb,
    ).returncode == 0
    p_ret = _run_ikb("retract", "f:blocker", "--reason", "Bridge was repaired", "--json", kb=kb)
    assert p_ret.returncode == 0
    ret_data = _json_out(p_ret)
    assert ret_data["canon_status"] == "rejected"
    assert ret_data["reason"] == "Bridge was repaired"
    assert any(w["rule_id"] == "R7_REOPENABLE_BRANCH" for w in ret_data["affected_dependents"])


def test_cli_apply_json_dsl_dry_run_and_exit_code_2(tmp_path: Path) -> None:
    kb = tmp_path / "apply.loro"
    assert _run_ikb("init", kb=kb).returncode == 0

    # Apply JSON batch with --dry-run (does not persist)
    batch_json = json.dumps(
        {
            "ops": [
                {"op": "upsert_node", "node": {"id": "c:v", "kind": "Char", "name": "Victor"}},
                {"op": "upsert_node", "node": {"id": "p:lab", "kind": "Place", "name": "Lab"}},
                {
                    "op": "assert_edge",
                    "edge": {"id": "^e1", "src": "c:v", "rel": "located_at", "dst": "p:lab"},
                },
            ]
        }
    )
    p_dry = _run_ikb("apply", "--dry-run", "--json", stdin=batch_json, kb=kb)
    assert p_dry.returncode == 0
    assert _json_out(p_dry)["dry_run"] is True
    assert service.open_store(kb).get_record("c:v") is None

    # Apply JSON batch for real
    p_real = _run_ikb("apply", "--json", stdin=batch_json, kb=kb)
    assert p_real.returncode == 0
    assert _json_out(p_real)["op_count"] == 3
    assert service.open_store(kb).get_record("c:v") is not None

    # Apply Line-DSL batch (auto-detected)
    dsl_text = ':: c:creature [Char committed] {"name":"Creature","provenance":"model_inferred"}\n'
    p_dsl = _run_ikb("apply", "--json", stdin=dsl_text, kb=kb)
    assert p_dsl.returncode == 0
    assert _json_out(p_dsl)["format"] == "dsl"
    assert service.open_store(kb).get_record("c:creature") is not None

    # Validation error -> exit code 2 with structured self-repair diagnostics
    bad_batch = json.dumps(
        {
            "ops": [
                {
                    "op": "assert_edge",
                    "edge": {"id": "^bad", "src": "p:lab", "rel": "holds", "dst": "c:v"},
                }
            ]
        }
    )
    p_bad = _run_ikb("apply", "--json", stdin=bad_batch, kb=kb)
    assert p_bad.returncode == 2
    err = _json_out(p_bad)
    assert err["ok"] is False
    assert len(err["new_errors"]) >= 1
    first = err["new_errors"][0]
    assert first["rule_id"] == "R1_DANGLING_REF"
    assert first["subject_id"] == "^bad"
    assert first["op_index"] == 0
    assert first["field"] in ("src", "dst")
    assert first["actual_kind"] is not None
    assert len(first["expected_kinds"]) >= 1

    # Check clean KB
    p_chk = _run_ikb("check", "--json", kb=kb)
    assert p_chk.returncode == 0
    assert _json_out(p_chk)["ok"] is True


def test_cli_read_verbs_pov_clusters_slices_ach_mermaid(tmp_path: Path) -> None:
    kb = tmp_path / "read.loro"
    _seed_story_kb(kb)

    # POV raw snapshot (Bob does NOT know secret fact f:secret_map)
    p_pov_snap = _run_ikb("pov", "c:bob", "--json", kb=kb)
    assert p_pov_snap.returncode == 0
    snap_data = _json_out(p_pov_snap)
    assert snap_data["mode"] == "snapshot"
    assert "f:secret_map" not in snap_data["snapshot"]["nodes"]

    # POV world packet with --place and --chars
    p_pov_pkt = _run_ikb("pov", "c:bob", "--place", "p:hall", "--chars", "c:alice,c:bob", "--json", kb=kb)
    assert p_pov_pkt.returncode == 0
    pkt_data = _json_out(p_pov_pkt)
    assert pkt_data["mode"] == "world_packet"
    assert pkt_data["packet"]["place_id"] == "p:hall"

    # find / clusters / expand
    p_find = _run_ikb("find", "Alice", "--json", kb=kb)
    assert p_find.returncode == 0
    assert any(n["node_id"] == "c:alice" for n in _json_out(p_find)["nodes"])

    p_cl = _run_ikb("clusters", "--lens", "place", "--json", kb=kb)
    assert p_cl.returncode == 0
    clusters = _json_out(p_cl)["clusters"]
    assert len(clusters) >= 1
    first_cid = clusters[0]["cluster_id"]

    p_exp = _run_ikb("expand", first_cid, "--json", kb=kb)
    assert p_exp.returncode == 0
    assert _json_out(p_exp)["cluster_id"] == first_cid

    # slices
    p_sl = _run_ikb("slice", "what_knows", "c:alice", "--json", kb=kb)
    assert p_sl.returncode == 0
    sl_data = _json_out(p_sl)
    assert sl_data["frontier"] == service.open_store(kb).head_frontier("main")
    assert _run_ikb("slice", "sightlines", "p:hall", "--json", kb=kb).returncode == 0
    assert _run_ikb("slice", "open_setups", "--json", kb=kb).returncode == 0
    assert _run_ikb("slice", "reader_knows", "--json", kb=kb).returncode == 0
    assert _run_ikb("slice", "trace_back", "t:quest", "--json", kb=kb).returncode == 0
    assert _run_ikb("slice", "trace_forward", "e:meeting", "--json", kb=kb).returncode == 0
    assert _run_ikb("slice", "relations", "c:alice", "--json", kb=kb).returncode == 0

    # ACH matrix (JSON + Markdown table)
    assert _run_ikb("node", "f:h1", "--kind", "Fact", "--set", "text=Inside job", "--set", "role=claim", kb=kb).returncode == 0
    assert _run_ikb("node", "f:h2", "--kind", "Fact", "--set", "text=External thief", "--set", "role=claim", kb=kb).returncode == 0
    assert _run_ikb("node", "f:ev1", "--kind", "Fact", "--set", "text=Lock intact", "--set", "role=evidence", kb=kb).returncode == 0
    assert _run_ikb("edge", "f:ev1", "implies", "f:h1", "--id", "^imp1", kb=kb).returncode == 0
    assert _run_ikb("edge", "f:ev1", "refutes", "f:h2", "--id", "^ref1", kb=kb).returncode == 0

    p_ach_json = _run_ikb("ach", "--hypotheses", "f:h1,f:h2", "--diagnostic-only", "--json", kb=kb)
    assert p_ach_json.returncode == 0
    ach = _json_out(p_ach_json)
    assert ach["hypotheses"][0]["hypothesis_id"] == "f:h1"
    assert len(ach["rows"]) == 1 and ach["rows"][0]["diagnostic"] is True

    p_ach_tbl = _run_ikb("ach", "--hypotheses", "f:h1,f:h2", kb=kb)
    assert p_ach_tbl.returncode == 0
    assert "| Evidence | Diag |" in p_ach_tbl.stdout

    # Mermaid cluster + causal + dynamics
    assert _run_ikb("signal", "tension", "0.5", "--target", "c:alice", "--page", "1", kb=kb).returncode == 0
    for view in ("cluster", "causal", "dynamics"):
        p_mmd = _run_ikb("mermaid", "--view", view, kb=kb)
        assert p_mmd.returncode == 0
        assert p_mmd.stdout.strip()


def test_cli_branch_diff_merge_and_export_import(tmp_path: Path) -> None:
    kb = tmp_path / "branch.loro"
    _seed_story_kb(kb)
    kb_loro_peer = tmp_path / "imp_loro_peer.loro"
    shutil.copy2(kb, kb_loro_peer)

    # Create branch
    p_br = _run_ikb("branch", "create", "alt-ending", "--from", "main", "--json", kb=kb)
    assert p_br.returncode == 0
    p_list = _run_ikb("branch", "list", "--json", kb=kb)
    assert any(b["branch_id"] == "alt-ending" for b in _json_out(p_list)["branches"])

    # Edit on branch: add node + signal + belief
    assert _run_ikb(
        "node", "c:eve", "--kind", "Char", "--set", "name=Eve", "--branch", "alt-ending", kb=kb
    ).returncode == 0
    assert _run_ikb(
        "signal", "tension", "0.9", "--target", "c:eve", "--page", "2", "--branch", "alt-ending", kb=kb
    ).returncode == 0
    assert _run_ikb(
        "belief",
        "c:eve",
        "suspects",
        "f:secret_map",
        "--via",
        "inferred",
        "--branch",
        "alt-ending",
        kb=kb,
    ).returncode == 0

    # Diff with --curves and --epistemic
    p_diff = _run_ikb("diff", "main", "alt-ending", "--curves", "--epistemic", "--json", kb=kb)
    assert p_diff.returncode == 0
    diff = _json_out(p_diff)
    assert "c:eve" in diff["added_ids"]
    assert len(diff["curves_diff"]) == 1
    assert len(diff["epistemic_diff"]) == 1

    # Dry-run merge, then real merge
    p_mdry = _run_ikb("merge", "alt-ending", "--into", "main", "--dry-run", "--json", kb=kb)
    assert p_mdry.returncode == 0
    assert service.open_store(kb).get_record("c:eve") is None

    p_merge = _run_ikb("merge", "alt-ending", "--into", "main", "--json", kb=kb)
    assert p_merge.returncode == 0
    assert service.open_store(kb).get_record("c:eve") is not None

    # Conflict merge -> exit code 2 with structured conflicts
    assert _run_ikb("branch", "create", "conflict-br", "--from", "main", kb=kb).returncode == 0
    assert _run_ikb("node", "c:alice", "--set", "social_role=MainRole", kb=kb).returncode == 0
    assert _run_ikb(
        "node", "c:alice", "--set", "social_role=BranchRole", "--branch", "conflict-br", kb=kb
    ).returncode == 0
    p_conf = _run_ikb("merge", "conflict-br", "--into", "main", "--json", kb=kb)
    assert p_conf.returncode == 2
    conf_data = _json_out(p_conf)
    assert conf_data["ok"] is False
    assert len(conf_data["conflicts"]) == 1
    assert conf_data["conflicts"][0]["record_id"] == "c:alice"

    # Export / Import round-trip for jsonl, dsl, loro (and --shallow)
    out_jsonl = tmp_path / "dump.jsonl"
    out_dsl = tmp_path / "dump.dsl"
    out_loro = tmp_path / "dump.loro"
    out_shallow = tmp_path / "shallow.loro"
    assert _run_ikb("export", "--format", "jsonl", "-o", str(out_jsonl), kb=kb).returncode == 0
    assert _run_ikb("export", "--format", "dsl", "-o", str(out_dsl), kb=kb).returncode == 0
    assert _run_ikb("export", "--format", "loro", "-o", str(out_loro), kb=kb).returncode == 0
    assert _run_ikb("export", "--format", "loro", "--shallow", "-o", str(out_shallow), kb=kb).returncode == 0

    kb_jsonl = tmp_path / "imp_jsonl.loro"
    assert _run_ikb("init", kb=kb_jsonl).returncode == 0
    assert _run_ikb("import", str(out_jsonl), kb=kb_jsonl).returncode == 0
    assert service.open_store(kb_jsonl).get_record("c:eve") is not None

    kb_dsl = tmp_path / "imp_dsl.loro"
    assert _run_ikb("init", kb=kb_dsl).returncode == 0
    assert _run_ikb("import", str(out_dsl), kb=kb_dsl).returncode == 0
    assert service.open_store(kb_dsl).get_record("c:eve") is not None

    # Binary .loro import is blocked without author trust mode (exit code 2 E1_TRUST_VIOLATION)
    p_untrusted_loro = _run_ikb("import", str(out_loro), "--json", kb=kb_loro_peer)
    assert p_untrusted_loro.returncode == 2
    untrusted_err = _json_out(p_untrusted_loro)
    assert untrusted_err["ok"] is False
    assert any(d["rule_id"] == "E1_TRUST_VIOLATION" for d in untrusted_err["new_errors"])

    # With IKB_TRUST_MODE=author, peer .loro import succeeds
    assert (
        _run_ikb("import", str(out_loro), kb=kb_loro_peer, env={"IKB_TRUST_MODE": "author"}).returncode == 0
    )
    assert service.open_store(kb_loro_peer).get_record("c:eve") is not None

    # Shallow snapshot import is rejected (archival only) even in author trust mode
    p_shallow_imp = _run_ikb(
        "import", str(out_shallow), "--json", kb=kb_loro_peer, env={"IKB_TRUST_MODE": "author"}
    )
    assert p_shallow_imp.returncode == 1


@pytest.mark.asyncio
async def test_mcp_server_tools_and_restricted_trust(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    kb = tmp_path / "mcp.loro"
    service.init_kb(kb, pack="fiction")

    # Even if IKB_TRUST_MODE=author is set in env, MCP MUST enforce restricted agent CommitContext!
    monkeypatch.setenv("IKB_TRUST_MODE", "author")

    srv = create_mcp_server(kb, profile="full")
    async with Client(srv) as client:
        tools = await client.list_tools()
        tool_names = {t.name for t in tools}
        expected = {
            "ikb_node",
            "ikb_edge",
            "ikb_belief",
            "ikb_delivery",
            "ikb_reader",
            "ikb_signal",
            "ikb_retract",
            "ikb_supersede",
            "ikb_apply",
            "ikb_check",
            "ikb_pov",
            "ikb_find",
            "ikb_clusters",
            "ikb_expand",
            "ikb_slice",
            "ikb_ach",
            "ikb_branch",
            "ikb_diff",
            "ikb_merge",
            "ikb_mermaid",
        }
        assert expected <= tool_names

        # Valid node write succeeds
        res_ok = await client.call_tool(
            "ikb_node", {"node_id": "c:alice", "kind": "Char", "updates": {"name": "Alice"}}
        )
        data_ok = json.loads(res_ok.content[0].text)
        assert data_ok["ok"] is True

        # author_stated provenance MUST be rejected by MCP's restricted CommitContext
        res_trust = await client.call_tool(
            "ikb_node",
            {
                "node_id": "c:bob",
                "kind": "Char",
                "updates": {"name": "Bob", "provenance": "author_stated"},
            },
        )
        data_trust = json.loads(res_trust.content[0].text)
        assert data_trust["ok"] is False
        assert any(d["rule_id"] == "E1_TRUST_VIOLATION" for d in data_trust["new_errors"])

        # formal_spec write via ikb_apply SetFormalSpecOp MUST be rejected by MCP's restricted CommitContext
        await client.call_tool(
            "ikb_node",
            {
                "node_id": "k:r1",
                "kind": "Constraint",
                "updates": {"name": "Rule 1", "statement": "No flying"},
            },
        )
        formal_batch = json.dumps(
            {
                "ops": [
                    {
                        "op": "set_formal_spec",
                        "target_id": "k:r1",
                        "formal_spec": {
                            "template_id": "t1",
                            "template_version": "1",
                            "slot_bindings": {},
                            "confirmed_dep_hashes": {},
                            "confirmed_rule_sha256": "deadbeef",
                            "plain_english_gloss": "No flying",
                            "state": "proposed",
                            "proposed_by": "llm_extractor",
                        },
                    }
                ]
            }
        )
        res_formal = await client.call_tool("ikb_apply", {"payload": formal_batch})
        data_formal = json.loads(res_formal.content[0].text)
        assert data_formal["ok"] is False
        assert any(d["rule_id"] == "E1_TRUST_VIOLATION" for d in data_formal["new_errors"])

        # Read tool works
        res_chk = await client.call_tool("ikb_check", {})
        assert json.loads(res_chk.content[0].text)["ok"] is True


def test_service_id_hijack_cas_dry_run_and_pinned_epistemic_diff(tmp_path: Path) -> None:
    kb = tmp_path / "safety.loro"
    service.init_kb(kb, pack="fiction")
    store = service.open_store(kb)
    service.upsert_node(store, "c:alice", kind="Char", updates={"name": "Alice"})
    service.upsert_node(store, "f:clue", kind="Fact", updates={"text": "Clue 1"})

    # 1. Block id hijack in upsert_node
    with pytest.raises(ValueError, match="Cannot change node id"):
        service.upsert_node(store, "c:alice", updates={"id": "c:bob", "name": "Hijacked"})
    assert store.get_record("c:bob") is None

    # 2. CAS on upsert_node and supersede_record (stale expected_frontier -> FRONTIER_CONFLICT)
    stale_frontier = store.head_frontier("main")
    service.upsert_node(store, "c:alice", updates={"social_role": "Updated"})
    stale_ctx = service.build_commit_context("main", expected_frontier=stale_frontier)

    with pytest.raises(service.IcebergValidationError) as exc_upsert:
        service.upsert_node(store, "c:alice", updates={"social_role": "Clobber"}, commit_ctx=stale_ctx)
    assert exc_upsert.value.payload["conflict"] is True
    assert any(d["rule_id"] == "FRONTIER_CONFLICT" for d in exc_upsert.value.payload["new_errors"])

    with pytest.raises(service.IcebergValidationError) as exc_sup:
        service.supersede_record(store, "f:clue", updates={"text": "Clobber"}, commit_ctx=stale_ctx)
    assert exc_sup.value.payload["conflict"] is True
    assert any(d["rule_id"] == "FRONTIER_CONFLICT" for d in exc_sup.value.payload["new_errors"])

    # 2b. Implicit CAS when commit_ctx has expected_frontier=None: concurrent write between read and commit conflicts
    orig_raw_maps = store.raw_maps

    def racing_raw_maps(branch_id="main", *, as_of_frontier=None):
        maps = orig_raw_maps(branch_id, as_of_frontier=as_of_frontier)
        # Simulate another writer committing right after we read at `head`
        from iceberg._store_format import NODE_ADAPTER

        store.commit(
            WriteOpBatch(ops=(UpsertNodeOp(node=NODE_ADAPTER.validate_python(
                {"id": "c:racer", "kind": "Char", "name": "Racer"}
            )),)),
            service.build_commit_context(branch_id),
        )
        return maps

    store.raw_maps = racing_raw_maps  # type: ignore[method-assign]
    try:
        with pytest.raises(service.IcebergValidationError) as exc_race:
            service.upsert_node(store, "c:alice", updates={"social_role": "Raced"})
        assert exc_race.value.payload["conflict"] is True
        assert any(d["rule_id"] == "FRONTIER_CONFLICT" for d in exc_race.value.payload["new_errors"])
    finally:
        store.raw_maps = orig_raw_maps  # type: ignore[method-assign]

    # 3. Unified dry-run in apply_batch honors CAS and does not persist
    batch_json = json.dumps({"ops": [{"op": "upsert_node", "node": {"id": "c:dry", "kind": "Char", "name": "Dry"}}]})
    with pytest.raises(service.IcebergValidationError) as exc_dry:
        service.apply_batch(store, batch_json, dry_run=True, commit_ctx=stale_ctx)
    assert exc_dry.value.payload["conflict"] is True
    assert any(d["rule_id"] == "FRONTIER_CONFLICT" for d in exc_dry.value.payload["new_errors"])

    ok_dry = service.apply_batch(store, batch_json, dry_run=True)
    assert ok_dry["ok"] is True and ok_dry["dry_run"] is True
    assert store.get_record("c:dry") is None

    # 4. Pinned epistemic diff passes key_a.frontier / key_b.frontier to store.snapshot
    service.create_kb_branch(store, "alt", from_branch="main")
    service.assert_belief(store, "c:alice", "suspects", "f:clue", acquisition="inferred", branch="alt")
    seen_frontiers: list[str | None] = []
    orig_snapshot = store.snapshot

    def spy_snapshot(q=None):
        if q is not None:
            seen_frontiers.append(q.as_of_frontier)
        return orig_snapshot(q)

    store.snapshot = spy_snapshot  # type: ignore[method-assign]
    diff = service.diff_branches(store, "main", "alt", epistemic=True)
    assert len(diff["epistemic_diff"]) == 1
    assert None not in seen_frontiers
    assert diff["frontier_a"] in seen_frontiers and diff["frontier_b"] in seen_frontiers
