"""The bundled skill: every command in it runs, and it covers every rule, field and relation."""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Literal, get_args, get_origin

import iceberg_core
import pytest

from iceberg import cli
from iceberg.dsl import parse_dsl_files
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
from iceberg.validator import validate_raw_maps

SKILL = Path(__file__).parents[1] / "src" / "iceberg" / "skills"
MAIN = (SKILL / "SKILL.md").read_text()
ERRORS = (SKILL / "references" / "errors.md").read_text()
SCHEMA = (SKILL / "references" / "schema.md").read_text()


def _blocks(text: str, lang: str = "bash") -> list[str]:
    return re.findall(rf"```{lang}\n(.*?)```", text, re.S)


def _sections(text: str) -> dict[str, str]:
    parts = re.split(r"^## (.+)$", text, flags=re.M)
    return {title.strip("`"): body for title, body in zip(parts[1::2], parts[2::2], strict=True)}


def _bash(script: str, cwd: Path) -> subprocess.CompletedProcess[str]:
    env = {k: v for k, v in os.environ.items() if not k.startswith(("IKB_", "GIT_"))}
    env |= {f"GIT_{who}_{what}": "ann@example.org" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
    env["PATH"] = f"{Path(sys.executable).parent}:{env['PATH']}"
    return subprocess.run(
        ["bash", "-euo", "pipefail", "-c", script], cwd=cwd, env=env, capture_output=True, text=True
    )


@pytest.fixture
def bash(tmp_path):
    return lambda script: _bash(script, tmp_path)


@pytest.fixture(scope="module")
def opening(tmp_path_factory) -> str:
    """The story the skill starts with."""
    home = tmp_path_factory.mktemp("opening")
    done = _bash(_blocks(MAIN)[0], home)
    assert done.returncode == 0, done.stderr
    return (home / "world.ikb").read_text()


@pytest.fixture
def story(opening, tmp_path) -> Path:
    (tmp_path / "world.ikb").write_text(opening)
    done = _bash("git init -q && git add .", tmp_path)
    assert done.returncode == 0, done.stderr
    return tmp_path


def _main(args: list[str]) -> int:
    with pytest.raises(SystemExit) as stop:
        cli.main(args)
    return stop.value.code


def test_every_command_in_the_skill_runs_in_order(bash):
    for block in _blocks(MAIN):
        done = bash(block)
        assert done.returncode == 0, f"{block}\n{done.stderr}"


MURDER = ':: e:murder [Event committed] {"summary":"Bo dies","t_story":4,"kills":["c:bo"]}'
RITE = """
:: k:blood [Constraint committed] {"name":"Blood price","statement":"Magic costs","layer":"diegetic","rigor":"hard","cost_or_consequence":"The caster loses something"}
:: e:rite [Event committed] {"summary":"Ann casts","actors":["c:ann"],"t_page":9}
"""

# rule -> (committed lines, the edit that breaks the rule)
BREAKS: dict[str, tuple[str, str]] = {
    "R1_DANGLING_REF": ("", "c:bo -located_at-> p:attic ^bo_at [committed] {}"),
    "R6_EPISTEMIC_LEAK": ("", 'believes(c:ann, f:poison, knows_true) ^knows [committed] {"acquisition":"told_by"}'),
    "E1_TRUST_VIOLATION": (
        "", ':: f:cook [Fact committed] {"text":"The cook knew","provenance":"author_stated"}'
    ),
    "R5_DEAD_ACTOR_ACTING": (
        MURDER, ':: e:wake [Event committed] {"summary":"The wake","t_story":5,"actors":["c:ann","c:bo"]}'
    ),
    "R3_TEMPORAL_PARADOX": (
        ':: e:brew [Event committed] {"summary":"Bo brews the poison","t_story":5}',
        "e:toast -caused_by-> e:brew ^cause [committed] {}",
    ),
    "R4_SPATIAL_CYCLE_AND_MULTI_LOC": ("", "c:ann -located_at-> p:cellar ^ann_down [committed] {}"),
    "R8_DUPLICATE_UNIQUE_CUSTODY": (
        ':: o:cup [Object committed] {"name":"Silver cup","unique":true}\nc:bo -holds-> o:cup ^bo_cup [committed] {}',
        "c:ann -holds-> o:cup ^ann_cup [committed] {}",
    ),
    "R7_STALE_DEPENDENCY": (
        ':: f:fear [Fact committed] {"text":"The guests fear the wine"}\n'
        "f:fear -depends_on-> f:poison ^rests [committed] {}",
        ':: f:clean [Fact committed] {"text":"The wine was clean","visibility":"secret","supersedes":"f:poison"}',
    ),
    "R7_REOPENABLE_BRANCH": (
        ':: f:alibi [Fact committed] {"text":"Bo was away"}\n'
        ':: t:wine [Thread committed] {"summary":"Who did it?","status":"blocked","closed_by":["f:alibi"]}',
        ':: f:alibi [Fact rejected] {"text":"Bo was away","disposition_reason":"He lied"}',
    ),
    "R7_UNRESOLVED_CONTRADICTION": (
        ':: f:clean_wine [Fact committed] {"text":"The wine was never poisoned"}',
        "f:clean_wine -refutes-> f:poison ^contradicts [committed] {}",
    ),
    "R2_CAUSAL_CYCLE": (
        ':: e:brew [Event committed] {"summary":"Bo brews the poison"}\ne:brew -caused_by-> e:toast ^back [committed] {}',
        "e:toast -caused_by-> e:brew ^cause [committed] {}",
    ),
    "E4_KIND_IMMUTABILITY": (
        'delivery(c:ann, private_speech) ^told [committed] {"fact_id":"f:poison","speech":"Do not drink.","summary":"A warning"}',
        'delivery(c:ann, private_speech) ^told [committed] {"fact_id":"f:poison","speech":"Drink up.","summary":"A warning"}',
    ),
    "E3_INVALID_INTERVAL": (
        "", ':: f:cold [Fact committed] {"text":"Cold","valid_from_story":5,"valid_until_story":2}'
    ),
    "E2_INVALID_SPAN": (
        "", ':: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"spans":[{"doc_id":"ch01.md"}]}'
    ),
    "F1_HARD_CONSTRAINT_BREACH": (RITE, "e:rite -violates-> k:blood ^breaks [committed] {}"),
    "F4_UNFORESHADOWED_WAIVER": (
        RITE + ':: f:loophole [Fact committed] {"text":"Royal blood is exempt"}',
        'e:rite -violates-> k:blood ^breaks [committed] '
        '{"props":{"waiver_ref":"f:loophole","cost_paid":true,"cost_note":"Her voice"}}',
    ),
    "R10_INVARIANT_RETCON": (
        "", ':: f:born [Fact committed] {"text":"Ann was born at sea","mutability":"invariant"}'
    ),
    "R10_DECAY_CHECK": (
        ':: f:drunk [Fact committed] {"text":"Bo is drunk","mutability":"evolving","valid_from_story":1,"decay_after_story":2}\n'
        "f:drunk -about-> c:bo ^of_bo [committed] {}",
        ':: e:dawn [Event committed] {"summary":"Bo rows home","t_story":9,"actors":["c:bo"]}',
    ),
    "F2_EXCLUSIVE_CONTROL_CONFLICT": (
        'c:bo -controls-> p:cellar ^bo_runs [committed] {"props":{"exclusive":true}}',
        'c:ann -controls-> p:cellar ^ann_runs [committed] {"props":{"exclusive":true}}',
    ),
    "F3_DEAD_LEADER_OR_DISSOLVED_GROUP": (
        ':: g:guild [Group committed] {"name":"Vintners","leader_id":"c:bo"}', MURDER
    ),
    "R9_DUPLICATE_SUCCESSOR": (
        ':: f:bo_did_it [Fact committed] {"text":"Bo did it, for money","supersedes":"f:poison"}',
        ':: f:cook_did_it [Fact committed] {"text":"The cook poisoned the wine","supersedes":"f:poison"}',
    ),
    "R9_SUPERSESSION_CYCLE": (
        ':: f:first [Fact committed] {"text":"Early draft"}\n'
        ':: f:second [Fact committed] {"text":"Later draft","supersedes":"f:first"}',
        ':: f:first [Fact committed] {"text":"Early draft","supersedes":"f:second"}',
    ),
}
_ID = re.compile(r":: (\S+)|.* (\^\S+) \[")


def _edit(path: Path, lines: str) -> None:
    """Put each line in place of the line with the same ID, or add it."""
    found = (_ID.match(line) for line in f"{path.read_text()}\n{lines}".splitlines())
    held = {m[1] or m[2]: m.string for m in found if m}
    path.write_text("\n".join(held.values()) + "\n")


@pytest.mark.parametrize("rule", BREAKS)
def test_each_repair_clears_its_rule(story, capsys, monkeypatch, rule):
    monkeypatch.chdir(story)
    monkeypatch.delenv("IKB_PATH", raising=False)

    def check() -> tuple[int, str]:
        code = _main(["check", "--json"])
        return code, capsys.readouterr().out

    world = story / "world.ikb"
    setup, breaks = BREAKS[rule]
    _edit(world, setup)
    assert _bash("git add . && git commit -qm setup", story).returncode == 0
    code, out = check()
    assert code == 0 and rule not in out, out

    _edit(world, breaks)
    assert rule in check()[1]
    (repair,) = _blocks(_sections(ERRORS)[rule], "ikb")
    _edit(world, repair)
    code, out = check()
    assert code == 0 and rule not in out, out


def test_every_rule_and_code_has_an_entry():
    entries = _sections(ERRORS)
    for rule, code, _ in iceberg_core.diagnostic_codes():
        assert f"`{code}`" in entries[rule]
    assert set(entries) == {*BREAKS, "Only from the `.loro` library"}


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


def test_the_relation_table_matches_the_validator():
    table = _relations()
    assert set(table) == set(get_args(EdgeRel))
    for rel, (_, _, props) in table.items():
        assert all(f"`{p}`" in props for p in known_edge_props(rel) - {"anachrony"}), rel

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
    base = "\n".join([*lines, "x:Object -refutes-> x:Fact ^edge [committed] {}", ""])

    def allowed(cell: str, kind: str) -> bool:
        return cell == "any" or re.search(rf"\b{kind}\b", cell) is not None

    wrong = []
    for rel, (src, dst, _) in table.items():
        pairs = [(s, d) for s in nodes for d in [*nodes, "edge"]]
        for s, d in pairs:
            target = "^edge" if d == "edge" else f"x:{d}"
            line = f"x:{s} -{rel}-> {target} ^new [committed] {{}}"
            found = validate_raw_maps(parse_dsl_files([("story.ikb", base + line)]).maps).errors
            refused = "ref-wrong-kind" in {d.code for d in found}
            if refused == (allowed(src, s) and allowed(dst, d)):
                wrong.append((rel, s, d, "refused" if refused else "accepted"))
    assert not wrong


def test_the_schema_examples_check(tmp_path):
    (dsl,), (directives,) = _blocks(SCHEMA, "dsl"), _blocks(SCHEMA, "text")
    (tmp_path / "story.ikb").write_text(dsl)
    done = _bash("ikb check --root .", tmp_path)
    assert done.returncode == 0, done.stdout + done.stderr
    assert not parse_dsl_files([("story/ch03.md.ikb", directives)]).errors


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
        (["mermaid", "--view", "pie"], 1, "causal"),
        (["slice", "nothing"], 1, "readiness"),
        (["find", "x", "--kinds", "Person"], 1, "Char"),
        (["skill", "show", "nope"], 1, "errors"),
        (["recall", "c:nobody"], 1, None),
    ],
)
def test_an_error_leads_with_what_to_do(story, monkeypatch, capsys, args, code, option):
    monkeypatch.chdir(story)
    monkeypatch.delenv("IKB_PATH", raising=False)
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
