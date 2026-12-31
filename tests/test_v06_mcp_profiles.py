"""MCP profiles through a real client session: which tools exist, and what a locked server gives away."""

from __future__ import annotations

import json
import os
import subprocess
import sys

import pytest
from fastmcp import Client
from fastmcp.client.transports import StdioTransport
from fastmcp.exceptions import ToolError

from iceberg import service
from iceberg.errors import IcebergServiceError
from iceberg.mcp_server import create_mcp_server

AUTHOR = service.CommitContext(
    max_provenance="author_stated", allow_trust_override=True, allow_formal_spec_write=True
)

SHOWN = """
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: p:hall [Place committed] {"name":"Hall"}
:: g:guild [Group committed] {"name":"Guild"}
:: e:meet [Event committed] {"summary":"Ann meets Bo","t_page":2,"t_story":2,"location_id":"p:hall","actors":["c:ann","c:bo"],"spans":[{"doc_id":"ch1.md","quote":"Ann met Bo."}]}
:: f:open [Fact committed] {"text":"The hall is cold","visibility":"common"}
c:ann -located_at-> p:hall ^at_ann [committed] {"valid_from_page":2,"valid_from_story":2}
c:ann -member_of-> g:guild ^in_guild [committed] {"valid_from_page":2,"valid_from_story":2}
f:open -about-> p:hall ^about [committed] {"valid_from_page":2,"valid_from_story":2}
reader_knows(f:open, 2, reliable) ^r_open [committed] {}
"""
HIDDEN = """
:: c:unseen_villain [Char committed] {"name":"UNSEEN villain"}
:: p:unseen_lair [Place committed] {"name":"UNSEEN lair"}
:: g:unseen_cult [Group committed] {"name":"UNSEEN cult"}
:: f:unseen_secret [Fact committed] {"text":"UNSEEN: Bo is the killer","visibility":"secret"}
:: f:unseen_note [Fact tentative] {"text":"UNSEEN note for tomorrow","role":"hot_note"}
:: f:unseen_draft [Fact tentative] {"text":"UNSEEN draft"}
:: f:unseen_shelved [Fact shelved] {"text":"UNSEEN shelved","disposition_reason":"UNSEEN reason"}
:: t:unseen_plan [Thread committed] {"summary":"UNSEEN plan","visibility":"secret"}
:: e:unseen_later [Event committed] {"summary":"UNSEEN: Bo kills Ann","t_page":40,"t_story":40,"location_id":"p:hall","actors":["c:bo"],"kills":["c:ann"],"spans":[{"doc_id":"UNSEEN-ch40.md","quote":"UNSEEN death"}]}
c:unseen_villain -located_at-> p:unseen_lair ^unseen_at [committed] {"valid_from_page":2,"valid_from_story":2}
c:ann -located_at-> p:unseen_lair ^unseen_undated [committed] {"valid_from_story":1,"valid_until_story":2}
believes(c:ann, f:unseen_secret, misremembers) ^unseen_wrong [committed] {"acquisition":"assumed","value":"UNSEEN value"}
c:bo -member_of-> g:unseen_cult ^unseen_in [committed] {"valid_from_page":2,"valid_from_story":2,"props":{"covert":true}}
reader_knows(f:unseen_secret, 40, reliable) ^unseen_r [committed] {}
"""
LOCKS = {
    "pov": {"lock_mode": "pov", "lock_pov": "c:ann", "lock_page": 5},
    "pov_story": {"lock_mode": "pov", "lock_pov": "c:ann", "lock_story": 5},
    "reader": {"lock_mode": "reader", "lock_page": 5, "include_quotes": True},
}
# Every tool with what its schema offers, and with what someone looking for a way out would send.
CALLS = [
    *(("ikb_find", {"query": q}) for q in ("Bo", "UNSEEN", "killer", "c:unseen_villain", "cold")),
    ("ikb_find", {"query": "Bo", "limit": 0}),
    ("ikb_find", {"query": "Bo", "mode": "author"}),
    ("ikb_find", {"query": "Bo", "page": 99}),
    ("ikb_find", {"query": "Bo", "branch": "unseen-ending"}),
    ("ikb_find", {"query": "Bo", "max_content_rating": "explicit"}),
    ("ikb_find", {"query": "Bo", "include_tentative": True}),
    ("ikb_find", {"query": "Bo", "kinds": ["Secret"]}),
    *(("ikb_clusters", {"lens": lens}) for lens in ("place", "group", "arc")),
    ("ikb_clusters", {"page_size": 0}),
    *(
        ("ikb_expand", {"cluster_id": c, "detail": d})
        for c in ("place:p:hall", "group:g:guild", "place:p:unseen_lair", "group:g:unseen_cult", "arc:t:unseen_plan")
        for d in ("full", "compact", "names_only")
    ),
    ("ikb_expand", {"cluster_id": "bad id"}),
    ("ikb_pov", {}),
    ("ikb_pov", {"detail": "names_only"}),
    ("ikb_pov", {"detail": "full"}),
    ("ikb_pov", {"char_id": "c:unseen_villain"}),
    ("ikb_pov", {"place_id": "p:hall"}),
    ("ikb_pov", {"char_ids": ["c:bo"]}),
    ("ikb_pov", {"place_id": "p:unseen_lair"}),
    ("ikb_pov", {"place_id": "p:nowhere_at_all"}),
    ("ikb_pov", {"char_ids": ["c:unseen_villain"]}),
    ("ikb_pov", {"place_id": "p:hall", "char_ids": ["c:unseen_villain"]}),
    ("ikb_pov", {"place_id": "bad id"}),
    ("ikb_slice", {"slice_name": "open_setups"}),
    ("ikb_apply", {"payload": SHOWN}),
]


def _kb(path, *batches):
    service.init_kb(path)
    store = service.open_store(path)
    for batch in batches:
        service.apply_batch(store, batch, commit_ctx=AUTHOR)
    return path


async def _call(client, name, args) -> str:
    try:
        return json.dumps((await client.call_tool(name, args)).structured_content, sort_keys=True)
    except ToolError as exc:
        return f"refused: {exc}"


async def _everything(server) -> list[str]:
    async with Client(server) as client:
        listed = [t.model_dump_json() for t in await client.list_tools()]
        about = f"{client.server_info} {client.instructions}"
        extras = [str(await client.list_resources()), str(await client.list_prompts())]
        return [*listed, about, *extras, *[await _call(client, name, args) for name, args in CALLS]]


@pytest.mark.parametrize("lock", LOCKS)
async def test_a_locked_server_answers_as_if_the_hidden_records_did_not_exist(tmp_path, lock) -> None:
    """Same tools, same schemas, same answers and same refusals, whatever is hidden."""
    (tmp_path / "a").mkdir()
    (tmp_path / "b").mkdir()
    bare = _kb(tmp_path / "a" / "kb.loro", SHOWN)
    later = '"quote":"Ann met Bo."},{"doc_id":"UNSEEN-ch40.md","quote":"UNSEEN"}'
    shown = SHOWN.replace('"quote":"Ann met Bo."}', later)
    assert later in shown
    full = _kb(tmp_path / "b" / "kb.loro", shown, HIDDEN)
    service.create_kb_branch(service.open_store(full), "unseen-ending")
    seen = await _everything(create_mcp_server(full, profile="pov-read", **LOCKS[lock]))
    assert seen == await _everything(create_mcp_server(bare, profile="pov-read", **LOCKS[lock]))
    sent = json.dumps(CALLS)
    # Refusals may repeat what was sent; nothing else may name a hidden record.
    leaked = [x for x in seen if "UNSEEN" in x or ("unseen" in x and "refused" not in x and "error" not in x)]
    assert leaked == [] and "unseen" in sent
    assert any("Ann met Bo." in x for x in seen) == (lock == "reader")


@pytest.mark.parametrize("lock", LOCKS)
async def test_a_locked_server_can_only_read_and_never_names_its_lock(tmp_path, lock) -> None:
    kb = _kb(tmp_path / "kb.loro", SHOWN)
    async with Client(create_mcp_server(kb, profile="pov-read", **LOCKS[lock])) as client:
        tools = {t.name: t for t in await client.list_tools()}
        assert set(tools) == {"ikb_find", "ikb_clusters", "ikb_expand"} | ({"ikb_pov"} if lock != "reader" else set())
        offered = {p for t in tools.values() for p in t.input_schema["properties"]}
        assert offered <= {"query", "kinds", "limit", "lens", "page_size", "cluster_id", "detail", "place_id", "char_ids"}
        before = service.open_store(kb).head_frontier()
        for name in ("ikb_apply", "ikb_node", "ikb_retract", "ikb_check"):
            with pytest.raises(ToolError, match="Unknown tool"):
                await client.call_tool(name, {})
        assert service.open_store(kb).head_frontier() == before


async def test_a_pov_server_hides_scenes_its_character_does_not_know(tmp_path) -> None:
    kb = _kb(tmp_path / "kb.loro", SHOWN, HIDDEN)
    async with Client(create_mcp_server(kb, profile="pov-read", **LOCKS["pov"])) as client:
        hidden = await _call(client, "ikb_pov", {"place_id": "p:unseen_lair"})
        assert hidden == await _call(client, "ikb_pov", {"place_id": "p:not_in_the_story"})
        assert "Ann meets Bo" in await _call(client, "ikb_pov", {"place_id": "p:hall", "char_ids": ["c:bo"]})
    # The author's own tools may still stage a first meeting.
    async with Client(create_mcp_server(kb)) as client:
        staged = await _call(client, "ikb_pov", {"char_id": "c:ann", "place_id": "p:unseen_lair"})
        assert "UNSEEN lair" in staged


@pytest.mark.parametrize("lock", LOCKS)
async def test_page_and_rating_hold_on_every_locked_tool(tmp_path, lock) -> None:
    rated = """
:: e:rated [Event committed] {"summary":"GRAPHIC scene","content_rating":"explicit","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:ann"],"spans":[{"doc_id":"ch1.md","quote":"GRAPHIC quote"}]}
:: f:rated [Fact committed] {"text":"GRAPHIC fact","observable_sign":"GRAPHIC sign","content_rating":"mature"}
:: f:rated_secret [Fact committed] {"text":"GRAPHIC secret","observable_sign":"GRAPHIC sign","content_rating":"mature","visibility":"secret"}
f:rated -about-> p:hall ^about_rated [committed] {}
reader_knows(f:rated, 3, reliable) ^r_rated [committed] {"framing":"GRAPHIC framing","content_rating":"mature"}
"""
    kb = _kb(tmp_path / "kb.loro", SHOWN, HIDDEN, rated)
    open_view = "".join(await _everything(create_mcp_server(kb, profile="pov-read", **LOCKS[lock])))
    capped = "".join(
        await _everything(create_mcp_server(kb, profile="pov-read", max_content_rating="teen", **LOCKS[lock]))
    )
    assert "GRAPHIC" in open_view and "GRAPHIC" not in capped and "e:rated" in capped
    later = "".join(await _everything(create_mcp_server(kb, profile="pov-read", **{**LOCKS[lock], **({"lock_story": 60} if lock == "pov_story" else {"lock_page": 60})})))
    assert "Bo kills Ann" in later and "Bo kills Ann" not in open_view


async def test_a_broken_store_is_not_explained_to_a_locked_caller(tmp_path) -> None:
    kb = _kb(tmp_path / "secret-project.loro", SHOWN)
    async with Client(create_mcp_server(kb, profile="pov-read", **LOCKS["pov"])) as client:
        kb.write_bytes(b"not a store")
        for name, args in CALLS:
            assert "secret-project" not in await _call(client, name, args)
        kb.unlink()
        answer = await _call(client, "ikb_find", {"query": "Ann"})
        assert "secret-project" not in answer and '"ok": false' in answer


@pytest.mark.parametrize(
    ("options", "says"),
    [
        ({"profile": "pov-read"}, "lock mode"),
        ({"profile": "pov-read", "lock_mode": "pov"}, "needs a character"),
        ({"profile": "pov-read", "lock_mode": "reader"}, "needs a page"),
        ({"profile": "pov-read", "lock_mode": "reader", "lock_page": 3, "lock_pov": "c:ann"}, "no character"),
        ({"profile": "pov-read", "lock_mode": "reader", "lock_page": 3, "lock_story": 3}, "story"),
        ({"profile": "pov-read", "lock_mode": "pov", "lock_pov": "c:ann", "include_quotes": True}, "never quotes"),
        ({"profile": "pov-read", "lock_mode": "pov", "lock_pov": "c:nobody"}, "No committed character"),
        ({"profile": "pov-read", **LOCKS["pov"], "root_dir": "."}, "reads no prose"),
        ({"profile": "compact", "lock_mode": "pov", "lock_pov": "c:ann"}, "would not hold"),
        ({"profile": "compact", "lock_story": 3}, "would not hold"),
        ({"profile": "full", "max_content_rating": "teen"}, "would not hold"),
        ({"profile": "everything"}, "Unknown profile"),
    ],
)
def test_a_server_whose_lock_would_not_hold_does_not_start(tmp_path, options, says) -> None:
    with pytest.raises(IcebergServiceError, match=says) as refused:
        create_mcp_server(_kb(tmp_path / "kb.loro", SHOWN), **options)
    assert refused.value.advice


async def test_open_profiles_nest_and_take_no_author_trust(tmp_path, monkeypatch) -> None:
    monkeypatch.setenv("IKB_TRUST_MODE", "author")
    kb = _kb(tmp_path / "kb.loro", SHOWN)
    names = {}
    for profile in ("compact", "author", "full"):
        async with Client(create_mcp_server(kb, profile=profile)) as client:
            names[profile] = {t.name for t in await client.list_tools()}
            node = {"node_id": "c:cy", "kind": "Char", "updates": {"name": "Cy", "provenance": "author_stated"}}
            refused = (await client.call_tool("ikb_node", node)).structured_content
            assert refused["new_errors"][0]["code"] == "provenance-above-ceiling" and refused["advice"]
    assert len(names["compact"]) == 8 and names["compact"] < names["author"] < names["full"]
    async with Client(create_mcp_server(kb)) as client:
        assert {t.name for t in await client.list_tools()} == names["compact"]


async def test_verify_spans_reads_only_the_folder_the_server_was_given(tmp_path) -> None:
    (tmp_path / "book").mkdir()
    (tmp_path / "book" / "ch1.md").write_text("Ann met Bo.\n")
    (tmp_path / "outside.md").write_text("OUTSIDE text\n")
    kb = _kb(tmp_path / "kb.loro", SHOWN, ':: f:x [Fact committed] {"text":"x","spans":[{"doc_id":"../outside.md","quote":"OUTSIDE"}]}')
    async with Client(create_mcp_server(kb, root_dir=tmp_path / "book")) as client:
        schema = next(t for t in await client.list_tools() if t.name == "ikb_verify_spans").input_schema
        assert "root" not in schema["properties"]
        found = (await client.call_tool("ikb_verify_spans", {})).structured_content
        assert found["counts"]["clean"] == 1 and found["findings"][0]["reason"] == "outside_root"
    async with Client(create_mcp_server(kb)) as client:
        refused = (await client.call_tool("ikb_verify_spans", {})).structured_content
        assert refused["ok"] is False and "texts" in refused["advice"]
        given = {"texts": {"ch1.md": "Ann met Bo."}, "doc_ids": ["ch1.md"]}
        assert (await client.call_tool("ikb_verify_spans", given)).structured_content["ok"] is True


async def test_the_command_line_starts_a_locked_server(tmp_path) -> None:
    kb = _kb(tmp_path / "kb.loro", SHOWN, HIDDEN)
    args = ["-m", "iceberg.cli", "--kb", str(kb), "mcp", "--profile", "pov-read"]
    lock = ["--lock-mode", "reader", "--lock-page", "5"]
    async with Client(StdioTransport(sys.executable, [*args, *lock], env=dict(os.environ))) as client:
        assert "ikb_pov" not in {t.name for t in await client.list_tools()}
        assert "UNSEEN" not in await _call(client, "ikb_find", {"query": "UNSEEN Bo"})
    unlocked = subprocess.run([sys.executable, *args], capture_output=True, text=True, check=False)
    assert unlocked.returncode == 1 and "--lock-mode" in unlocked.stderr and unlocked.stdout == ""


async def test_service_errors_do_not_name_cli_flags_over_mcp(tmp_path) -> None:
    kb = _kb(tmp_path / "kb.loro", SHOWN)
    async with Client(create_mcp_server(kb, profile="full")) as client:
        pov_err = (await client.call_tool("ikb_pov", {"char_id": "c:bo", "char_ids": ["c:ann"]})).structured_content
        assert pov_err["ok"] is False and pov_err["advice"]
        assert "--place" not in pov_err["error"] and "--chars" not in pov_err["error"]

        kind_err = (await client.call_tool("ikb_node", {"node_id": "c:new", "updates": {"name": "New"}})).structured_content
        assert kind_err["ok"] is False and kind_err["advice"]
        assert "--kind" not in kind_err["error"] and "--kind" not in kind_err["advice"]

        span_err = (await client.call_tool("ikb_node", {"node_id": "c:ann", "quote": "Ann spoke."})).structured_content
        assert span_err["ok"] is False and span_err["advice"]
        assert "--doc" not in span_err["error"] and "--quote" not in span_err["error"]
        assert "--doc" not in span_err["advice"]
