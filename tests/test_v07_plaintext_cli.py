"""The `ikb` command on a plain-text project."""

from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

import pytest
from fastmcp import Client

from iceberg import cli, service
from iceberg.drift import paragraphs
from iceberg.mcp_server import create_mcp_server
from iceberg.ops import SetFormalSpecOp, UpsertNodeOp, WriteOpBatch
from iceberg.schema import CommitContext, Constraint, FormalRuleSpec
from iceberg.spans import agency_hash
from iceberg.store import LoroKBStore, TextKBStore, deserialize_record

WORLD = """\
# People
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: f:poison [Fact committed] {"text":"Bo poisoned the wine","visibility":"secret"}
:: f:fear [Fact committed] {"text":"The guests fear the wine","visibility":"common"}
f:fear -depends_on-> f:poison ^rests [committed] {}
delivery(c:ann, private_speech) ^told [committed] {"fact_id":"f:poison","speech":"Do not drink.","summary":"A warning"}
believes(c:ann, f:poison, knows_true) ^knows [committed] {"acquisition":"told_by","delivery_id":"^told"}
"""
HALL = """\
# The hall

```ikb
:: p:hall [Place committed] {"name":"Hall"}
c:ann -located_at-> p:hall ^at [committed] {}
```
"""
CHAPTER = "# One\n\nBo raised the cup.\n\nAnn saw the cook flinch.\n"
TOAST = (
    ':: e:toast [Event committed] {"summary":"A toast","t_page":1,"actors":["c:bo"],'
    '"spans":[{"doc_id":"story/ch01.md","quote":"Bo raised the cup.","start":7,"end":25}]}\n'
)


@pytest.fixture
def project(tmp_path, monkeypatch) -> Path:
    (tmp_path / "iceberg.toml").write_text("")
    for name, text in {
        "world.ikb": WORLD, "kb/hall.md": HALL, "story/ch01.md": CHAPTER, "story/ch01.md.ikb": TOAST,
    }.items():
        (tmp_path / name).parent.mkdir(exist_ok=True)
        (tmp_path / name).write_text(text)
    monkeypatch.chdir(tmp_path)
    for name in ("IKB_PATH", "IKB_TRUST_MODE", "GIT_DIR"):
        monkeypatch.delenv(name, raising=False)
    return tmp_path


@pytest.fixture
def ikb(capsys):
    def run(*args: str) -> tuple[int, str]:
        with pytest.raises(SystemExit) as stop:
            cli.main(args)
        out = capsys.readouterr()
        return stop.value.code, out.out + out.err

    return run


def _git(root: Path, *args: str) -> None:
    identity = ("-c", "user.name=a", "-c", "user.email=a@example.org", "-c", "commit.gpgsign=false")
    subprocess.run(["git", *identity, *args], cwd=root, check=True, capture_output=True)


@pytest.fixture
def committed(project) -> Path:
    _git(project, "init", "-q")
    _git(project, "add", ".")
    _git(project, "commit", "-qm", "one")
    return project


def _edit(path: Path, old: str, new: str) -> None:
    text = path.read_text()
    assert old in text
    path.write_text(text.replace(old, new))


def test_a_text_project_needs_no_loro(project) -> None:
    script = """
import sys
sys.modules["loro"] = None
from iceberg.cli import main
for args in (
    ["--help"], ["check"], ["check", "story/ch01.md"], ["stamp", "story/ch01.md"], ["warnings"], ["fmt"],
    ["pov", "c:ann", "--format", "md"], ["slice", "what_knows", "c:ann"], ["find", "wine"], ["recall", "e:toast"],
    ["clusters"], ["expand", "place:p:hall"], ["mermaid"], ["ach", "--hypotheses", "f:poison"], ["verify-spans"],
    ["verify-agency"],
):
    try:
        main(args)
    except SystemExit as stop:
        assert not stop.code, args
from iceberg.mcp_server import create_mcp_server
create_mcp_server(profile="pov-read", lock_mode="pov", lock_pov="c:ann")
"""
    done = subprocess.run([sys.executable, "-c", script], capture_output=True, text=True)
    assert done.returncode == 0, done.stderr
    assert "# What Ann may know" in done.stdout


def test_finding_the_project(project, ikb, monkeypatch, tmp_path) -> None:
    monkeypatch.chdir(project / "story")
    assert ikb("check", "ch01.md")[0] == 0
    # A folder with a config of its own is another project.
    (project / "other").mkdir()
    (project / "other" / "iceberg.toml").write_text('pack = "core"\nexclude = ["old", "*.draft.ikb"]\n')
    for name in ("world.ikb", "old/world.ikb", "a.draft.ikb"):
        (project / "other" / name).parent.mkdir(exist_ok=True)
        (project / "other" / name).write_text(WORLD)
    assert ikb("check")[0] == 0
    result = json.loads(ikb("check", "--root", str(project / "other"), "--json")[1])
    assert (result["pack"], result["files"], result["records"]) == ("core", 1, 7)
    (project / "other" / "iceberg.toml").write_text('pak = "core"\n')
    code, out = ikb("check", "--root", str(project / "other"))
    assert code == 1 and "pak" in out
    monkeypatch.setattr("iceberg.project.is_root", lambda _: False)
    code, out = ikb("check")
    assert code == 1 and "add an iceberg.toml at the project root, or pass --root DIR" in out


def test_an_old_default_store_is_not_read_as_an_empty_project(tmp_path, monkeypatch, ikb) -> None:
    monkeypatch.chdir(tmp_path)
    (tmp_path / "iceberg.toml").write_text("")
    assert ikb("--kb", ".iceberg/main.loro", "init")[0] == 0
    code, out = ikb("check")
    assert code == 1 and "--kb" in out and "main.loro" in out


def test_diagnostics_name_file_and_line(project, ikb) -> None:
    (project / "kb" / "more.ikb").write_text(
        'nonsense\n:: c:ann [Char committed] {"name":"Annie"}\nc:bo -holds-> o:cup ^cup [committed] {}\n'
    )
    code, out = ikb("check")
    lines = out.splitlines()
    assert code == 2
    assert lines[0].startswith("kb/more.ikb:1: error [record-invalid]: ") and " — " in lines[0]
    assert lines[1].startswith("kb/more.ikb:2: error [id-in-two-maps]: ") and "world.ikb:2" in lines[1]
    assert lines[2].startswith("kb/more.ikb:3: error [ref-missing]: ")
    rows = json.loads(ikb("check", "--json")[1])["diagnostics"]
    assert [(r["file"], r["line"], r["code"]) for r in rows[:2]] == [
        ("kb/more.ikb", 1, "record-invalid"), ("kb/more.ikb", 2, "id-in-two-maps"),
    ]
    assert "- `kb/more.ikb:3` **ref-missing**" in ikb("check", "--format", "md")[1]
    # A dropped line may be the one that hides something.
    code, out = ikb("pov", "c:ann")
    assert code == 2 and "kb/more.ikb:1" in out and "poisoned" not in out
    with pytest.raises(service.IcebergValidationError):
        create_mcp_server(profile="pov-read", lock_mode="pov", lock_pov="c:ann")


# --- git -------------------------------------------------------------------
def test_disk_and_git_skip_links_and_excluded_subtrees(project, ikb, monkeypatch) -> None:
    (project / "iceberg.toml").write_text('exclude = ["*/drafts/"]')
    drafts = project / "kb" / "drafts"
    drafts.mkdir()
    (drafts / "bad.ikb").write_text("broken")
    (project / "alias.ikb").symlink_to("world.ikb")
    _git(project, "init", "-q")
    _git(project, "add", ".")
    _git(project, "commit", "-qm", "one")
    monkeypatch.setenv("GIT_COMMON_DIR", "other")
    code, text = ikb("check", "--json", "--base", "HEAD")
    assert code == 0, text
    assert json.loads(text)["base"]["unread_lines"] == 0


def test_ripple_and_trust_against_head(committed, ikb) -> None:
    assert ikb("check")[0] == 0
    _edit(committed / "world.ikb", 'Bo poisoned the wine","visibility":"secret"', 'The cook did it","visibility":"local"')
    before = subprocess.run(["git", "status", "--porcelain"], cwd=committed, capture_output=True, text=True).stdout
    code, out = ikb("check")
    assert code == 2
    assert re.search(r"^world\.ikb:4: error \[visibility-lowered\]", out, re.M)
    assert re.search(r"^world\.ikb:5: warning \[stale-dependent\]", out, re.M)
    assert re.search(r"^world\.ikb:8: warning \[stale-belief\]", out, re.M)
    code, out = ikb("check", "--as", "author")
    assert code == 0 and "stale-belief" in out and "visibility-lowered" not in out
    assert "## Ripple" in ikb("check", "--as", "author", "--format", "md")[1]
    assert subprocess.run(["git", "status", "--porcelain"], cwd=committed, capture_output=True, text=True).stdout == before
    code, out = ikb("check", "--no-base")
    assert code == 0 and "stale" not in out and "no base revision: ripple and trust-delta checks skipped" in out
    _git(committed, "commit", "-qam", "two")
    assert "stale" not in ikb("check")[1]
    assert "stale-belief" in ikb("check", "--base", "HEAD~1", "--as", "author")[1]
    assert ikb("check", "--base", "nowhere")[0] == 1


def test_no_base_without_a_commit(project, ikb) -> None:
    _git(project, "init", "-q")
    code, out = ikb("check")
    assert code == 0 and "no base revision: ripple and trust-delta checks skipped" in out


def test_a_project_below_the_top_of_the_repo(project, ikb) -> None:
    (project.parent / "repo").mkdir()
    root = project.parent / "repo" / "novel é"
    subprocess.run(["cp", "-r", str(project), str(root)], check=True)
    _git(root.parent, "init", "-q")
    _git(root.parent, "add", ".")
    _git(root.parent, "commit", "-qm", "one")
    _edit(root / "story" / "ch01.md.ikb", "c:bo", "c:ann")
    result = json.loads(ikb("check", "--root", str(root), "--json")[1])
    assert result["base"]["ref"] == "HEAD" and result["ok"]
    (root / "story" / "ch01.md.ikb").write_text(':: e:toast [Event committed] {"summary":"T","provenance":"author_stated"}')
    assert "provenance-above-ceiling" in ikb("check", "--root", str(root))[1]


# --- stamps ----------------------------------------------------------------
def test_stamp_preserves_unicode_inside_records(project, ikb) -> None:
    sidecar = project / "story/ch01.md.ikb"
    record = TOAST.replace("A toast", "A toast\u2028@covers the table")
    sidecar.write_text(record)
    assert "last reviewed" not in ikb("check", "story/ch01.md", "--format", "md")[1]
    assert ikb("stamp", "story/ch01.md")[0] == 0
    assert sidecar.read_text().endswith(record)
    assert ikb("check")[0] == 0


def test_stamp_refuses_links_and_other_projects(project, ikb) -> None:
    chapter = project / "story/other.md"
    chapter.write_text("Hello")
    sidecar = project / "story/other.md.ikb"
    sidecar.symlink_to(project / "world.ikb")
    assert ikb("stamp", str(chapter))[0] == 1
    assert sidecar.is_symlink()
    sidecar.unlink()
    (chapter.parent / "iceberg.toml").touch()
    assert ikb("stamp", str(chapter))[0] == 1
    assert not sidecar.exists()


@pytest.mark.parametrize(
    "text",
    [
        CHAPTER.replace("\n", "\r\n"),
        CHAPTER.replace("# One", "<!-- draft\n\ntwo -->\n# One"),
        CHAPTER.replace("raised the", "raised\n<!-- check -->\nthe"),
        CHAPTER.replace("cup.", "cup. <!-- f:cup -->"),
        CHAPTER.replace("\n\nAnn", "\n\n<!-- a -->\n\n\nAnn"),
    ],
)
def test_comments_and_line_breaks_are_not_edits(text) -> None:
    assert [p.hash for p in paragraphs(text)] == [p.hash for p in paragraphs(CHAPTER)]


def test_a_paragraph_keeps_its_line_number_after_a_comment() -> None:
    assert [p.line for p in paragraphs("<!-- a\n\nb -->\n\nOne.\n\nTwo\nthree.\n\nFour.")] == [5, 7, 10]


def test_stamp_and_drift(project, ikb) -> None:
    assert "stamps: 0/1 chapters current (unstamped: story/ch01.md)" in ikb("check")[1]
    sidecar = project / "story" / "ch01.md.ikb"
    sidecar.write_text("# notes\n" + TOAST)
    assert ikb("stamp", "story/ch01.md", "--page", "4")[0] == 0
    stamp, *rest = sidecar.read_text().splitlines()
    assert re.fullmatch(r"@reviewed-at page=4 records=[0-9a-f]{8} paragraphs=\[p1:[0-9a-f]{8}, p2:\w{8}, p3:\w{8}\]", stamp)
    assert rest == ["# notes", TOAST.strip()]
    out = ikb("check")[1]
    assert "stamps: 1/1 chapters current — note: stamps track review against prose, not extraction" in out

    chapter = project / "story" / "ch01.md"
    chapter.write_text("# One\n\nAnn saw the cook smile.\n\nNobody drank.\n\nRain.\n")
    code, out = ikb("check", "story/ch01.md")
    assert code == 0 and "stamps: 0/1 chapters current (stale: story/ch01.md)" in out
    assert "story/ch01.md:3: edited p2: Ann saw the cook smile." in out and "story/ch01.md:7: added p4: Rain." in out
    assert "story/ch01.md.ikb:3: e:toast quotes text that is orphaned" in out or "e:toast quotes text that is drifted" in out

    before = sidecar.read_text()
    code, out = ikb("stamp", "story/ch01.md")
    assert code == 2 and "--unchanged" in out and "added p4" in out and sidecar.read_text() == before
    # Spacing and field order are not a review.
    assert ikb("fmt")[0] == 0 and ikb("stamp", "story/ch01.md")[0] == 2
    assert ikb("stamp", "story/ch01.md", "--unchanged")[0] == 0
    chapter.write_text(chapter.read_text() + "\nMore.\n")
    _edit(sidecar, "A toast", "A refused toast")
    assert ikb("stamp", "story/ch01.md")[0] == 0
    text = sidecar.read_text()
    assert text.count("@reviewed-at") == 1 and text.startswith("@reviewed-at page=4 ")
    chapter.unlink()
    assert "stale: story/ch01.md is missing" in ikb("check")[1]


def test_covers_is_read_as_a_stamp_and_story_dirs_list_chapters_without_notes(project, ikb) -> None:
    (project / "iceberg.toml").write_text('story_dirs = ["story"]\n')
    (project / "story" / "ch02.md").write_text("Later.\n")
    hashes = ", ".join(f"{p.label}:{p.hash}" for p in paragraphs(CHAPTER))
    (project / "story" / "ch01.md.ikb").write_text(f"@covers paragraphs=[{hashes}]\n{TOAST}")
    assert "stamps: 1/2 chapters current (unstamped: story/ch02.md)" in ikb("check")[1]


# --- warnings and @allow ---------------------------------------------------
@pytest.fixture
def rippled(committed) -> Path:
    _edit(committed / "world.ikb", "Bo poisoned the wine", "Bo drugged the wine")
    return committed


def test_accepting_a_warning_until_its_record_changes(rippled, ikb) -> None:
    out = ikb("warnings")[1]
    (allow,) = re.findall(r"to accept it: (@allow\(stale-dependent, target=f:fear.*)", out)
    assert "refs=[f:poison]" in allow and "by=agent" in allow
    with (rippled / "world.ikb").open("a") as world:
        world.write(allow.replace("…", "SECRETREASON they fear it anyway") + "\n")
    out = ikb("check")[1]
    assert "stale-dependent" not in out and "1 accepted" in out
    assert "SECRETREASON" in ikb("check", "--include-suppressed")[1]
    out = ikb("warnings", "--suppressed")[1]
    assert re.search(r"world\.ikb:9: allowed \[stale-dependent\] on f:fear by agent \(hash=\w{8}\): SECRETREASON", out)
    # Formatting is not a change to a record.
    ikb("fmt")
    assert "1 accepted" in ikb("check")[1]
    for view in ("text", "json", "md"):
        assert "SECRETREASON" not in (seen := ikb("pov", "c:ann", "--format", view)[1]) and "@allow" not in seen

    _edit(rippled / "world.ikb", "drugged", "salted")
    out = ikb("check")[1]
    assert re.search(r"^world\.ikb:9: warning \[suppression-stale\]", out, re.M) and "[stale-dependent]" in out


def test_an_error_cannot_be_accepted(project, ikb) -> None:
    (project / "allow.ikb").write_text(
        'c:bo -holds-> o:cup ^cup [committed] {}\n'
        '@allow(ref-missing, target=^cup, hash=00000000, by=author, reason="later")\n'
    )
    code, out = ikb("check")
    assert code == 2
    assert "allow.ikb:1: error [ref-missing]" in out and "allow.ikb:2: error [cannot-suppress-error]" in out


async def test_a_pov_server_over_text_shows_no_directive_or_path(project) -> None:
    with (project / "world.ikb").open("a") as world:
        world.write(
            ':: f:plot [Fact committed] {"text":"UNSEEN","visibility":"secret"}\n'
            '@allow(stale-belief, target=f:plot, hash=00000000, by=author, reason="UNSEEN")\n'
        )
    async with Client(create_mcp_server(project, profile="pov-read", lock_mode="pov", lock_pov="c:ann")) as client:
        async def everything() -> str:
            calls = (("ikb_pov", {}), ("ikb_find", {"query": "UNSEEN wine"}), ("ikb_clusters", {}))
            return "".join([str((await client.call_tool(name, args)).structured_content) for name, args in calls])

        seen = await everything()
        assert "Bo poisoned the wine" in seen
        for hidden in ("UNSEEN", "@allow", ".ikb", str(project), "frontier"):
            assert hidden not in seen
        with (project / "world.ikb").open("a") as world:
            world.write("broken\n")
        seen = await everything()
        assert "Bo poisoned" not in seen and "world.ikb" not in seen and "cannot be read" in seen


async def test_a_full_server_over_text_only_reads(project) -> None:
    async with Client(create_mcp_server(project, profile="full")) as client:
        names = {t.name for t in await client.list_tools()}
        assert "ikb_check" in names and not names & {"ikb_node", "ikb_apply", "ikb_retract", "ikb_merge", "ikb_branch"}
        checked = (await client.call_tool("ikb_check", {})).structured_content
        assert checked["ok"] and checked["records"] == 10
        assert (await client.call_tool("ikb_verify_spans", {})).structured_content["ok"]


def test_a_markdown_view_hides_what_the_view_hides(project, ikb) -> None:
    out = ikb("pov", "c:bo", "--format", "md")[1]
    assert "**The guests fear the wine**" in out and "poisoned" not in out and "f:poison" not in out
    out = ikb("pov", "c:ann", "--place", "p:hall", "--chars", "c:bo", "--format", "md")[1]
    assert "Ann (certain): Bo poisoned the wine (`^knows`)" in out and "knows_true" not in out


# --- fmt -------------------------------------------------------------------
def test_fmt_preserves_quoted_signal_arguments(project, ikb) -> None:
    path = project / "signals.ikb"
    path.write_text('signal("",-,1) ^s [committed] {}\n')
    assert ikb("fmt")[0] == 0
    assert path.read_text() == 'signal("", -, 1) ^s [committed] {}\n'


def test_fmt_directory_does_not_follow_file_links(project, ikb) -> None:
    target = project / "world.ikb"
    (project / "kb" / "link.ikb").symlink_to(target)
    assert ikb("fmt", "kb")[0] == 1
    assert target.read_text() == WORLD


def test_fmt_keeps_comments_directives_and_what_records_say(project, ikb) -> None:
    messy = project / "messy.ikb"
    messy.write_bytes(
        b"@allow(stale-belief, target=k:law,   hash=00000000, by=author, reason=\"x\")\r\n# Rules\r\n\r\n"
        b':: k:law  [Constraint committed]  {"statement": "s", "name": "\xc3\xa9", "rigor": "hard",'
        b' "locked_hashes": {"a.md:0:1": "ab"}}\r\n'
        b'signal( "a, b" , - , 0.80) ^s   [committed] {"t_page": 3}'
    )
    before = TextKBStore(project).raw_maps()
    code, out = ikb("fmt", "messy.ikb", "--check")
    assert code == 2 and "messy.ikb" in out and b"\r\n" in messy.read_bytes()
    assert ikb("fmt", "messy.ikb")[0] == 0
    assert messy.read_text().splitlines() == [
        '@allow(stale-belief, target=k:law,   hash=00000000, by=author, reason="x")', "# Rules", "",
        ':: k:law [Constraint committed] {"locked_hashes":{"a.md:0:1":"ab"},"name":"é","rigor":"hard","statement":"s"}',
        'signal("a, b", -, 0.8) ^s [committed] {"t_page":3}',
    ]
    assert TextKBStore(project).raw_maps() == before
    assert ikb("fmt")[0] == 0 and ikb("fmt", "--check")[0] == 0
    messy.write_text("x\n")
    assert ikb("fmt", "messy.ikb")[0] == 2 and messy.read_text() == "x\n"


# --- export ----------------------------------------------------------------
def test_export_refuses_linked_destinations(tmp_path, ikb) -> None:
    kb = tmp_path / "old.loro"
    service.init_kb(kb)
    out = tmp_path / "book"
    out.mkdir()
    link = tmp_path / "alias"
    link.symlink_to(out, target_is_directory=True)
    assert ikb("export", "--from-loro", str(kb), "--out", str(link / "novel"))[0] == 1
    assert not (out / "novel").exists()
    (out / "world.ikb").symlink_to(tmp_path / "other")
    assert ikb("export", "--from-loro", str(kb), "--out", str(out))[0] == 1
    assert not (tmp_path / "other").exists() and not (out / "iceberg.toml").exists()


def test_export_keeps_sealed_fields_and_every_status(tmp_path, monkeypatch, ikb) -> None:
    author = CommitContext(max_provenance="author_stated", allow_trust_override=True, allow_formal_spec_write=True)
    spec = FormalRuleSpec(
        template_id="no_teleport", template_version="1.0", slot_bindings={"max_speed": 10}, confirmed_dep_hashes={},
        confirmed_rule_sha256="abc123", plain_english_gloss="No “teleport”", state="active", proposed_by="author",
        confirmed_at_frontier="",
    )
    law = Constraint(
        id="k:law", name="Law", statement="s", layer="contract", forbids_tags=("speak_for:c:ann",),
        locked_hashes={"ch1.md:0:4": "a" * 64}, provenance="author_stated",
    )
    kb = tmp_path / "old.loro"
    with LoroKBStore(kb, pack="core") as store:
        shelved = ':: f:idea [Fact shelved] {"text":"An idea","disposition_reason":"later"}\n'
        service.apply_batch(store, WORLD + shelved)
        assert store.commit(WriteOpBatch(ops=(UpsertNodeOp(node=law),)), author).ok
        assert store.commit(WriteOpBatch(ops=(SetFormalSpecOp(target_id="k:law", formal_spec=spec),)), author).ok
        want = store.raw_maps()
    monkeypatch.chdir(tmp_path)
    code, out = ikb("export", "--from-loro", "old.loro", "--out", "book")
    assert code == 0, out
    text = TextKBStore(tmp_path / "book")
    assert text.pack == "core" and not text.parse_errors
    for name, entries in want.items():
        got = {rid: deserialize_record(name, raw) for rid, raw in text.raw_maps()[name].items()}
        assert got == {rid: deserialize_record(name, raw) for rid, raw in entries.items()}
    assert text.snapshot().nodes["k:law"].formal_spec == spec
    assert ikb("check", "--root", "book", "--as", "author")[0] == 0
    assert ikb("export", "--from-loro", "old.loro", "--out", "book")[0] == 1

    monkeypatch.setattr("iceberg.service.text.render_record", lambda r, **_: service.reads.render_record(r))
    code, out = ikb("export", "--from-loro", "old.loro", "--out", "lossy")
    assert code == 2 and "k:law" in out and not (tmp_path / "lossy").exists()
    code, out = ikb("export", "--from-loro", "old.loro", "--out", "lossy", "--force")
    assert code == 0 and "Not held whole: k:law" in out


def test_a_sealed_field_changed_in_text_needs_the_author(committed, ikb) -> None:
    law = ':: k:law [Constraint committed] {"name":"n","statement":"s","locked_hashes":{"ch1.md:0:4":"ab"}}\n'
    (committed / "law.ikb").write_text(law)
    assert "author-only-field-changed" in ikb("check")[1] and ikb("check", "--as", "author")[0] == 0
    _git(committed, "add", ".")
    _git(committed, "commit", "-qm", "law")
    (committed / "law.ikb").unlink()
    code, out = ikb("check")
    assert code == 2 and "k:law: error [protected-record-removed]" in out


# --- spans -----------------------------------------------------------------
def test_quotes_may_move_but_locked_speech_may_not(project, ikb) -> None:
    line = "“I will not go,” said Ann."
    chapter = project / "story" / "ch02.md"
    chapter.write_text(f"Rain.\n\n{line}\n")
    key = f"story/ch02.md:7:{7 + len(line)}"
    span = json.dumps({"doc_id": "story/ch02.md", "start": 7, "end": 7 + len(line), "quote": line})
    (project / "story" / "ch02.md.ikb").write_text(
        f':: f:refusal [Fact committed] {{"text":"Ann refused","spans":[{span}]}}\n'
        f':: e:refusal [Event committed] {{"summary":"Ann refuses","tags":["speak_for:c:ann"],"spans":[{span}]}}\n'
        ':: k:ann [Constraint committed] {"name":"Ann is the player\'s","statement":"s","layer":"contract",'
        f'"rigor":"soft","forbids_tags":["speak_for:c:ann"]}}\n'
    )
    assert ikb("verify-spans")[0] == 0
    chapter.write_text("<!-- note -->\n" + chapter.read_text())
    assert ikb("verify-spans")[0] == 0
    # The same span, once the speech is locked.
    lock = json.dumps({key: agency_hash("k:ann", "c:ann", key, line)})
    _edit(project / "story" / "ch02.md.ikb", '"rigor":"soft"', f'"rigor":"hard","locked_hashes":{lock}')
    code, out = ikb("verify-spans")
    assert code == 2 and "drifted (moved): e:refusal" in out and "f:refusal" not in out
    assert ikb("verify-agency")[0] == 2
    chapter.write_text(chapter.read_text().removeprefix("<!-- note -->\n"))
    assert ikb("verify-spans")[0] == 0 and ikb("verify-agency")[0] == 0
