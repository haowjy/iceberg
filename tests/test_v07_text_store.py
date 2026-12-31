"""Line-DSL files, `@allow`, and the stores that need no `loro`."""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
from pathlib import Path

import iceberg_core
import pytest

from iceberg import DSLParseError, TextKBStore, parse_dsl, service
from iceberg.dsl import parse_dsl_files
from iceberg.store import UnknownBranchError, parse_text_files
from iceberg.validator import apply_allows, validate_raw_maps

FIXTURES = json.loads((Path(__file__).parent / "fixtures" / "v06_validator_parity_fixtures.json").read_text())
STORY = """\
:: c:ann [Char committed] {"name":"Ann"}
:: f:poison [Fact committed] {"text":"The wine is poisoned"}
believes(c:ann, f:poison, knows_true) ^b1 [committed] {"acquisition":"initial"}
"""


@pytest.mark.parametrize("case", FIXTURES["dsl"], ids=lambda c: c["name"])
def test_golden_dsl_case(case) -> None:
    parsed = parse_dsl_files(case["files"])
    assert {name: m for name, m in parsed.maps.items() if m} == case["maps"]
    assert {rid: [at.file, at.line] for rid, at in parsed.locations.items()} == case["locations"]
    assert [s.model_dump(mode="json") for s in parsed.stamps] == case["stamps"]
    assert [a.model_dump(mode="json") for a in parsed.allows] == case["allows"]
    assert [[e.file, e.line, e.code] for e in parsed.errors] == case["errors"]


@pytest.mark.parametrize("case", FIXTURES["allows"], ids=lambda c: c["name"])
def test_golden_allow_case(case) -> None:
    parsed = parse_dsl_files(case["files"])
    assert not parsed.errors
    result = apply_allows(validate_raw_maps(parsed.maps).diagnostics, parsed.maps, parsed.allows)
    assert [[d.code, d.severity, d.subject_id] for d in result.active] == case["active"]
    assert [[s.diagnostic.code, s.diagnostic.subject_id, s.allow.line] for s in result.suppressed] == case["suppressed"]


def test_a_duplicate_id_names_both_places() -> None:
    line = ':: c:ann [Char committed] {"name":"Ann"}'
    (error,) = parse_dsl_files([("a.ikb", line), ("b.md", f"# Notes\n```ikb\n{line}\n```\n")]).errors
    assert error.rule_id == "E4_KIND_IMMUTABILITY"
    assert "a.ikb:1" in error.message and "b.md:3" in error.message


def test_non_utf8_filename_is_a_located_error() -> None:
    parsed, errors = parse_text_files([("a\udcff.ikb", b"bad"), ("ok.ikb", STORY.encode())])
    assert "c:ann" in parsed.locations
    assert len(errors) == 1 and "UTF-8 file name" in errors[0].message


def test_hashes_are_short_sha256_of_canonical_content() -> None:
    def short(text: str) -> str:
        return hashlib.sha256(text.encode()).hexdigest()[:8]

    maps = {"nodes": {"f:b": '{"text":"é","id":"f:b"}', "f:a": '{"id":"f:a"}'}, "edges": {"^e": '{"id":"^e"}'}}
    want = short('[{"id":"f:b","text":"é"},{"id":"^e"},{"id":"f:a"}]')
    assert iceberg_core.allow_hash(maps, "f:b", ["f:a", "^e"]) == want
    assert iceberg_core.allow_hash(maps, "f:b", ["f:gone"]) is None
    assert iceberg_core.normalize_paragraph_hash("  One<!-- p1 -->\n two\tcafe\u0301 ") == short("One two café")


def test_a_store_takes_no_directives_from_text() -> None:
    with pytest.raises(DSLParseError, match="Line 2: a directive"):
        parse_dsl("# x\n@reviewed-at paragraphs=[p1:0a1b2c3d]")


@pytest.fixture
def folder(tmp_path) -> Path:
    (tmp_path / "world.ikb").write_text(STORY)
    (tmp_path / "notes").mkdir()
    (tmp_path / "notes" / "bo.md").write_text('# Bo\n\n```ikb\n:: c:bo [Char committed] {"name":"Bo"}\n```\n')
    (tmp_path / ".hidden").mkdir()
    (tmp_path / ".hidden" / "old.ikb").write_text(':: c:old [Char committed] {"name":"Old"}')
    return tmp_path


def test_a_folder_of_text_reads_like_a_store(folder) -> None:
    store = service.open_reader(folder)
    assert isinstance(store, TextKBStore) and store.parse_errors == ()
    assert store.snapshot().nodes.keys() == {"c:ann", "c:bo", "f:poison"}
    at = store.locations["c:bo"]
    assert (at.file, at.line) == ("notes/bo.md", 4)
    assert service.check_kb(store)["ok"]
    head = store.head_frontier()
    assert store.raw_maps(as_of_frontier=head) == store.raw_maps()
    with pytest.raises(ValueError, match="Unknown frontier"):
        store.raw_maps(as_of_frontier="1:2")
    with pytest.raises(UnknownBranchError):
        store.head_frontier("draft")
    # Layout is not content.
    (folder / "world.ikb").write_text("# People\n\n" + STORY)
    assert TextKBStore(folder).head_frontier() == head
    (folder / "world.ikb").write_text(STORY.replace("Ann", "Anne"))
    assert TextKBStore(folder).head_frontier() != head


def test_a_record_the_models_refuse_is_a_located_error(folder) -> None:
    (folder / "bad.ikb").write_text('\n:: c:cy [Char committed] {"name":"Cy","lifecycle":"sleepy"}\n')
    (folder / "latin.ikb").write_bytes(b"# ok\n# caf\xe9\n")
    store = TextKBStore(folder)
    assert [(e.file, e.line, e.code) for e in store.parse_errors] == [
        ("bad.ikb", 2, "record-invalid"), ("latin.ikb", 2, "record-invalid"),
    ]
    assert "c:cy" not in store.snapshot().nodes and "c:cy" not in store.locations


def test_reading_text_needs_no_loro(folder) -> None:
    (folder / "old.loro").write_bytes(b"")
    script = f"""
import sys
sys.modules["loro"] = None
import iceberg, iceberg.cli
from iceberg import MapStore, ProjectionKey, TextKBStore, project_snapshot, service, what_knows
text = TextKBStore({str(folder)!r})
for store in (text, MapStore(text.raw_maps())):
    key = ProjectionKey(branch_id="main", frontier=store.head_frontier(), projection_mode="pov", pov_char_id="c:ann")
    assert "f:poison" in project_snapshot(store, key).nodes
    assert "^b1" in what_knows(store, "c:ann").to_dsl()
try:
    import iceberg.store_loro
except ImportError as exc:
    assert "meridian-iceberg[loro]" in str(exc)
else:
    raise AssertionError("the store loaded")
try:
    service.open_reader({str(folder / "old.loro")!r})
except service.IcebergServiceError as exc:
    assert "meridian-iceberg[loro]" in exc.advice
else:
    raise AssertionError("the store opened")
iceberg.cli.main(["--help"])
"""
    done = subprocess.run([sys.executable, "-c", script], capture_output=True, text=True)
    assert done.returncode == 0, done.stderr
    assert "usage:" in done.stdout
