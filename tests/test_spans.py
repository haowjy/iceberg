"""Prose <-> KB links: span checks, stamps, splices, rename preview and the agency gate."""

from __future__ import annotations

import hashlib
import json
import os
import threading
from concurrent.futures import ThreadPoolExecutor

import pytest

from iceberg import cli, service, spans
from iceberg.ops import AssertEdgeOp, RecordDeliveryOp, UpsertNodeOp, WriteOpBatch
from iceberg.schema import (
    Char,
    CommitContext,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    SourceSpan,
)
from iceberg.spans import agency_hash, preview_entity_rename
from iceberg.store import LoroKBStore, MemoryKBStore

AUTHOR = CommitContext(
    max_provenance="author_stated", allow_trust_override=True, allow_anachrony_exemption=True
)
CH1 = "# One\n\nMara crossed the red bridge at dawn. Nobody saw her.\n\nThe bell rang twice.\n"


def _sha(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


def _commit(store, *records, ctx=AUTHOR):
    ops = []
    for r in records:
        if isinstance(r, EdgeAssertion):
            ops.append(AssertEdgeOp(edge=r))
        elif isinstance(r, DeliveryRecord):
            ops.append(RecordDeliveryOp(delivery=r))
        else:
            ops.append(UpsertNodeOp(node=r))
    result = store.commit(WriteOpBatch(ops=tuple(ops)), ctx)
    assert result.ok, result.validation


def _fact(rid: str, *spans: SourceSpan, **kw) -> Fact:
    return Fact(id=rid, text="t", spans=spans, **kw)


def _span(text: str, part: str, doc: str = "ch1.md", **kw) -> SourceSpan:
    at = text.index(part)
    return SourceSpan(doc_id=doc, start=at, end=at + len(part), quote=part, sha256=_sha(part), **kw)


def _one(texts, span, **kw):
    """Status, reason and full result for a KB that holds one span."""
    store = MemoryKBStore()
    _commit(store, _fact("f:1", span))
    res = service.verify_spans(store, texts=texts, **kw)
    row = (res["findings"] or [{"status": "clean", "reason": ""}])[0]
    assert res["ok"] == (row["status"] == "clean")
    return row["status"], row["reason"], row if res["findings"] else res


@pytest.fixture
def book(tmp_path):
    root = tmp_path / "book"
    root.mkdir()
    (root / "ch1.md").write_bytes(CH1.encode())
    (root / "ch2.md").write_bytes(b"Ann waited.\n")
    return root


@pytest.fixture
def kb(tmp_path):
    return LoroKBStore(tmp_path / ".iceberg" / "main.loro")


# --- verify-spans ----------------------------------------------------------
def test_drift_names_the_dependents_and_shows_the_edit():
    store = MemoryKBStore()
    _commit(
        store,
        _fact("f:1", _span(CH1, "Mara crossed the red bridge at dawn.")),
        Event(id="e:1", summary="later", t_story=1),
        Event(id="e:2", summary="after", t_story=2),
        EdgeAssertion(id="^a", src="e:1", rel="depends_on", dst="f:1"),
        EdgeAssertion(id="^b", src="e:2", rel="depends_on", dst="e:1"),
    )
    assert service.verify_spans(store, texts={"ch1.md": CH1})["ok"]
    res = service.verify_spans(store, texts={"ch1.md": CH1.replace("red bridge", "blue bridge")})
    row = res["findings"][0]
    assert not res["ok"] and res["counts"]["drifted"] == 1
    assert row["affected_dependents"] == ["e:1", "e:2"] and not row["dependents_truncated"]
    assert "-Mara crossed the red bridge at dawn." in row["diff"]
    assert "+Mara crossed the blue bridge at dawn." in row["diff"]


def test_moved_passage_is_clean_and_gets_new_offsets():
    span = _span(CH1, "The bell rang twice.")
    status, _, res = _one({"ch1.md": "New opening.\n\n" + CH1}, span)
    assert status == "clean"
    anchor = res["anchor_suggestions"][0]["suggested_anchor"]
    assert anchor == {"start": span.start + 14, "end": span.end + 14, "sha256": span.sha256}
    # Of two copies, the one nearest the old offsets.
    twice = "The bell rang twice.\n\n" + CH1
    anchor = _one({"ch1.md": twice}, span)[2]["anchor_suggestions"][0]["suggested_anchor"]
    assert anchor["start"] == span.start + 22


@pytest.mark.parametrize(
    ("text", "span", "expected"),
    [
        ("gone", {"doc_id": "other.md", "quote": "x"}, ("orphaned", "doc_missing")),
        (CH1, {"quote": "The bell rang twice."}, ("clean", "")),
        (CH1, {"quote": "The bell rang thrice."}, ("drifted", "text_changed")),
        (CH1, {"quote": "Dragons ate every last sailor."}, ("orphaned", "quote_missing")),
        ("No. Yes. No.", {"quote": "No."}, ("unverifiable", "quote_not_unique")),
        ("aaa", {"quote": "aa"}, ("unverifiable", "quote_not_unique")),
        ("abc", {"start": 0, "end": 2}, ("unverifiable", "no_quote_or_hash")),
        ("abc", {"cursor_start": "a", "cursor_end": "b"}, ("unverifiable", "no_offsets_or_quote")),
        # Python would clamp this slice to a matching "abc".
        ("abc", {"start": 0, "end": 99, "sha256": _sha("abc")}, ("drifted", "out_of_range")),
        ("abc", {"start": 0, "end": 3, "quote": "abc", "sha256": "0"}, ("drifted", "quote_hash_mismatch")),
        ("abc", {"quote": "abc", "sha256": "0"}, ("drifted", "quote_hash_mismatch")),
        ("一二。三四五六。", {"quote": "三四九六。"}, ("orphaned", "quote_missing")),
        ("他走进红色的房子。", {"quote": "他走进蓝色的房子。"}, ("drifted", "text_changed")),
        ("🙂 hi", {"start": 2, "end": 4, "quote": "hi"}, ("clean", "")),
    ],
)
def test_flat_statuses(text, span, expected):
    assert _one({"ch1.md": text}, SourceSpan(**{"doc_id": "ch1.md", **span}))[:2] == expected


@pytest.mark.parametrize(
    ("span", "expected"),
    [
        ({"start": 3, "end": 5, "quote": "hi"}, ("clean", "")),
        ({"start": 0, "end": 2, "quote": "🙂"}, ("clean", "")),
        ({"start": 1, "end": 5, "quote": "hi"}, ("clean", "")),
        ({"start": 1, "end": 2, "sha256": "0"}, ("drifted", "split_surrogate")),
        ({"start": 0, "end": 1, "sha256": "0"}, ("drifted", "split_surrogate")),
        ({"start": 3, "end": 6, "sha256": "0"}, ("drifted", "out_of_range")),
        ({"block_id": "b2", "quote": "hi"}, ("orphaned", "block_missing")),
    ],
)
@pytest.mark.parametrize("key", ["doc:b1", "b1"])
def test_flow_blocks_use_utf16_offsets(key, span, expected):
    status, reason, row = _one({key: "🙂 hi"}, SourceSpan(**{"doc_id": "doc", "block_id": "b1", **span}))
    assert (status, reason) == expected
    if span == {"start": 1, "end": 5, "quote": "hi"}:
        assert row["anchor_suggestions"][0]["suggested_anchor"]["start"] == 3


def test_texts_with_unpaired_surrogates_are_refused():
    with pytest.raises(service.IcebergServiceError, match="surrogate"):
        service.verify_spans(MemoryKBStore(), texts={"a.md": "\ud83d"})


@pytest.mark.parametrize("kw", [{}, {"root": ".", "texts": {}}])
def test_exactly_one_prose_source(kw):
    with pytest.raises(service.IcebergServiceError, match="exactly one"):
        service.verify_spans(MemoryKBStore(), **kw)


def test_texts_mode_opens_no_file(book, monkeypatch):
    monkeypatch.chdir(book)
    assert _one({"x.md": "abc"}, SourceSpan(doc_id="ch1.md", quote="Mara"))[:2] == ("orphaned", "doc_missing")


def test_tentative_replacement_does_not_hide_a_committed_span():
    store = MemoryKBStore()
    _commit(store, _fact("f:1", SourceSpan(doc_id="ch1.md", quote="Lost words entirely.")))
    _commit(store, _fact("f:2", supersedes="f:1", canon_status="tentative"), ctx=CommitContext())
    assert [f["record_id"] for f in service.verify_spans(store, texts={"ch1.md": CH1})["findings"]] == ["f:1"]
    _commit(store, _fact("f:2", supersedes="f:1"))
    assert service.verify_spans(store, texts={"ch1.md": CH1})["ok"]


def _escapes(book) -> list[str]:
    outside = book.parent / "secret.md"
    outside.write_text("secret plans")
    (book / "link.md").symlink_to(outside)
    (book / "dir").symlink_to(book.parent)
    (book / ".hidden").mkdir()
    (book / ".hidden" / "x.md").write_text("secret plans")
    (book / "alias.md").symlink_to(book / ".hidden" / "x.md")
    return [
        "../secret.md", str(outside), str(book / "ch1.md"), "link.md", "dir/secret.md",
        "sub/../../secret.md", ".hidden/x.md", "alias.md", "a\0b.md",
    ]


def test_reads_and_writes_stay_inside_the_root(book):
    for doc in _escapes(book):
        store = MemoryKBStore()
        _commit(store, _fact("f:1", SourceSpan(doc_id=doc, start=0, end=12, sha256="0", quote="secret pl4ns")))
        row = service.verify_spans(store, root=book, report_untracked=True)
        assert (row["findings"][0]["status"], row["findings"][0]["reason"]) == ("orphaned", "outside_root"), doc
        assert "secret plans" not in json.dumps(row)
        edit = {"doc_id": doc, "start": 0, "end": 6, "expected_old": "secret", "new_text": "public"}
        with pytest.raises(service.IcebergValidationError) as err:
            service.splice_prose([edit], root=book)
        assert err.value.payload["errors"][0]["reason"] == "outside_root"
    assert (book.parent / "secret.md").read_text() == "secret plans"
    assert (book / ".hidden" / "x.md").read_text() == "secret plans"


def test_untracked_lists_only_unlinked_paragraphs(book):
    store = MemoryKBStore()
    _commit(store, _fact("f:1", SourceSpan(doc_id="./ch1.md", quote="Mara crossed the green bridge at dawn.")))
    res = service.verify_spans(store, root=book, report_untracked=True)
    assert res["counts"]["drifted"] == 1
    assert [(u["doc_id"], u["preview"]) for u in res["untracked"]] == [
        ("ch1.md", "The bell rang twice."),
        ("ch2.md", "Ann waited."),
    ]
    scoped = service.verify_spans(store, root=book, report_untracked=True, doc_ids=["ch2.md"])
    assert scoped["ok"] and len(scoped["untracked"]) == 1
    with pytest.raises(service.IcebergServiceError, match="No prose"):
        service.verify_spans(store, root=book, doc_ids=["ch9.md"])


# --- stamps ----------------------------------------------------------------
def test_stamps_fail_closed_and_never_vouch_for_a_span(book, kb):
    _commit(kb, _fact("f:1", _span(CH1, "The bell rang twice.")))

    def gaps(**kw):
        res = service.verify_spans(kb, root=book, check_coverage=True, **kw)
        assert res["ok"] == (not res["findings"] and not res["coverage"]["gaps"])
        return {g["doc_id"]: g["reason"] for g in res["coverage"]["gaps"]}

    assert gaps() == {"ch1.md": "never_stamped", "ch2.md": "never_stamped"}
    assert gaps(update_stamps=True) == {}
    path = kb.path.parent / "stamps.json"
    row = json.loads(path.read_text())["main"][0]
    record = kb.raw_maps("main")["nodes"]["f:1"]
    framed = json.dumps(["ch1.md", None, _sha(CH1), [_sha(record)]], separators=(",", ":"), ensure_ascii=False)
    assert row == {"doc_id": "ch1.md", "block_id": None, "stamp": _sha(framed)}

    _commit(kb, _fact("f:1", _span(CH1, "The bell rang twice."), visibility="secret"))
    assert gaps() == {"ch1.md": "stale"}
    assert gaps(update_stamps=True) == {}

    (book / "ch1.md").write_text(CH1.replace("twice", "once"))
    assert gaps() == {"ch1.md": "stale"}
    # A drifted document cannot be stamped as good.
    assert gaps(update_stamps=True) == {"ch1.md": "never_stamped"}
    (book / "ch1.md").write_text(CH1)
    assert gaps(update_stamps=True, doc_ids=["ch1.md"]) == {}
    assert gaps() == {}
    (book / "ch2.md").unlink()
    assert gaps() == {"ch2.md": "prose_missing"}
    path.write_text("{broken")
    assert gaps() == {"ch1.md": "never_stamped"}


def test_concurrent_stamp_updates_keep_both_branches(book, kb, monkeypatch):
    kb.create_branch("draft")
    _meet_before_writing(monkeypatch)
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(lambda b: service.verify_spans(kb, root=book, branch=b, update_stamps=True), ("main", "draft")))
    assert set(json.loads((kb.path.parent / "stamps.json").read_text())) == {"main", "draft"}


# --- splice ----------------------------------------------------------------
def _edit(text: str, old: str, new: str, doc: str = "ch1.md") -> dict:
    at = text.index(old)
    return {"doc_id": doc, "start": at, "end": at + len(old), "expected_old": old, "new_text": new}


def test_splice_keeps_every_byte_outside_the_edit(book):
    text = "\ufeffOne 🙂.\r\n\r\nTwo é two.\r\nThree.\u2028 end\r\n"
    (book / "ch1.md").write_bytes(text.encode())
    os.chmod(book / "ch1.md", 0o640)
    edits = [_edit(text, "Three", "3\n4"), _edit(text, "🙂", ":)"), _edit(text, "Two", "2")]
    res = service.splice_prose(edits, root=book)
    want = text.replace("Three", "3\r\n4").replace("🙂", ":)").replace("Two", "2").encode()
    assert (book / "ch1.md").read_bytes() == want
    assert (book / "ch1.md").stat().st_mode & 0o777 == 0o640
    assert res["patched_docs"]["ch1.md"] == {
        "edits": 3,
        "sha256_before": hashlib.sha256(text.encode()).hexdigest(),
        "sha256_after": hashlib.sha256(want).hexdigest(),
    }
    assert res["preserved_hashes"] == {"ch2.md": hashlib.sha256(b"Ann waited.\n").hexdigest()}
    assert sorted(p.name for p in book.iterdir()) == ["ch1.md", "ch2.md"]


GOOD = _edit("Ann waited.\n", "Ann", "Eve", "ch2.md")


@pytest.mark.parametrize(
    ("bad", "reason"),
    [
        ([_edit(CH1, "bell", "gong") | {"start": 1}], "stale"),
        ([_edit(CH1, "bell", "bell")], "no_op"),
        ([_edit(CH1, "bell", "\ud83d")], "invalid_edit"),
        ([_edit(CH1, "bell", "gong") | {"end": 9999}], "out_of_range"),
        ([_edit(CH1, "bell", "gong") | {"start": -4}], "out_of_range"),
        ([_edit(CH1, "bell", "gong") | {"start": "1"}], "invalid_edit"),
        ([_edit(CH1, "The bell", "A"), _edit(CH1, "bell rang", "B")], "overlap"),
        # Two spellings of one file must not be patched as two files.
        ([_edit(CH1, "The bell", "A"), _edit(CH1, "bell rang", "B", "./ch1.md")], "overlap"),
        ([_edit(CH1, "", "A"), _edit(CH1, "", "B")], "overlap"),
        ([_edit(CH1, "bell", "gong", "ch9.md")], "doc_missing"),
    ],
)
def test_one_bad_edit_writes_nothing(book, bad, reason):
    before = {p.name: p.read_bytes() for p in book.iterdir()}
    with pytest.raises(service.IcebergValidationError) as err:
        service.splice_prose([GOOD, *bad], root=book)
    assert [e["reason"] for e in err.value.payload["errors"]] == [reason]
    assert {p.name: p.read_bytes() for p in book.iterdir()} == before


def test_failed_write_changes_no_file(book, monkeypatch):
    before = {p.name: p.read_bytes() for p in book.iterdir()}
    real, calls = os.fsync, []

    def fail_second(fd):
        calls.append(fd)
        if len(calls) == 2:
            raise OSError("disk full")
        real(fd)

    monkeypatch.setattr(os, "fsync", fail_second)
    with pytest.raises(service.IcebergServiceError, match="no file was changed: disk full"):
        service.splice_prose([GOOD, _edit(CH1, "bell", "gong")], root=book)
    assert {p.name: p.read_bytes() for p in book.iterdir()} == before


def _meet_before_writing(monkeypatch):
    """Hold each writer at the write until the other arrives, or until a lock has clearly kept it out."""
    real, both = spans._write_all, threading.Barrier(2)

    def meet(*args, **kw):
        try:
            both.wait(timeout=0.3)
        except threading.BrokenBarrierError:
            pass
        real(*args, **kw)

    monkeypatch.setattr(spans, "_write_all", meet)


def test_concurrent_splices_keep_both_edits(book, monkeypatch):
    (book / "ch1.md").write_text("abc")
    _meet_before_writing(monkeypatch)
    edits = [_edit("abc", old, "x") for old in "ab"]
    with ThreadPoolExecutor(2) as pool:
        assert all(r["ok"] for r in pool.map(lambda e: service.splice_prose([e], root=book), edits))
    assert (book / "ch1.md").read_text() == "xxc"


def test_a_splice_reads_the_prose_again_under_the_lock(book):
    source = spans.ProseSource(root=book)
    source.load("ch1.md")
    (book / "ch1.md").write_text(CH1 + "Added since.\n")
    spans.apply_splices(source, [_edit(CH1, "bell", "gong")])
    assert (book / "ch1.md").read_text() == CH1.replace("bell", "gong") + "Added since.\n"


@pytest.mark.parametrize("doc", ["ch1.md", "ch2.md"])
def test_an_outside_edit_during_a_splice_is_kept(book, monkeypatch, doc):
    before = {p.name: p.read_bytes() for p in book.iterdir()}
    real = os.fsync

    def save_elsewhere(fd):
        (book / doc).write_bytes(b"Saved by an editor.\n")
        real(fd)

    monkeypatch.setattr(os, "fsync", save_elsewhere)
    with pytest.raises(service.IcebergValidationError) as err:
        service.splice_prose([GOOD, _edit(CH1, "bell", "gong")], root=book)
    (error,) = err.value.payload["errors"]
    assert (error["doc_id"], error["reason"]) == (doc, "stale")
    assert {p.name: p.read_bytes() for p in book.iterdir()} == {**before, doc: b"Saved by an editor.\n"}


def _fail_replace(monkeypatch, *failing):
    real, calls = os.replace, []

    def replace(src, dst):
        calls.append(dst)
        if len(calls) in failing:
            raise OSError("disk error")
        real(src, dst)

    monkeypatch.setattr(os, "replace", replace)


def test_a_failed_swap_puts_the_other_files_back(book, monkeypatch):
    os.chmod(book / "ch1.md", 0o640)
    before = {p.name: p.read_bytes() for p in book.iterdir()}
    _fail_replace(monkeypatch, 2)
    with pytest.raises(service.IcebergServiceError, match="no file was changed: disk error"):
        service.splice_prose([GOOD, _edit(CH1, "bell", "gong")], root=book)
    assert {p.name: p.read_bytes() for p in book.iterdir()} == before
    assert (book / "ch1.md").stat().st_mode & 0o777 == 0o640


def test_a_file_that_cannot_be_put_back_is_named_with_its_old_text(book, monkeypatch):
    _fail_replace(monkeypatch, 2, 3)
    with pytest.raises(service.IcebergServiceError, match="disk error") as err:
        service.splice_prose([GOOD, _edit(CH1, "bell", "gong")], root=book)
    assert (book / "ch1.md").read_text() == CH1.replace("bell", "gong")
    assert (book / "ch2.md").read_text() == "Ann waited.\n"
    (saved,) = (p for p in book.iterdir() if p.name.startswith("."))
    assert saved.read_text() == CH1
    assert str(book / "ch1.md") in str(err.value) and str(saved) in str(err.value) and err.value.advice


def _fail_unlink(monkeypatch):
    def unlink(path, missing_ok=False):
        if path.exists():
            raise OSError("cleanup failed")

    monkeypatch.setattr(spans.Path, "unlink", unlink)


def test_a_copy_that_cannot_be_deleted_is_a_warning_on_a_splice_that_worked(book, monkeypatch, capsys):
    _fail_unlink(monkeypatch)
    res = service.splice_prose([GOOD], root=book)
    assert res["ok"] and (book / "ch2.md").read_text() == "Eve waited.\n"
    (saved,) = (p for p in book.iterdir() if p.name.startswith("."))
    (warning,) = res["warnings"]
    assert str(saved) in warning and "cleanup failed" in warning
    (book / "edits.json").write_text(json.dumps([_edit(CH1, "bell", "gong")]))
    with pytest.raises(SystemExit) as done:
        cli.main(["splice", "--root", str(book), "--edits", str(book / "edits.json")])
    assert done.value.code == 0
    out = capsys.readouterr()
    assert "Patched ch1.md" in out.out and "cleanup failed" in out.err


@pytest.mark.parametrize("failing", [(2,), (2, 3)], ids=["put back", "not put back"])
def test_failed_cleanup_does_not_hide_why_a_splice_failed(book, monkeypatch, failing):
    _fail_replace(monkeypatch, *failing)
    _fail_unlink(monkeypatch)
    with pytest.raises(service.IcebergServiceError, match="disk error") as err:
        service.splice_prose([GOOD, _edit(CH1, "bell", "gong")], root=book)
    kept = [p for p in book.iterdir() if p.name.startswith(".") and str(p) in str(err.value)]
    assert [p.read_text() for p in kept] == ([CH1] if len(failing) == 2 else [])


def test_splice_refuses_other_file_types_and_serves_texts(book):
    (book / "run.py").write_text("bell")
    with pytest.raises(service.IcebergValidationError) as err:
        service.splice_prose([_edit("bell", "bell", "gong", "run.py")], root=book)
    assert err.value.payload["errors"][0]["reason"] == "not_markdown"
    texts = {"a": "one two", "b": "x"}
    res = service.splice_prose([_edit("one two", "two", "2", "a")], texts=texts)
    assert res["texts"] == {"a": "one 2"} and res["preserved_hashes"] == {"b": _sha("x")}
    assert texts["a"] == "one two"


def test_rename_touches_whole_words_only():
    text = "Ann's Annex. _Ann_, JoAnn, Ann\u0301 and Ann."
    res = preview_entity_rename({"a": text}, "Ann", "Eve")
    out = service.splice_prose(res["edits"], texts={"a": text})["texts"]["a"]
    assert out == "Eve's Annex. _Eve_, JoAnn, Ann\u0301 and Eve."
    assert len(res["embedded"]) == 3
    decomposed = "Jose\u0301 left."
    assert preview_entity_rename({"a": decomposed}, "José", "Ana")["edits"][0]["expected_old"] == "Jose\u0301"
    assert len(preview_entity_rename({"a": "李明说。"}, "李明", "王五")["embedded"]) == 1


# --- verify-agency ---------------------------------------------------------
LINE = '"I will not go," said Mira.'
PROSE = f"Rain.\n\n{LINE}\n"
SPAN = _span(PROSE, LINE)
KEY = f"ch1.md:{SPAN.start}:{SPAN.end}"
LOCK = {KEY: agency_hash("k:mira", "c:mira", KEY, LINE)}


def _agency(*, locks=None, spans=(SPAN,), text=PROSE, speech="I will not go", **constraint):
    store = MemoryKBStore()
    fields = {"layer": "contract", "rigor": "hard", "forbids_tags": ("speak_for:c:mira",), **constraint}
    _commit(
        store,
        Char(id="c:mira", name="Mira"),
        Char(id="c:bo", name="Bo"),
        Event(id="e:1", summary="refusal", t_story=1, actors=("c:mira",)),
        DeliveryRecord(
            id="^d1", recipient_id="c:bo", event_id="e:1", channel="audible_speech", summary="s",
            speech=speech, t_story=1, spans=spans,
        ),
        Constraint(id="k:mira", name="Mira is the player's", statement="s", locked_hashes=locks or {}, **fields),
    )
    res = service.verify_agency(store, texts={"ch1.md": text})
    return res["ok"], [c["status"] for row in res["locks"] for c in row["checks"]], res


def test_agency_hash_contract():
    raw = f"k:mira\0c:mira\0{KEY}\0{LINE}"
    assert LOCK[KEY] == _sha(raw)
    ok, statuses, res = _agency(locks=LOCK)
    assert ok and statuses == ["confirmed"] and res["locks"][0]["live_hashes"] == LOCK


@pytest.mark.parametrize(
    ("kw", "statuses"),
    [
        ({}, ["unconfirmed"]),
        ({"locks": LOCK, "text": PROSE.replace("not", "nod")}, ["changed"]),
        ({"locks": LOCK, "text": "Rain."}, ["unlocatable"]),
        ({"spans": ()}, ["no_span"]),
        ({"spans": (SourceSpan(doc_id="ch1.md", quote=LINE),)}, ["unlocatable"]),
        # The span an author confirmed was dropped from the record.
        ({"locks": LOCK, "spans": ()}, ["no_span", "unlinked_lock"]),
        ({"locks": LOCK, "speech": None}, ["unlinked_lock"]),
        ({"speech": None}, ["nothing_to_check"]),
        ({"forbids_tags": ("speak_for:c:nobody",)}, ["nothing_to_check"]),
    ],
)
def test_agency_fails_closed(kw, statuses):
    ok, got, _ = _agency(**kw)
    assert not ok and got == statuses


def test_agency_reports_constraints_it_does_not_enforce():
    ok, statuses, res = _agency(rigor="soft")
    assert ok and not statuses
    assert res["ignored_constraints"][0]["reason"] == "not_a_hard_contract"


def test_agency_checks_tagged_and_tentative_events():
    store = MemoryKBStore()
    _commit(
        store,
        Char(id="c:mira", name="Mira"),
        Constraint(id="k:mira", name="n", statement="s", layer="contract", forbids_tags=("speak_for:c:mira",)),
        Event(id="e:1", summary="s", tags=("speak_for:c:mira",), canon_status="tentative"),
    )
    res = service.verify_agency(store, texts={})
    assert not res["ok"] and res["locks"][0]["checks"][0]["status"] == "no_span"


def test_a_committed_tagged_event_is_locked_end_to_end(tmp_path):
    law = Constraint(id="k:mira", name="n", statement="s", layer="contract", forbids_tags=("speak_for:c:mira",))
    with LoroKBStore(tmp_path / "main.loro") as store:

        def agency(text=PROSE):
            res = service.verify_agency(store, texts={"ch1.md": text})
            (row,) = res["locks"]
            return res["ok"], [c["status"] for c in row["checks"]], row["live_hashes"]

        _commit(store, Char(id="c:mira", name="Mira"), law)
        event = Event(id="e:1", summary="s", tags=("speak_for:c:mira",), spans=(SPAN,))
        _commit(store, event, ctx=CommitContext())
        assert store.snapshot().nodes["e:1"].canon_status == "committed"
        ok, statuses, hashes = agency()
        assert not ok and statuses == ["unconfirmed"]
        _commit(store, law.model_copy(update={"locked_hashes": hashes}))
        assert agency()[:2] == (True, ["confirmed"])
        assert agency(PROSE.replace("not", "nod"))[:2] == (False, ["changed"])


def test_superseding_an_event_keeps_its_speech_in_the_gate():
    store = MemoryKBStore()
    _commit(
        store,
        Char(id="c:mira", name="Mira"),
        Constraint(id="k:mira", name="n", statement="s", layer="contract", forbids_tags=("speak_for:c:mira",)),
        Event(id="e:1", summary="s", actors=("c:mira",)),
        DeliveryRecord(
            id="^d1", recipient_id="c:mira", event_id="e:1", channel="audible_speech", summary="s",
            speech="No", spans=(SPAN,),
        ),
    )
    _commit(store, Event(id="e:2", summary="s", supersedes="e:1"), ctx=CommitContext())
    res = service.verify_agency(store, texts={"ch1.md": PROSE})
    assert not res["ok"] and res["locks"][0]["checks"][0]["status"] == "unconfirmed"


# --- CLI -------------------------------------------------------------------
def test_cli_round_trip(book, kb, capsys, monkeypatch):
    def run(*argv: str) -> tuple[int, str]:
        with pytest.raises(SystemExit) as stop:
            cli.main(["--kb", str(kb.path), *argv])
        return stop.value.code, capsys.readouterr().out

    _commit(kb, _fact("f:1", _span(CH1, "The bell rang twice.")))
    monkeypatch.chdir(book)
    assert run("verify-spans", "--update-stamps", "--check-coverage")[0] == 0
    code, out = run("rename-preview", "Ann", "Eve", "--json")
    (book.parent / "edits.json").write_text(out)
    assert code == 0 and run("splice", "--edits", str(book.parent / "edits.json"))[0] == 0
    assert (book / "ch2.md").read_text() == "Eve waited.\n"
    code, out = run("splice", "--edits", str(book.parent / "edits.json"), "--json")
    assert code == 2 and json.loads(out)["errors"][0]["reason"] == "stale"
    (book / "ch1.md").write_text(CH1.replace("bell rang", "gong rang"))
    code, out = run("verify-spans", "--check-coverage")
    assert code == 2 and "+The gong rang twice." in out and "coverage gap (stale): ch2.md" in out
    assert run("verify-agency")[0] == 0
