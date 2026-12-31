"""Where the quotes on records are in the live prose.

Prose comes from a `ProseSource`: a root directory, or an in-memory mapping that reads no files.
Flat documents use code-point offsets into the raw text (`\\r` and a BOM count); Flow blocks
(`block_id` set) use UTF-16 code units, as `rust/iceberg-core` does.
"""

from __future__ import annotations

import difflib
import hashlib
import os
from collections import Counter, defaultdict
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass, field
from functools import cached_property
from pathlib import Path, PurePosixPath
from typing import Any, Literal

import regex

from . import slices
from .schema import QueryContext, Snapshot, SourceSpan
from .store import KBReader

SpanStatus = Literal["clean", "drifted", "orphaned", "unverifiable"]
MARKDOWN_SUFFIXES = frozenset({".md", ".markdown"})
MAX_CANDIDATES = 5
_MAX_DIFF_CHARS = 2000
# Share of a quote's words a passage must keep, in order, to count as the edited version of it.
_SAME_PASSAGE = 0.6

_TOKEN = regex.compile(r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Thai}\p{Lao}\p{Khmer}\p{Myanmar}]|\w+")
_SENTENCE_END = regex.compile(r"(?<=[.!?…][\"'”’»)]*)\s+|(?<=[。！？][」』”’]*)|\n+")


class SpanError(ValueError):
    """The request itself is unusable: bad root, bad texts, unknown document."""


def _sha(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def _utf16_len(text: str) -> int:
    return len(text.encode("utf-16-le")) // 2


# ---------------------------------------------------------------------------
# Prose sources
# ---------------------------------------------------------------------------
class _Prose:
    """One flat document or Flow block."""

    def __init__(self, text: str) -> None:
        self.text = text

    @cached_property
    def paragraphs(self) -> list[tuple[int, int]]:
        out: list[tuple[int, int]] = []
        pos, start, end = 0, None, 0
        for line in [*self.text.split("\n"), ""]:
            if line.strip():
                start = pos if start is None else start
                end = pos + len(line.rstrip())
            elif start is not None:
                out.append((start, end))
                start = None
            pos += len(line) + 1
        return out

    @cached_property
    def words(self) -> list[Counter[str]]:
        return [Counter(_tokens(self.text[a:b])) for a, b in self.paragraphs]

    def slice(self, start: int, end: int, *, utf16: bool) -> tuple[str | None, str]:
        """Return the exact text of a range, or None and why it has none. Never clamps."""
        if not utf16:
            return (self.text[start:end], "") if end <= len(self.text) else (None, "out_of_range")
        raw = self.text.encode("utf-16-le")
        if end * 2 > len(raw):
            return None, "out_of_range"
        try:
            return raw[start * 2 : end * 2].decode("utf-16-le"), ""
        except UnicodeDecodeError:
            return None, "split_surrogate"

    def find(self, quote: str) -> list[tuple[int, int]]:
        """Code-point ranges of the first few exact matches, overlapping ones included."""
        hits: list[tuple[int, int]] = []
        at = self.text.find(quote)
        while at >= 0 and len(hits) < MAX_CANDIDATES:
            hits.append((at, at + len(quote)))
            at = self.text.find(quote, at + 1)
        return hits

    def closest(self, quote: str, start: int) -> tuple[int, int]:
        """The copy of `quote`, which must be in the text, that begins nearest to `start`."""
        before = self.text.rfind(quote, 0, start + len(quote))
        after = self.text.find(quote, start)
        at = min((x for x in (before, after) if x >= 0), key=lambda x: abs(x - start))
        return at, at + len(quote)

    def nearest(self, quote: str) -> tuple[int, int] | None:
        """The passage that looks like an edited version of `quote`."""
        want = _tokens(quote)
        width = len(_Prose(quote).paragraphs)
        if not want or not width:
            return None
        counts = Counter(want)
        need = _SAME_PASSAGE * len(want)
        shared: list[tuple[int, int]] = []
        for i in range(len(self.paragraphs) - width + 1):
            window = self.words[i] if width == 1 else sum(self.words[i : i + width], Counter())
            n = sum(min(k, window.get(word, 0)) for word, k in counts.items())
            if n >= need:
                shared.append((n, i))
        best: tuple[float, float] = (need, 0.0)
        where = None
        # Word order is the slow part to compare, so compare it for the likeliest passages only.
        for _, i in sorted(shared, key=lambda x: (-x[0], x[1]))[:MAX_CANDIDATES]:
            at = (self.paragraphs[i][0], self.paragraphs[i + width - 1][1])
            match = difflib.SequenceMatcher(None, want, _tokens(self.text[slice(*at)]), autojunk=False)
            # Lone common words line up in any long paragraph; runs of two do not.
            score = (sum(b.size for b in match.get_matching_blocks() if b.size > 1), match.ratio())
            if score > best:
                best, where = score, at
        return where


def _tokens(text: str) -> list[str]:
    return _TOKEN.findall(text.casefold())


class ProseSource:
    """Live prose under a root directory, or a `texts` mapping keyed `doc_id` or `doc_id:block_id`.

    Text is read at most once per source, so make a new source for each request.
    """

    def __init__(self, *, root: str | Path | None = None, texts: Mapping[str, str] | None = None) -> None:
        if (root is None) == (texts is None):
            raise SpanError("Provide exactly one of root or texts")
        self.root: Path | None = None
        self.texts: Mapping[str, str] | None = texts
        self._loaded: dict[str, _Prose | str] = {}
        if root is not None:
            self.root = Path(root).resolve()
            if not self.root.is_dir():
                raise SpanError(f"Root is not a directory: {root}")
            return
        for key, text in texts.items():
            if not isinstance(key, str) or not isinstance(text, str):
                raise SpanError("texts must map document IDs to strings")
            try:
                f"{key}{text}".encode()
            except UnicodeEncodeError as exc:
                raise SpanError(f"texts[{key!r}] holds an unpaired surrogate") from exc

    def path(self, doc_id: str) -> Path | None:
        """The file a doc ID names, or None when it leaves the root or enters a hidden folder."""
        assert self.root is not None
        rel = PurePosixPath(doc_id)
        if rel.is_absolute() or any(part.startswith(".") for part in rel.parts):
            return None
        try:
            path = (self.root / rel).resolve()
        except (OSError, RuntimeError, ValueError):
            return None
        if not path.is_relative_to(self.root):
            return None
        if any(part.startswith(".") for part in path.relative_to(self.root).parts):
            return None
        return path

    def doc_key(self, doc_id: str) -> str:
        """One spelling per file: `./a.md` and an in-root symlink to `a.md` are both `a.md`."""
        path = self.path(doc_id) if self.root is not None else None
        return doc_id if path is None else path.relative_to(self.root).as_posix()

    def load(self, doc_id: str, block_id: str | None = None) -> _Prose | str:
        """The live prose, or the reason there is none."""
        if self.root is not None:
            prose = self._load_file(self.doc_key(doc_id))
            if block_id is not None and isinstance(prose, _Prose):
                return "block_missing"
            return prose
        key = self._text_key(doc_id, block_id)
        if key is None:
            return "doc_missing" if block_id is None else "block_missing"
        return self._loaded.setdefault(key, _Prose(self.texts[key]))

    def _text_key(self, doc_id: str, block_id: str | None) -> str | None:
        keys = (doc_id,) if block_id is None else (f"{doc_id}:{block_id}", block_id)
        return next((k for k in keys if k in self.texts), None)

    def _load_file(self, doc: str) -> _Prose | str:
        if doc not in self._loaded:
            path = self.path(doc)
            if path is None:
                return "outside_root"
            try:
                if not path.is_file():
                    return "doc_missing"
                self._loaded[doc] = _Prose(path.read_bytes().decode("utf-8"))
            except (OSError, UnicodeDecodeError):
                self._loaded[doc] = "unreadable"
        return self._loaded[doc]

    def documents(self, block_spans: Iterable[SourceSpan] = ()) -> list[str]:
        """Every flat document: visible Markdown under the root, or each text no block span uses."""
        if self.root is None:
            blocks = {self._text_key(s.doc_id, s.block_id) for s in block_spans}
            return sorted(k for k in self.texts if k not in blocks)
        found = set()
        for folder, dirs, files in os.walk(self.root):
            dirs[:] = [d for d in dirs if not d.startswith(".")]
            for name in files:
                rel = (Path(folder) / name).relative_to(self.root).as_posix()
                if Path(name).suffix.lower() in MARKDOWN_SUFFIXES and self.path(rel) is not None:
                    found.add(self.doc_key(rel))
        return sorted(found)


# ---------------------------------------------------------------------------
# verify-spans
# ---------------------------------------------------------------------------
@dataclass
class _Check:
    status: SpanStatus
    reason: str = ""
    ranges: list[tuple[int, int]] = field(default_factory=list)
    detail: dict[str, Any] = field(default_factory=dict)


def _anchor(text: str, at: tuple[int, int], *, utf16: bool) -> dict[str, Any]:
    start, end = at
    exact = text[start:end]
    if utf16:
        start = _utf16_len(text[:start])
        end = start + _utf16_len(exact)
    return {"start": start, "end": end, "sha256": _sha(exact)}


def _diff(old: str, new: str) -> str:
    def sentences(text: str) -> list[str]:
        return [s for s in _SENTENCE_END.split(text.replace("\r\n", "\n")) if s]

    lines = difflib.unified_diff(sentences(old), sentences(new), "recorded", "live", n=1, lineterm="")
    out = "\n".join(lines)
    return out if len(out) <= _MAX_DIFF_CHARS else out[:_MAX_DIFF_CHARS] + "\n…"


def _clean(prose: _Prose, at: tuple[int, int], span: SourceSpan) -> _Check:
    """A quote found in the prose. The offsets it has now are suggested when the span lacks them."""
    anchor = _anchor(prose.text, at, utf16=span.block_id is not None)
    moved = (span.start, span.end) != (anchor["start"], anchor["end"])
    return _Check("clean", ranges=[at], detail={"suggested_anchor": anchor} if moved else {})


def _check_span(prose: _Prose | str, span: SourceSpan) -> _Check:
    """Find a span's text. A quote is enough: offsets only choose between copies of it."""
    if isinstance(prose, str):
        return _Check("unverifiable" if prose == "unreadable" else "orphaned", prose)
    utf16 = span.block_id is not None
    text, quote = prose.text, span.quote or None
    hits = prose.find(quote) if quote else []
    if quote is not None and span.sha256 not in (None, _sha(quote)):
        return _Check("drifted", "quote_hash_mismatch", hits)

    live, reason, at = None, "text_changed", []
    if span.start is not None and span.end is not None:
        live, why = prose.slice(span.start, span.end, utf16=utf16)
        reason = why or reason
        if live is not None:
            first = len(text.encode("utf-16-le")[: span.start * 2].decode("utf-16-le")) if utf16 else span.start
            at = [(first, first + len(live))]
            if quote is None and span.sha256 is None:
                anchor = _anchor(text, at[0], utf16=utf16)
                return _Check("unverifiable", "no_quote_or_hash", at, {"suggested_anchor": anchor})
            if quote in (None, live) and span.sha256 in (None, _sha(live)):
                return _Check("clean", ranges=at)
        if hits:
            start = len(text.encode("utf-16-le")[: span.start * 2].decode("utf-16-le", "ignore")) if utf16 else span.start
            return _clean(prose, prose.closest(quote, start), span)
    elif quote is None:
        return _Check("unverifiable", "no_offsets_or_quote")
    elif len(hits) == 1:
        return _clean(prose, hits[0], span)
    elif hits:
        candidates = [_anchor(text, h, utf16=utf16) for h in hits]
        return _Check("unverifiable", "quote_not_unique", hits, {"candidates": candidates})

    # The recorded text is gone. Show what replaced it when something recognisably did.
    near = prose.nearest(quote) if quote else None
    if near is None and span.start is None and span.sha256 is None and not utf16:
        return _Check("orphaned", "quote_missing")
    if near is not None:
        at, live = [near], text[slice(*near)]
    elif utf16 and live is None:
        live = text
    detail = {"diff": _diff(quote, live)} if quote and live is not None else {}
    return _Check("drifted", reason, at, detail)


def locate(source: ProseSource, span: SourceSpan) -> dict[str, Any]:
    """Where a span's text is in the live prose, and whether it still reads as recorded."""
    prose = source.load(span.doc_id, span.block_id)
    check = _check_span(prose, span)
    found = [] if isinstance(prose, str) else check.ranges
    return {
        "status": check.status,
        "reason": check.reason,
        "found_at": [
            {k: v for k, v in _anchor(prose.text, at, utf16=span.block_id is not None).items() if k != "sha256"}
            for at in found
        ],
    }


def live_snapshot(store: KBReader, branch: str = "main") -> Snapshot:
    """Committed and tentative records. Only a committed record retires the one it supersedes,
    so a tentative replacement cannot hide a committed record's spans from a check."""
    snap = store.snapshot(QueryContext(branch_id=branch, include_tentative=True, include_superseded=True))
    retired = {r.supersedes for r in snap.records.values() if r.canon_status == "committed"}
    names = ("nodes", "edges", "deliveries", "beliefs", "reader_assertions", "signals")
    return snap.model_copy(
        update={n: {rid: r for rid, r in getattr(snap, n).items() if rid not in retired} for n in names}
    )


def verify_spans(
    store: KBReader,
    source: ProseSource,
    *,
    branch: str = "main",
    doc_ids: Sequence[str] | None = None,
    report_untracked: bool = False,
) -> dict[str, Any]:
    """Check every span of every live record against live prose.

    A quote may move freely. `ok` is true only when every span is clean. `doc_ids` limits the check to
    those documents.
    """
    snap = live_snapshot(store, branch)
    linked = [(rec, i, span) for rec in snap.records.values() for i, span in enumerate(rec.spans)]
    documents = source.documents(span for _, _, span in linked if span.block_id is not None)
    scope = None if doc_ids is None else {source.doc_key(d) for d in doc_ids}
    if scope is not None:
        known = {*documents, *(source.doc_key(span.doc_id) for _, _, span in linked)}
        unknown = sorted(d for d in scope - known if isinstance(source.load(d), str))
        if unknown:
            raise SpanError(f"No prose and no spans for: {', '.join(unknown)}")
        linked = [x for x in linked if source.doc_key(x[2].doc_id) in scope]
        documents = sorted(scope & {*documents, *(d for d in scope if isinstance(source.load(d), _Prose))})

    counts = dict.fromkeys(("clean", "drifted", "orphaned", "unverifiable"), 0)
    findings: list[dict[str, Any]] = []
    suggestions: list[dict[str, Any]] = []
    ranges: dict[str, list[tuple[int, int]]] = defaultdict(list)
    dependents: dict[str, dict[str, Any]] = {}
    links = None
    for rec, i, span in linked:
        doc = source.doc_key(span.doc_id)
        check = _check_span(source.load(span.doc_id, span.block_id), span)
        counts[check.status] += 1
        if span.block_id is None:
            ranges[doc] += check.ranges
        row = {
            "record_id": rec.id,
            "span_index": i,
            "doc_id": span.doc_id,
            "block_id": span.block_id,
            "start": span.start,
            "end": span.end,
            "quote": span.quote,
            "status": check.status,
            "reason": check.reason,
            **check.detail,
        }
        if check.status == "clean":
            if check.detail:
                suggestions.append(row)
            continue
        if check.status in ("drifted", "orphaned"):
            if rec.id not in dependents:
                if links is None:
                    links = slices.dependency_links(snap, forward=True)
                dependents[rec.id] = _dependents(snap, links, rec.id)
            row |= dependents[rec.id]
        findings.append(row)

    result: dict[str, Any] = {
        "ok": not findings,
        "branch_id": branch,
        "frontier": snap.frontier,
        "counts": counts,
        "findings": findings,
        "anchor_suggestions": suggestions,
    }
    if report_untracked:
        result["untracked"] = [
            row for d in documents if isinstance(p := source.load(d), _Prose) for row in _untracked(d, p, ranges[d])
        ]
    return result


def _dependents(snap: Snapshot, links: slices.Links, record_id: str) -> dict[str, Any]:
    trace = slices.trace_snapshot(snap, record_id, links)
    ids = {*trace.nodes, *trace.deliveries, *trace.beliefs, *trace.reader_assertions, *trace.signals}
    return {"affected_dependents": sorted(ids - {record_id}), "dependents_truncated": trace.truncated}


def _untracked(doc: str, prose: _Prose, linked: list[tuple[int, int]]) -> list[dict[str, Any]]:
    rows = []
    for start, end in prose.paragraphs:
        text = prose.text[start:end]
        only_headings = all(line.lstrip().startswith("#") for line in text.split("\n"))
        if only_headings or not _TOKEN.search(text) or any(a < end and b > start for a, b in linked):
            continue
        preview = text if len(text) <= 80 else text[:79] + "…"
        rows.append({"doc_id": doc, "status": "untracked", "start": start, "end": end, "preview": preview})
    return rows
