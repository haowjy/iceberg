"""Migrate projects written by the released v0.5 and v0.6 stores, not by this one."""

import json
import shutil
import subprocess
import sys
from pathlib import Path

import loro
import pytest

from iceberg.errors import IcebergServiceError
from iceberg.formal.runner import is_formal_spec_stale
from iceberg.migrate_loro import migrate_loro
from iceberg.ops import UpsertNodeOp, WriteOpBatch
from iceberg.schema import CommitContext, Fact, QueryContext
from iceberg.store import MAP_NAMES, LoroKBStore

FIXTURE = Path(__file__).parent / "fixtures" / "v05_migration"


def _cli(*args):
    return subprocess.run(
        [sys.executable, "-m", "iceberg.cli", *map(str, args)],
        capture_output=True, text=True, check=False,
    )


def _read_bytes(root):
    return {p.relative_to(root): p.read_bytes() for p in root.rglob("*") if p.is_file()}


def _doc(data):
    doc = loro.LoroDoc()
    doc.import_(data)
    return doc


def test_migration_preserves_all_branches_maps_and_lineage(tmp_path):
    source = tmp_path / "source"
    shutil.copytree(FIXTURE, source)
    before = _read_bytes(source)
    out = tmp_path / "copy.loro"
    result = _cli("migrate", "--from-v05", source / "main.loro", out)
    assert result.returncode == 0, result.stderr
    assert "legacy-waiver:\nerror: " in result.stdout and "f:missing" in result.stdout
    assert _read_bytes(source) == before

    with LoroKBStore(out) as store:
        registry = {row["branch_id"]: row for row in store.list_branches()}
        assert set(registry) == {"main", "early", "later", "legacy-waiver", "nested"}
        assert registry["later"]["status"] == "merged"
        assert registry["nested"]["parent_branch"] == "later"
        for branch in registry:
            old_path = Path("main.loro" if branch == "main" else f"branches/{branch}.loro")
            old = _doc(before[old_path])
            updated = _doc(store.export_loro_bytes(branch))
            meta = old.get_map("meta").get_value()
            assert updated.get_map("meta").get_value() == {
                **meta, "schema_version": "0.7.0", "v05_default_commitment": "promised",
            }
            assert old.get_map("branches").get_value() == updated.get_map("branches").get_value()
            for name, new in store.raw_maps(branch).items():
                old_map = old.get_map(name).get_value()
                assert old_map.keys() == new.keys()
                for rid, raw in old_map.items():
                    original, migrated = json.loads(raw), json.loads(new[rid])
                    if original.get("kind") in ("Fact", "Thread"):
                        original["visibility"] = "secret" if original.pop("secret") else "local"
                    assert original == {k: migrated[k] for k in original}
                    assert migrated["content_rating"] == "general"
                    assert migrated["scaffolding"] is False
                    assert migrated["disposition_reason"] == ""

        snapshot = store.snapshot()
        assert all(store.raw_maps()[name] for name in MAP_NAMES)
        assert snapshot.nodes["t:clue"].commitment == "promised"
        assert snapshot.nodes["t:parked"].commitment == "ambient"
        assert snapshot.nodes["f:new"].mutability == "evolving"
        assert snapshot.nodes["e:clue"].staging_mode == "diegetic"
        assert snapshot.nodes["e:clue"].mentions == ()
        assert set(snapshot.nodes).isdisjoint({"f:old", "f:rejected"})
        all_nodes = store.snapshot(QueryContext(include_rejected=True, include_superseded=True)).nodes
        assert all_nodes["f:rejected"].canon_status == "rejected"
        assert all_nodes["f:new"].supersedes == all_nodes["f:old"].id
        law = snapshot.nodes["k:door"]
        assert law.formal_spec.state == "active" and not is_formal_spec_stale(law, snapshot)
        confirmed = store.snapshot(QueryContext(as_of_frontier=law.formal_spec.confirmed_at_frontier))
        assert confirmed.nodes["k:door"].formal_spec is None
        assert confirmed.nodes["t:clue"].commitment == "promised"

        base = registry["early"]["fork_frontiers"]
        before_main = _doc(before[Path("main.loro")]).get_map("meta").get_value()
        prior = json.loads(before_main["merged_from_frontiers"])
        prior_later = prior["later"]
        assert store.raw_maps(as_of_frontier=base) == store.raw_maps("early", as_of_frontier=base)
        assert store.snapshot(QueryContext(as_of_frontier=base)).nodes["f:main"].text == "Main's original reading"

    with LoroKBStore(out) as store:
        assert store.snapshot(QueryContext(as_of_frontier=base)).nodes["t:clue"].commitment == "promised"
        assert json.loads(store.raw_maps("later", as_of_frontier=prior_later)["nodes"]["f:main"])["text"] == (
            "Later's first reading"
        )
        merge = store.merge_branch("early")
        assert merge.ok and merge.base_frontier == base, merge
        assert store.snapshot().nodes["f:other"].text == "Branch's new reading"
        assert store.snapshot().nodes["f:main"].text == "Later's first reading"
        merge = store.merge_branch("later")
        assert merge.ok and merge.base_frontier == prior_later, merge
        assert store.snapshot().nodes["f:main"].text == "Later's second reading"
        assert "f:nested" in store.snapshot().nodes

        assert store.create_branch("new-branch", at_frontier=base) == base
        assert store.snapshot(QueryContext(branch_id="new-branch")).nodes["t:clue"].commitment == "promised"
        result = store.commit(
            WriteOpBatch(ops=(UpsertNodeOp(node=Fact(id="f:fork", text="An alternate reading")),)),
            CommitContext(branch_id="new-branch"),
        )
        assert result.ok

    with LoroKBStore(out) as store:
        assert store.snapshot(QueryContext(branch_id="new-branch", as_of_frontier=base)).nodes[
            "f:fork"
        ].text == "An unedited reading"
        merge = store.merge_branch("new-branch")
        assert merge.ok and merge.base_frontier == base, merge
        assert store.snapshot().nodes["f:fork"].text == "An alternate reading"
        assert store.snapshot().nodes["f:main"].text == "Later's second reading"


def test_ambient_override_and_v05_open_hint(tmp_path):
    source = tmp_path / "source"
    shutil.copytree(FIXTURE, source)
    old = source / "main.loro"
    result = _cli("check", "--kb", old)
    assert result.returncode != 0 and "iceberg migrate --from-v05 OLD.loro NEW.loro" in result.stderr
    out = tmp_path / "main.loro"
    result = _cli("migrate", "--from-v05", old, out, "--default-commitment", "ambient", "--json")
    assert result.returncode == 0, result.stderr
    report = json.loads(result.stdout)
    assert report["ok"] is True
    assert report["validation"]["main"]["abi_version"] == 5
    assert any(d["severity"] == "error" for d in report["validation"]["legacy-waiver"]["diagnostics"])
    with LoroKBStore(out) as store:
        base = next(b["fork_frontiers"] for b in store.list_branches() if b["branch_id"] == "early")
        for query in (QueryContext(), QueryContext(as_of_frontier=base), QueryContext(branch_id="early")):
            assert store.snapshot(query).nodes["t:clue"].commitment == "ambient"
        assert store.merge_branch("early", dry_run=True).ok
        head = store.head_frontier()
        with pytest.raises(ValueError, match="iceberg migrate --from-v05"):
            store.import_loro_bytes("main", old.read_bytes())
        assert store.head_frontier() == head


def test_failure_leaves_destination_empty(tmp_path):
    source = tmp_path / "source"
    shutil.copytree(FIXTURE, source)
    missing = source / "branches" / "nested.loro"
    missing.unlink()
    output = tmp_path / "output"
    output.mkdir()
    out = output / "main.loro"
    with pytest.raises(IcebergServiceError, match="nested.loro") as exc_info:
        migrate_loro(source / "main.loro", out, version="0.5.0")
    assert exc_info.value.advice and "nested.loro" in exc_info.value.advice
    assert list(output.iterdir()) == []

    cli_fail = _cli("migrate", "--from-v05", source / "main.loro", out, "--json")
    assert cli_fail.returncode == 1
    payload = json.loads(cli_fail.stdout)
    assert payload["ok"] is False
    assert payload["advice"] and "nested.loro" in payload["error"]
    assert "FileNotFoundError" not in payload["error"]
    assert list(output.iterdir()) == []

    out.write_bytes(b"existing")
    with pytest.raises(FileExistsError, match="fresh destination"):
        migrate_loro(FIXTURE / "main.loro", out, version="0.5.0")
    assert _read_bytes(output) == {Path("main.loro"): b"existing"}


def test_nested_branch_merges_after_its_parent(tmp_path):
    out = tmp_path / "new.loro"
    migrate_loro(FIXTURE / "main.loro", out, version="0.5.0")
    with LoroKBStore(out) as store:
        for branch in ("later", "nested"):
            assert store.merge_branch(branch).ok
        nodes = store.snapshot().nodes
        assert nodes["f:main"].text == "Later's second reading" and "f:nested" in nodes


def test_source_may_have_any_name_but_the_destination_may_not(tmp_path):
    source = tmp_path / "story.kb"
    shutil.copy(FIXTURE / "main.loro", source)
    shutil.copytree(FIXTURE / "branches", tmp_path / "story.branches")
    refused = _cli("migrate", "--from-v05", source, tmp_path / "new.kb", "--json")
    assert refused.returncode == 1 and json.loads(refused.stdout)["advice"] == f"Use {tmp_path / 'new.loro'}"
    assert not list(tmp_path.glob("new*"))
    assert _cli("migrate", "--from-v05", source, tmp_path / "new.loro").returncode == 0
    assert "f:nested" in LoroKBStore(tmp_path / "new.loro").snapshot(QueryContext(branch_id="nested")).nodes


def test_an_exemption_that_no_longer_counts_leaves_the_rule_unconfirmed(tmp_path, monkeypatch):
    """v0.5 let anyone excuse someone from a contract, and its hash covered that. The copy keeps the hash."""
    from iceberg.formal import asp_compiler, runner

    doc = _doc((FIXTURE / "main.loro").read_bytes())
    nodes, edges = doc.get_map("nodes"), doc.get_map("edges")
    law = json.loads(nodes.get_value()["k:door"]) | {"layer": "contract", "rigor": "hard"}
    exempt = json.loads(edges.get_value()["^door"]) | {
        "id": "^excused", "rel": "bound_by", "src": "c:ada", "dst": "k:door", "props": {"exempt": True},
    }
    assert exempt["provenance"] == "model_inferred"
    edges.insert("^excused", json.dumps(exempt))

    def migrated(name):
        nodes.insert("k:door", json.dumps(law))
        doc.commit()
        source = tmp_path / f"{name}.kb"
        source.write_bytes(doc.export(loro.ExportMode.Snapshot()))
        shutil.copytree(FIXTURE / "branches", tmp_path / f"{name}.branches")
        migrate_loro(source, tmp_path / f"{name}-new.loro", version="0.5.0")
        return LoroKBStore(tmp_path / f"{name}-new.loro").snapshot()

    snapshot = migrated("draft")
    with monkeypatch.context() as v05:
        v05.setattr(asp_compiler, "exemptions", lambda c, snap: [snap.edges["^excused"]])
        spec = law["formal_spec"]
        confirmed = runner.build_confirmed_formal_spec(
            snapshot.nodes["k:door"], snapshot, spec["template_id"], spec["slot_bindings"]
        )
    law["formal_spec"] = spec | confirmed.model_dump(
        mode="json", include={"confirmed_dep_hashes", "confirmed_rule_sha256"}
    )
    snapshot = migrated("confirmed")
    with monkeypatch.context() as v05:
        v05.setattr(asp_compiler, "exemptions", lambda c, snap: [snap.edges["^excused"]])
        assert not is_formal_spec_stale(snapshot.nodes["k:door"], snapshot)
    assert is_formal_spec_stale(snapshot.nodes["k:door"], snapshot)


def test_v06_secrets_stay_secret_and_the_rest_become_local(tmp_path):
    shutil.copytree(FIXTURE.with_name("v06_migration"), tmp_path / "source")
    source, out = tmp_path / "source" / "main.loro", tmp_path / "new.loro"
    opened = _cli("check", "--kb", source)
    assert opened.returncode != 0 and "iceberg migrate --from-v06 OLD.loro NEW.loro" in opened.stderr
    wrong = _cli("migrate", "--from-v05", source, out, "--json")
    assert wrong.returncode == 1 and json.loads(wrong.stdout)["advice"] == "Use --from-v06 for it"
    done = _cli("migrate", "--from-v06", source, out)
    assert done.returncode == 0, done.stderr

    with LoroKBStore(out) as store:
        fork = next(b["fork_frontiers"] for b in store.list_branches() if b["branch_id"] == "draft")
        # The fork is still in the v0.6 encoding, so it is converted as it is read.
        for query in (QueryContext(), QueryContext(branch_id="draft"), QueryContext(as_of_frontier=fork)):
            nodes = store.snapshot(query).nodes
            assert {i: n.visibility for i, n in nodes.items() if i != "c:ada"} == {
                "f:open": "local", "f:secret": "secret", "t:open": "local", "t:secret": "secret"}
        assert nodes["f:open"].text == "The bridge is out"
        merge = store.merge_branch("draft")
        assert merge.ok and merge.base_frontier == fork, merge
        nodes = store.snapshot().nodes
        assert (nodes["f:open"].text, nodes["f:secret"].text) == ("The bridge is mended", "Ada burned the ropes")
