"""The `ikb` command on a `.loro` store: it reads one and copies it to text, and never writes to it."""

from __future__ import annotations

import json
import subprocess
import sys

import pytest
from helpers import AUTHOR, loro_kb, put

from iceberg import cli
from iceberg.store_loro import LoroKBStore

STORY = """
:: p:hall [Place committed] {"name":"Great Hall"}
:: p:vault [Place committed] {"name":"Vault"}
:: c:alice [Char committed] {"name":"Alice"}
:: c:bob [Char committed] {"name":"Bob"}
:: e:meeting [Event committed] {"summary":"Alice and Bob meet","t_story":1,"t_page":1,"location_id":"p:hall","actors":["c:alice","c:bob"],"spans":[{"doc_id":"ch1.md","quote":"They met."}]}
:: f:map [Fact committed] {"text":"The vault hides a map","visibility":"secret"}
:: t:quest [Thread committed] {"summary":"Find the map","setup_event_id":"e:meeting"}
c:alice -located_at-> p:hall ^loc_a [committed] {}
c:bob -located_at-> p:hall ^loc_b [committed] {}
p:hall -sightline_to-> p:vault ^sight [committed] {}
signal(tension, c:alice, 0.5) ^s [committed] {"t_page":1}
"""


@pytest.fixture
def kb(tmp_path, monkeypatch):
    for name in ("IKB_PATH", "IKB_TRUST_MODE"):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.chdir(tmp_path)
    (tmp_path / "ch1.md").write_text("They met.\n")
    path = loro_kb(tmp_path / "book.loro", STORY)
    with LoroKBStore(path) as store:
        store.create_branch("alt")
        put(store, ':: c:eve [Char committed] {"name":"Eve"}', AUTHOR.model_copy(update={"branch_id": "alt"}))
    return path


@pytest.fixture
def ikb(capsys):
    def run(*args: object) -> tuple[int, str]:
        with pytest.raises(SystemExit) as stop:
            cli.main([str(a) for a in args])
        out = capsys.readouterr()
        return stop.value.code, out.out + out.err

    return run


READS = [
    ("check",), ("find", "Alice"), ("recall", "e:meeting"), ("pov", "c:bob"),
    ("pov", "c:bob", "--place", "p:hall", "--chars", "c:alice"), ("verify-spans",),
    *(("slice", *args) for args in (
        ("what_knows", "c:alice"), ("sightlines", "p:hall"), ("open_setups",), ("needs_plant",), ("readiness",),
        ("reader_knows",), ("trace_back", "t:quest"), ("trace_forward", "e:meeting"), ("relations", "c:alice"),
    )),
    *(("mermaid", "--view", view) for view in ("cluster", "causal", "dynamics")),
]


def test_every_read_works_on_a_store_and_leaves_it_as_it_was(kb, ikb, monkeypatch) -> None:
    before = kb.read_bytes()
    for args in READS:
        code, text = ikb("--kb", kb, *args)
        assert code == 0, (args, text)
        code, text = ikb("--kb", kb, *args, "--json")
        assert code == 0 and json.loads(text), (args, text)
    monkeypatch.setenv("IKB_PATH", str(kb))
    assert "c:alice" in ikb("find", "Alice")[1] and "c:eve" not in ikb("find", "Eve")[1]
    assert "c:eve" in ikb("find", "Eve", "--branch", "alt")[1]
    assert "hides a map" not in ikb("pov", "c:bob", "--json")[1]
    assert kb.read_bytes() == before


def test_text_commands_refuse_a_store(kb, ikb) -> None:
    for args in (("stamp", "ch1.md"), ("warnings",)):
        code, text = ikb("--kb", kb, *args)
        assert code == 1 and "--from-loro" in text, (args, text)
    code, text = ikb("--kb", kb, "check", "ch1.md")
    assert code == 1 and "no chapters" in text
    code, text = ikb("--kb", kb.with_name("none.loro"), "check")
    assert code == 1 and "none.loro" in text and not kb.with_name("none.loro").exists()


def test_a_bad_command_line_exits_1_and_says_what_is_valid(kb, ikb) -> None:
    for args in (("node", "c:x"), ("slice", "nothing"), ("mermaid", "--view", "pie")):
        code, text = ikb("--kb", kb, *args, "--json")
        payload = json.loads(text)
        assert code == 1 and payload["ok"] is False and payload["valid_options"], args


def test_the_module_and_both_scripts_run(kb) -> None:
    for command in ([sys.executable, "-m", "iceberg.cli"], ["ikb"], ["iceberg"]):
        done = subprocess.run([*command, "--kb", kb, "check"], capture_output=True, text=True, check=False)
        assert done.returncode == 0 and done.stdout.startswith("OK (fiction, branch=main"), done.stderr
