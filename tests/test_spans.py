"""Prose <-> KB links: span checks, and the writer that changes several files or none."""

from __future__ import annotations

import hashlib
import json
import os

import pytest

from iceberg import service
from iceberg.ops import AssertEdgeOp, RecordDeliveryOp, UpsertNodeOp, WriteOpBatch
from iceberg.schema import (
    CommitContext,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    SourceSpan,
)
from iceberg.store_loro import MemoryKBStore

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


def test_reads_stay_inside_the_root(book):
    for doc in _escapes(book):
        store = MemoryKBStore()
        _commit(store, _fact("f:1", SourceSpan(doc_id=doc, start=0, end=12, sha256="0", quote="secret pl4ns")))
        row = service.verify_spans(store, root=book, report_untracked=True)
        assert (row["findings"][0]["status"], row["findings"][0]["reason"]) == ("orphaned", "outside_root"), doc
        assert "secret plans" not in json.dumps(row)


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


# --- writing ---------------------------------------------------------------
@pytest.fixture
def notes(tmp_path):
    """Two files that `fmt` rewrites, and what they hold before and after."""
    (tmp_path / "a.ikb").write_text(':: c:a [Char committed] {"name": "Ann"}\n')
    (tmp_path / "b.ikb").write_text(':: c:b [Char committed] {"name": "Bo"}\n')
    os.chmod(tmp_path / "a.ikb", 0o640)
    return tmp_path


def _files(root):
    return {p.name: p.read_text() for p in root.iterdir()}


def _fail_replace(monkeypatch, *failing):
    real, calls = os.replace, []

    def replace(src, dst):
        calls.append(dst)
        if len(calls) in failing:
            raise OSError("disk error")
        real(src, dst)

    monkeypatch.setattr(os, "replace", replace)


def test_a_write_keeps_the_mode_and_leaves_no_temporary_file(notes):
    assert service.format_files(root=notes)["changed"] == ["a.ikb", "b.ikb"]
    assert _files(notes)["a.ikb"] == ':: c:a [Char committed] {"name":"Ann"}\n'
    assert sorted(_files(notes)) == ["a.ikb", "b.ikb"]
    assert (notes / "a.ikb").stat().st_mode & 0o777 == 0o640


def test_a_failed_swap_puts_the_other_files_back(notes, monkeypatch):
    before = _files(notes)
    _fail_replace(monkeypatch, 2)
    with pytest.raises(OSError, match="disk error"):
        service.format_files(root=notes)
    assert _files(notes) == before
    assert (notes / "a.ikb").stat().st_mode & 0o777 == 0o640


def test_a_file_that_cannot_be_put_back_is_named_with_its_old_text(notes, monkeypatch):
    before = _files(notes)
    _fail_replace(monkeypatch, 2, 3)
    with pytest.raises(service.IcebergServiceError, match="disk error") as err:
        service.format_files(root=notes)
    (saved,) = (p for p in notes.iterdir() if p.name.startswith("."))
    assert saved.read_text() == before["a.ikb"] and _files(notes)["b.ikb"] == before["b.ikb"]
    assert str(notes / "a.ikb") in str(err.value) and str(saved) in str(err.value) and err.value.advice


def test_an_outside_edit_during_a_write_is_kept(notes, monkeypatch):
    before, real = _files(notes), os.fsync

    def save_elsewhere(fd):
        (notes / "b.ikb").write_text("# Saved by an editor.\n")
        real(fd)

    monkeypatch.setattr(os, "fsync", save_elsewhere)
    with pytest.raises(service.IcebergServiceError, match="b.ikb was saved by something else"):
        service.format_files(root=notes)
    assert _files(notes) == {**before, "b.ikb": "# Saved by an editor.\n"}
