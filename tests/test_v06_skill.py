"""The bundled skill: every command in it runs, and it covers every rule, field and relation."""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Literal, get_args, get_origin

import iceberg_core
import pytest

from iceberg import cli, service
from iceberg.schema import (
    BeliefAssertion,
    Char,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    EdgeRel,
    Event,
    Fact,
    Group,
    Object,
    Place,
    ReaderAssertion,
    SignalAssertion,
    SourceSpan,
    ThreadStakes,
    Thread,
    known_edge_props,
)

SKILL = Path(__file__).parents[1] / "src" / "iceberg" / "skills"
MAIN = (SKILL / "SKILL.md").read_text()
ERRORS = (SKILL / "references" / "errors.md").read_text()
SCHEMA = (SKILL / "references" / "schema.md").read_text()


def _blocks(text: str, lang: str = "bash") -> list[str]:
    return re.findall(rf"```{lang}\n(.*?)```", text, re.S)


def _sections(text: str) -> dict[str, str]:
    parts = re.split(r"^## (.+)$", text, flags=re.M)
    return {title.strip("`"): body for title, body in zip(parts[1::2], parts[2::2], strict=True)}


def _bash(script: str, cwd: Path, kb: str = "") -> subprocess.CompletedProcess[str]:
    env = {k: v for k, v in os.environ.items() if not k.startswith(("IKB_", "GIT_"))}
    env |= {f"GIT_{who}_{what}": "ann@example.org" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
    env["IKB_PATH"] = kb
    env["PATH"] = f"{Path(sys.executable).parent}:{env['PATH']}"
    return subprocess.run(
        ["bash", "-euo", "pipefail", "-c", script], cwd=cwd, env=env, capture_output=True, text=True
    )


@pytest.fixture
def bash(tmp_path):
    return lambda script, kb="story.loro": _bash(script, tmp_path, kb)


@pytest.fixture(scope="module")
def opening(tmp_path_factory) -> Path:
    """The story the skill starts with, as text and in a store."""
    home = tmp_path_factory.mktemp("opening")
    done = _bash(_blocks(MAIN)[0] + "ikb --kb story.loro init\nikb --kb story.loro apply --file world.ikb\n", home)
    assert done.returncode == 0, done.stderr
    return home


@pytest.fixture
def story(opening, tmp_path) -> Path:
    shutil.copytree(opening, tmp_path, dirs_exist_ok=True)
    return tmp_path


def _main(args: list[str]) -> int:
    with pytest.raises(SystemExit) as stop:
        cli.main(args)
    return stop.value.code


def test_every_command_in_the_skill_runs_in_order(bash):
    for block in _blocks(MAIN):
        done = bash(block, kb="")
        assert done.returncode == 0, f"{block}\n{done.stderr}"


RITE = """
ikb node k:blood --kind Constraint --set "name=Blood price" --set "statement=Magic costs" \
  --set layer=diegetic --set rigor=hard --set "cost_or_consequence=The caster loses something"
ikb node e:rite --kind Event --set "summary=Ann casts" --set 'actors=["c:ann"]' --set t_page=9
"""
MURDER = """ikb node e:murder --kind Event --set "summary=Bo dies" --set t_story=4 --set 'kills=["c:bo"]'"""

# rule -> (setup that is accepted, the write that breaks the rule)
BREAKS: dict[str, tuple[str, str]] = {
    "R1_DANGLING_REF": ("", "ikb edge c:bo located_at p:attic --id ^bo_at"),
    "R6_EPISTEMIC_LEAK": ("", "ikb belief c:ann knows_true f:poison --via told_by --id ^knows"),
    "E1_TRUST_VIOLATION": (
        "",
        'ikb node f:cook --kind Fact --set "text=The cook knew" --set provenance=author_stated',
    ),
    "R5_DEAD_ACTOR_ACTING": (
        MURDER,
        """ikb node e:wake --kind Event --set "summary=The wake" --set t_story=5 --set 'actors=["c:ann","c:bo"]'""",
    ),
    "R3_TEMPORAL_PARADOX": (
        'ikb node e:brew --kind Event --set "summary=Bo brews the poison" --set t_story=5',
        "ikb edge e:toast caused_by e:brew --id ^cause",
    ),
    "R4_SPATIAL_CYCLE_AND_MULTI_LOC": ("", "ikb edge c:ann located_at p:cellar --id ^ann_down"),
    "R8_DUPLICATE_UNIQUE_CUSTODY": (
        'ikb node o:cup --kind Object --set "name=Silver cup" --set unique=true\n'
        "ikb edge c:bo holds o:cup --id ^bo_cup",
        "ikb edge c:ann holds o:cup --id ^ann_cup",
    ),
    "R7_STALE_DEPENDENCY": (
        'ikb node f:fear --kind Fact --set "text=The guests fear the wine"\n'
        "ikb edge f:fear depends_on f:poison --id ^rests",
        'ikb supersede f:poison --new-id f:clean --set "text=The wine was clean"; ikb check',
    ),
    "R7_REOPENABLE_BRANCH": (
        'ikb node f:alibi --kind Fact --set "text=Bo was away"\n'
        'ikb node t:wine --kind Thread --set "summary=Who did it?" --set status=blocked'
        """ --set 'closed_by=["f:alibi"]'""",
        'ikb retract f:alibi --reason "He lied"; ikb check',
    ),
    "R7_UNRESOLVED_CONTRADICTION": (
        'ikb node f:clean_wine --kind Fact --set "text=The wine was never poisoned"',
        "ikb edge f:clean_wine refutes f:poison --id ^contradicts; ikb check",
    ),
    "R2_CAUSAL_CYCLE": (
        'ikb node e:brew --kind Event --set "summary=Bo brews the poison"\n'
        "ikb edge e:brew caused_by e:toast --id ^back",
        "ikb edge e:toast caused_by e:brew --id ^cause",
    ),
    "E4_KIND_IMMUTABILITY": (
        'ikb delivery c:ann private_speech --id ^told --fact f:poison --speech "Do not drink." --summary "A warning"',
        'ikb delivery c:ann private_speech --id ^told --fact f:poison --speech "Drink up." --summary "A warning"',
    ),
    "E3_INVALID_INTERVAL": (
        "",
        'ikb node f:cold --kind Fact --set "text=Cold" --set valid_from_story=5 --set valid_until_story=2',
    ),
    "E2_INVALID_SPAN": ("", """ikb node e:toast --set 'spans=[{"doc_id":"ch01.md"}]'"""),
    "DUPLICATE_ID": (
        "",
        """ikb apply <<'JSON'
{"ops":[{"op":"upsert_node","node":{"kind":"Char","id":"c:ann","name":"Ann","motive":"Her brother died here"}},
        {"op":"upsert_node","node":{"kind":"Char","id":"c:ann","name":"Ann","social_role":"Guest"}}]}
JSON""",
    ),
    "F1_HARD_CONSTRAINT_BREACH": (RITE, "ikb edge e:rite violates k:blood --id ^breaks"),
    "F4_UNFORESHADOWED_WAIVER": (
        RITE + 'ikb node f:loophole --kind Fact --set "text=Royal blood is exempt"',
        "ikb edge e:rite violates k:blood --id ^breaks"
        """ --props '{"waiver_ref":"f:loophole","cost_paid":true,"cost_note":"Her voice"}'; ikb check""",
    ),
    "R10_INVARIANT_RETCON": (
        "",
        'ikb node f:born --kind Fact --set "text=Ann was born at sea" --set mutability=invariant',
    ),
    "R10_DECAY_CHECK": (
        'ikb node f:drunk --kind Fact --set "text=Bo is drunk" --set mutability=evolving'
        " --set valid_from_story=1 --set decay_after_story=2\n"
        "ikb edge f:drunk about c:bo",
        'ikb node e:dawn --kind Event --set "summary=Bo rows home" --set t_story=9'
        """ --set 'actors=["c:bo"]'; ikb check""",
    ),
    "F2_EXCLUSIVE_CONTROL_CONFLICT": (
        """ikb edge c:bo controls p:cellar --id ^bo_runs --props '{"exclusive":true}'""",
        """ikb edge c:ann controls p:cellar --id ^ann_runs --props '{"exclusive":true}'""",
    ),
    "F3_DEAD_LEADER_OR_DISSOLVED_GROUP": (
        'ikb node g:guild --kind Group --set "name=Vintners" --set leader_id=c:bo',
        MURDER,
    ),
    "R9_DUPLICATE_SUCCESSOR": (
        'ikb supersede f:poison --new-id f:bo_did_it --set "text=Bo did it, for money"',
        'ikb node f:cook_did_it --kind Fact --set "text=The cook poisoned the wine" --set supersedes=f:poison',
    ),
    "R9_SUPERSESSION_CYCLE": (
        'ikb node f:first --kind Fact --set "text=Early draft"\n'
        'ikb supersede f:first --new-id f:second --set "text=Later draft"',
        "ikb node f:first --set supersedes=f:second",
    ),
    "FRONTIER_CONFLICT": ("", ""),
    "Merge conflicts": (
        "ikb branch create what-if\n"
        'ikb --branch what-if node c:ann --set "motive=Revenge"\n'
        'ikb node c:ann --set "motive=Grief"',
        "ikb merge what-if",
    ),
}


@pytest.mark.parametrize("rule", BREAKS)
def test_each_repair_clears_its_rule(story, bash, rule):
    shown = "key_conflict" if rule == "Merge conflicts" else rule
    setup, breaks = BREAKS[rule]
    start = bash(setup)
    assert start.returncode == 0, start.stderr

    if breaks:
        broken = bash(breaks)
        assert shown in broken.stdout + broken.stderr
    entry = _sections(ERRORS)[rule]
    (repair,) = [*_blocks(entry), *(f"ikb apply <<'IKB'\n{lines}IKB\n" for lines in _blocks(entry, "ikb"))]
    fixed = bash(repair)
    assert fixed.returncode == 0, fixed.stderr
    after = bash("ikb check")
    assert after.returncode == 0, after.stdout
    assert shown not in fixed.stdout + fixed.stderr + after.stdout + after.stderr


def test_every_rule_and_code_has_an_entry():
    entries = _sections(ERRORS)
    for rule, code, _ in iceberg_core.diagnostic_codes():
        assert f"`{code}`" in entries[rule]
    assert set(BREAKS) == set(entries)


NODES = [Char, Place, Object, Event, Thread, Fact, Group, Constraint]
ASSERTIONS = [EdgeAssertion, DeliveryRecord, BeliefAssertion, ReaderAssertion, SignalAssertion]


@pytest.mark.parametrize("model", [*NODES, *ASSERTIONS, SourceSpan, ThreadStakes], ids=lambda m: m.__name__)
def test_the_schema_page_names_every_field_and_value(model):
    def values(annotation):
        if get_origin(annotation) is Literal:
            yield from get_args(annotation)
        for arg in get_args(annotation):
            yield from values(arg)

    for name, field in model.model_fields.items():
        assert f"`{name}`" in SCHEMA or name == "kind", name
        for value in values(field.annotation):
            assert f"`{value}`" in SCHEMA, f"{name}={value}"


def _relations() -> dict[str, tuple[str, str, str]]:
    rows = re.findall(r"^\| `(\w+)` \| (.+?) \| (.+?) \| (.*?) ?\|$", _sections(SCHEMA)["Relations"], re.M)
    return {rel: (src, dst, props) for rel, src, dst, props in rows[1:]}


def test_the_relation_table_matches_the_validator(tmp_path):
    table = _relations()
    assert set(table) == set(get_args(EdgeRel))
    for rel, (_, _, props) in table.items():
        assert all(f"`{p}`" in props for p in known_edge_props(rel) - {"anachrony"}), rel

    kb = tmp_path / "kinds.loro"
    service.init_kb(kb)
    store = service.open_store(kb)
    nodes = {
        "Char": {"name": "x"},
        "Place": {"name": "x"},
        "Object": {"name": "x"},
        "Event": {"summary": "x"},
        "Thread": {"summary": "x"},
        "Fact": {"text": "x"},
        "Group": {"name": "x"},
        "Constraint": {"name": "x", "statement": "x"},
    }
    lines = [f":: x:{k} [{k} committed] {json.dumps(v)}" for k, v in nodes.items()]
    service.apply_batch(store, "\n".join([*lines, "x:Object -refutes-> x:Fact ^edge [committed] {}"]))

    def allowed(cell: str, kind: str) -> bool:
        return cell == "any" or re.search(rf"\b{kind}\b", cell) is not None

    wrong = []
    for rel, (src, dst, _) in table.items():
        pairs = [(s, d) for s in nodes for d in [*nodes, "edge"]]
        for s, d in pairs:
            target = "^edge" if d == "edge" else f"x:{d}"
            line = f"x:{s} -{rel}-> {target} ^new [committed] {{}}"
            try:
                service.apply_batch(store, line, dry_run=True)
                refused = False
            except service.IcebergValidationError as exc:
                refused = "ref-wrong-kind" in json.dumps(exc.payload)
            if refused == (allowed(src, s) and allowed(dst, d)):
                wrong.append((rel, s, d, "refused" if refused else "accepted"))
    assert not wrong


def test_the_schema_examples_apply(bash):
    (dsl,), (ops,) = _blocks(SCHEMA, "dsl"), _blocks(SCHEMA, "json")
    done = bash(f"ikb init\nikb apply <<'X'\n{dsl}X\nikb apply <<'X'\n{ops}X\nikb check")
    assert done.returncode == 0, done.stderr


@pytest.mark.parametrize(
    ("page", "text"), [(None, MAIN), ("main", MAIN), ("errors", ERRORS), ("schema", SCHEMA)]
)
def test_skill_show_and_path_need_no_knowledge_base(page, text, tmp_path, monkeypatch, capsys):
    monkeypatch.chdir(tmp_path)
    args = [page] if page else []
    assert _main(["skill", "show", *args]) == 0
    assert capsys.readouterr().out.strip() == text.strip()
    assert _main(["skill", "path"]) == 0
    assert (Path(capsys.readouterr().out.strip()) / "SKILL.md").read_text() == MAIN
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize(
    ("args", "code", "option"),
    [
        (["edge", "c:ann", "likes", "c:bo"], 1, "relates_to"),
        (["node", "c:ann", "--kind", "Person"], 1, "Char"),
        (["node", "c:ann", "--set", "lifecycle=sleepy"], 1, "incapacitated"),
        (["node", "c:ann", "--set", "wnats=x"], 1, "wants"),
        (["--branch", "nope", "check"], 1, "main"),
        (["find", "x", "--kinds", "Person"], 1, "Char"),
        (["skill", "show", "nope"], 1, "errors"),
        (["recall", "c:nobody"], 1, None),
        (["edge", "c:ann", "located_at", "p:nowhere", "--id", "^there"], 2, None),
    ],
)
def test_an_error_leads_with_what_to_do(story, monkeypatch, capsys, args, code, option):
    monkeypatch.chdir(story)
    monkeypatch.setenv("IKB_PATH", "story.loro")
    assert _main([*args, "--json"]) == code
    payload = json.loads(capsys.readouterr().out)
    lead = [k for k in payload if k != "ok"][0]
    assert lead == "advice" and payload["advice"]
    if option:
        assert option in payload["valid_options"]
    assert _main(args) == code
    told = capsys.readouterr()
    assert told.out == "" and told.err.startswith(f"error: {payload['advice']}")


def test_a_damaged_store_is_a_file_error(tmp_path, capsys):
    bad = tmp_path / "bad.loro"
    bad.write_bytes(b"not a loro file")
    assert _main(["--kb", str(bad), "check"]) == 1
    assert str(bad) in capsys.readouterr().err


def test_the_cli_works_without_the_mcp_extra(story):
    script = "import sys; sys.modules['fastmcp'] = None; import iceberg; from iceberg.cli import main; "
    done = _bash(f'{sys.executable} -c "{script} sys.exit(main([\'check\']))"', story)
    assert done.returncode == 0, done.stderr
    served = _bash(f'{sys.executable} -c "{script} sys.exit(main([\'mcp\']))"', story)
    assert served.returncode == 1 and "[mcp]" in served.stderr
