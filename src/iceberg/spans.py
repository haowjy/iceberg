"""Deterministic prose <-> KB links: span checks, sidecar stamps, splices, rename preview, agency gate.

Prose comes from a `ProseSource`: a root directory, or an in-memory mapping that reads no files.
Flat documents use code-point offsets into the raw text (`\\r` and a BOM count); Flow blocks
(`block_id` set) use UTF-16 code units, as `rust/iceberg-core` does.
"""

from __future__ import annotations

import difflib
import hashlib
import json
import os
import shutil
import tempfile
import unicodedata
from collections import Counter, defaultdict
from collections.abc import Iterable, Iterator, Mapping, Sequence
from contextlib import contextmanager, nullcontext
from dataclasses import dataclass, field
from functools import cached_property
from itertools import pairwise
from pathlib import Path, PurePosixPath
from typing import Any, Literal

import regex
from pydantic import BaseModel, ConfigDict, TypeAdapter, ValidationError

from . import slices
from ._locks import exclusive_dir_lock
from .ids import locked_speaker
from .schema import Constraint, DeliveryRecord, Event, QueryContext, Record, Snapshot, SourceSpan
from .store import KBReader, deserialize_record, serialize_record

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


class SpliceError(SpanError):
    """At least one splice edit was refused, so nothing was written."""

    def __init__(self, errors: list[dict[str, Any]]) -> None:
        super().__init__(f"{len(errors)} splice edit(s) refused; nothing was written")
        self.errors = errors


class PartialSpliceError(SpanError):
    """A failed splice changed these files and could not put them back. Maps each to a copy of its old text."""

    def __init__(self, kept: Mapping[Path, Path], cause: BaseException) -> None:
        files = ", ".join(f"{path} (old text in {copy})" for path, copy in kept.items())
        super().__init__(f"Splice failed and could not put back {files}: {cause}")


class _LiveTextChanged(Exception):
    def __init__(self, path: Path) -> None:
        super().__init__(str(path))
        self.path = path


class SpliceEdit(BaseModel):
    """Replace `text[start:end]` (code points), which must equal `expected_old`, with `new_text`."""

    model_config = ConfigDict(strict=True, frozen=True, extra="forbid")

    doc_id: str
    start: int
    end: int
    expected_old: str
    new_text: str


_EDITS = TypeAdapter(list[SpliceEdit])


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

    def flat_texts(self) -> dict[str, str]:
        """Every document's text; refuses if one cannot be read, since a rename would miss it."""
        loaded = {d: self.load(d) for d in self.documents()}
        if bad := [d for d, p in loaded.items() if isinstance(p, str)]:
            raise SpanError(f"Cannot read: {', '.join(bad)}")
        return {d: p.text for d, p in loaded.items()}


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


def _check_span(prose: _Prose | str, span: SourceSpan, *, exact: bool = False) -> _Check:
    """Find a span's text. A quote is enough: offsets only choose between copies of it.

    `exact` is for speech an author confirmed at one place, whose offsets are part of what they confirmed.
    """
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
        if hits and exact:
            candidates = [_anchor(text, h, utf16=utf16) for h in hits]
            detail = {"suggested_anchor": candidates[0]} if len(hits) == 1 else {"candidates": candidates}
            return _Check("drifted", "moved", hits, detail)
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


type _Shard = tuple[str, str | None]


def verify_spans(
    store: KBReader,
    source: ProseSource,
    *,
    branch: str = "main",
    doc_ids: Sequence[str] | None = None,
    report_untracked: bool = False,
    update_stamps: bool = False,
    check_coverage: bool = False,
    stamps_path: str | Path | None = None,
) -> dict[str, Any]:
    """Check every span of every live record against live prose.

    A quote may move freely, except in speech that `verify_agency` locks: its offsets must hold too. `ok` is true only when every span is clean and, with `check_coverage`, every shard's stamp is
    current. `doc_ids` limits the check to those documents. Stamps are updated before coverage is
    checked, and only shards whose spans are all clean are stamped.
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

    locked = {r.id for _, _, speech in _speech_locks(store, snap, []) for r, _ in speech}
    counts = dict.fromkeys(("clean", "drifted", "orphaned", "unverifiable"), 0)
    findings: list[dict[str, Any]] = []
    suggestions: list[dict[str, Any]] = []
    ranges: dict[str, list[tuple[int, int]]] = defaultdict(list)
    shards: dict[_Shard, dict[str, str]] = {(d, None): {} for d in documents}
    unclean: set[_Shard] = set()
    dependents: dict[str, dict[str, Any]] = {}
    links = None
    for rec, i, span in linked:
        doc = source.doc_key(span.doc_id)
        shard = (doc, span.block_id)
        check = _check_span(source.load(span.doc_id, span.block_id), span, exact=rec.id in locked)
        counts[check.status] += 1
        shards.setdefault(shard, {}).setdefault(rec.id, "")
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
        unclean.add(shard)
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
    if update_stamps or check_coverage:
        by_id = snap.records
        for records in shards.values():
            records.update((rid, _sha(serialize_record(by_id[rid]))) for rid in records)
        live = {s: _stamp(source, s, records.values()) for s, records in shards.items()}
        path = _stamps_path(store, stamps_path)
        with _locked(path.parent) if update_stamps else nullcontext():
            stamps = _read_stamps(path)
            recorded = stamps.get(branch, {})
            if update_stamps:
                kept = {} if scope is None else {s: v for s, v in recorded.items() if s[0] not in scope}
                fresh = {s: v for s, v in live.items() if v is not None and s not in unclean}
                recorded = stamps[branch] = kept | fresh
                _write_stamps(path, stamps)
                result["stamped"] = len(fresh)
        if check_coverage:
            targets = set(live) | {s for s in recorded if scope is None or s[0] in scope}
            gaps = []
            for shard in sorted(targets, key=lambda s: (s[0], s[1] or "")):
                current = live.get(shard)
                if current is None:
                    reason = "prose_missing"
                elif shard not in recorded:
                    reason = "never_stamped"
                elif recorded[shard] != current:
                    reason = "stale"
                else:
                    continue
                gaps.append({"doc_id": shard[0], "block_id": shard[1], "reason": reason})
            result["coverage"] = {"ok": not gaps, "checked": len(targets), "gaps": gaps}
            result["ok"] = result["ok"] and not gaps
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


# ---------------------------------------------------------------------------
# Sidecar stamps: an audit index, never consulted for a span's status
# ---------------------------------------------------------------------------
class _StampRow(BaseModel):
    model_config = ConfigDict(strict=True)

    doc_id: str
    block_id: str | None
    stamp: str


_STAMPS = TypeAdapter(dict[str, list[_StampRow]])


def _stamp(source: ProseSource, shard: _Shard, record_hashes: Iterable[str]) -> str | None:
    prose = source.load(*shard)
    if isinstance(prose, str):
        return None
    framed = [*shard, _sha(prose.text), sorted(record_hashes)]
    return _sha(json.dumps(framed, separators=(",", ":"), ensure_ascii=False))


def _stamps_path(store: KBReader, explicit: str | Path | None) -> Path:
    if explicit is not None:
        return Path(explicit)
    path: Path | None = getattr(store, "path", None)
    if path is None:
        raise SpanError("stamps.json belongs to a .loro store; stamp a chapter of a text project with 'ikb stamp'")
    # Same rule as the store's branch folder: other KBs in the folder keep their own file.
    name = "stamps.json" if path.name == "main.loro" else f"{path.stem}.stamps.json"
    return path.parent / name


def _read_stamps(path: Path) -> dict[str, dict[_Shard, str]]:
    try:
        rows = _STAMPS.validate_json(path.read_bytes())
    except (FileNotFoundError, ValidationError):
        # A damaged index holds no stamps, so every shard reads as never stamped.
        return {}
    return {branch: {(r.doc_id, r.block_id): r.stamp for r in shards} for branch, shards in rows.items()}


def _write_stamps(path: Path, stamps: dict[str, dict[_Shard, str]]) -> None:
    data = {
        branch: [
            {"doc_id": doc, "block_id": block, "stamp": stamp}
            for (doc, block), stamp in sorted(shards.items(), key=lambda x: (x[0][0], x[0][1] or ""))
        ]
        for branch, shards in sorted(stamps.items())
    }
    _write_all({path: (json.dumps(data, ensure_ascii=False, indent=1) + "\n").encode()})


@contextmanager
def _locked(folder: Path) -> Iterator[None]:
    """Keep other writers out of `folder`."""
    with exclusive_dir_lock(folder):
        yield


def _write_all(files: Mapping[Path, bytes], originals: Mapping[Path, bytes] | None = None) -> list[str]:
    """Stage every file beside its target, then swap them in. A failure puts back what was swapped.

    `originals` holds what each file must still contain when it is swapped, and is what is put back.
    Returns a warning for each temporary copy that could not be deleted.
    """
    originals = originals or {}
    temps: list[Path] = []

    def stage(path: Path, data: bytes) -> Path:
        fd, name = tempfile.mkstemp(prefix=f".{path.name[:100]}.", dir=path.parent)
        temps.append(Path(name))
        with os.fdopen(fd, "wb") as out:
            out.write(data)
            out.flush()
            os.fsync(out.fileno())
        if path.exists():
            shutil.copymode(path, name)
        else:
            os.chmod(name, 0o644)
        return temps[-1]

    try:
        staged = {path: stage(path, data) for path, data in files.items()}
        # Staged now, so putting a file back needs no disk space.
        copies = {path: stage(path, data) for path, data in originals.items()}
        swapped: list[Path] = []
        try:
            for path, tmp in staged.items():
                if path in originals and path.read_bytes() != originals[path]:
                    raise _LiveTextChanged(path)
                swapped.append(path)
                os.replace(tmp, path)
        except BaseException as exc:
            kept = {p: copies[p] for p in swapped if p in copies and not _put_back(p, copies[p], files[p], originals[p])}
            if not kept:
                raise
            temps = [t for t in temps if t not in kept.values()]
            raise PartialSpliceError(kept, exc) from exc
    finally:
        # Whether the files were written is settled by now, so a failure here must not replace that answer.
        leftover = []
        for tmp in temps:
            try:
                tmp.unlink(missing_ok=True)
            except OSError as exc:
                leftover.append(f"Could not delete the temporary copy {tmp}: {exc}")
    return leftover


def _put_back(path: Path, copy: Path, new: bytes, old: bytes) -> bool:
    """Whether `path` holds its old text again. An edit made since the swap is left alone."""
    try:
        live = path.read_bytes()
        if live == new:
            os.replace(copy, path)
        return live in (new, old)
    except OSError:
        return False


# ---------------------------------------------------------------------------
# Splices and rename preview (flat documents only)
# ---------------------------------------------------------------------------
def apply_splices(
    source: ProseSource,
    edits: Sequence[SpliceEdit | Mapping[str, Any]],
    *,
    dry_run: bool = False,
) -> dict[str, Any]:
    """Apply every edit or none. Offsets all refer to the text as it is before this call.

    With an in-memory source nothing is written and the patched documents come back in `texts`.
    A line feed in `new_text` becomes CRLF in a document that uses only CRLF.

    Files are read again and written under a lock on the root folder, so splices given the same root
    take turns. An editor that ignores the lock is refused by a last check of each file, except in the
    instant between that check and the swap, when its save is lost. A process killed between two swaps
    leaves the earlier files changed: `verify-spans` reports the linked passages that no longer match.
    """
    try:
        parsed = _EDITS.validate_python([e.model_dump() if isinstance(e, SpliceEdit) else e for e in edits])
    except ValidationError as exc:
        raise SpliceError(
            [{"edit_index": e["loc"][0], "reason": "invalid_edit", "message": f"{e['loc'][1:]}: {e['msg']}"}
             for e in exc.errors()]
        ) from exc
    if not parsed:
        raise SpanError("No splice edits given")

    writes = source.root is not None and not dry_run
    with _locked(source.root) if writes else nullcontext():
        if source.root is not None:
            source = ProseSource(root=source.root)
        by_doc = _edits_by_doc(source, parsed)
        patched: dict[str, str] = {}
        report: dict[str, Any] = {}
        for doc, doc_edits in sorted(by_doc.items()):
            before = source.load(doc).text
            patched[doc] = text = _patch(before, [edit for _, edit in doc_edits])
            report[doc] = {"edits": len(doc_edits), "sha256_before": _sha(before), "sha256_after": _sha(text)}
        warnings: list[str] = []
        if writes:
            paths = {source.path(doc): doc for doc in patched}
            try:
                warnings = _write_all(
                    {path: patched[doc].encode() for path, doc in paths.items()},
                    {path: source.load(doc).text.encode() for path, doc in paths.items()},
                )
            except _LiveTextChanged as exc:
                message = "The file was saved by something else during this splice"
                raise SpliceError(
                    [{"edit_index": i, "doc_id": edit.doc_id, "reason": "stale", "message": message}
                     for i, edit in sorted(by_doc[paths[exc.path]], key=lambda x: x[0])]
                ) from exc
            except OSError as exc:
                raise SpanError(f"Splice failed and no file was changed: {exc}") from exc
        result = {
            "ok": True,
            "dry_run": dry_run,
            "patched_docs": report,
            "warnings": warnings,
            "preserved_hashes": {
                d: _sha(p.text)
                for d in source.documents()
                if d not in patched and isinstance(p := source.load(d), _Prose)
            },
        }
    if source.texts is not None:
        result["texts"] = patched
    return result


def _edits_by_doc(source: ProseSource, edits: Sequence[SpliceEdit]) -> dict[str, list[tuple[int, SpliceEdit]]]:
    """The edits of each document in text order, numbered as given. Refuses them all if one is unusable."""
    errors: list[dict[str, Any]] = []
    by_doc: dict[str, list[tuple[int, SpliceEdit]]] = defaultdict(list)
    for i, edit in enumerate(edits):
        error = _splice_error(source, edit)
        if error is None:
            by_doc[source.doc_key(edit.doc_id)].append((i, edit))
        else:
            errors.append({"edit_index": i, "doc_id": edit.doc_id, **error})
    for doc_edits in by_doc.values():
        doc_edits.sort(key=lambda x: (x[1].start, x[1].end))
        for (i, a), (j, b) in pairwise(doc_edits):
            if b.start < a.end or (a.start, a.end) == (b.start, b.end):
                message = f"Overlaps edit {i}"
                errors.append({"edit_index": j, "doc_id": b.doc_id, "reason": "overlap", "message": message})
    if errors:
        raise SpliceError(sorted(errors, key=lambda e: e["edit_index"]))
    return by_doc


def _patch(text: str, edits: Sequence[SpliceEdit]) -> str:
    crlf = "\r\n" in text and not regex.search(r"(?<!\r)\n", text)
    for edit in reversed(edits):
        new = regex.sub(r"(?<!\r)\n", "\r\n", edit.new_text) if crlf else edit.new_text
        text = text[: edit.start] + new + text[edit.end :]
    return text


def _splice_error(source: ProseSource, edit: SpliceEdit) -> dict[str, Any] | None:
    prose = source.load(edit.doc_id)
    if isinstance(prose, str):
        return {"reason": prose, "message": f"Cannot edit {edit.doc_id!r}: {prose}"}
    if source.root is not None and Path(source.doc_key(edit.doc_id)).suffix.lower() not in MARKDOWN_SUFFIXES:
        return {"reason": "not_markdown", "message": "Only Markdown files can be spliced"}
    if not 0 <= edit.start <= edit.end <= len(prose.text):
        message = f"Need 0 <= start <= end <= {len(prose.text)}, got ({edit.start}, {edit.end})"
        return {"reason": "out_of_range", "message": message}
    actual = prose.text[edit.start : edit.end]
    if actual != edit.expected_old:
        found = [list(h) for h in prose.find(edit.expected_old)] if edit.expected_old else []
        message = "expected_old is not the live text at start:end"
        return {"reason": "stale", "message": message, "actual": actual, "expected_old_found_at": found}
    if edit.new_text == edit.expected_old:
        return {"reason": "no_op", "message": "new_text equals expected_old"}
    try:
        edit.new_text.encode("utf-8")
    except UnicodeEncodeError:
        return {"reason": "invalid_edit", "message": "new_text holds an unpaired surrogate"}
    return None


def preview_entity_rename(texts: Mapping[str, str], old_name: str, new_name: str) -> dict[str, Any]:
    """Whole-word edits that rename an entity, ready for `apply_splices`. Changes nothing.

    `embedded` lists the matches inside longer words, which get no edit. Text in a script without
    spaces, such as Chinese, lands there and needs a person to decide.
    """
    if not old_name.strip() or not new_name.strip() or old_name == new_name:
        raise SpanError("A rename needs two different, non-empty names")
    forms = {unicodedata.normalize(f, old_name) for f in ("NFC", "NFD")} | {old_name}
    pattern = regex.compile("|".join(regex.escape(f) for f in sorted(forms, key=len, reverse=True)))
    # `_Ann_` is Markdown emphasis, so an underscore ends a word here although `\w` includes it.
    in_word = regex.compile(r"[\w\p{M}--_]", regex.V1)
    edits: list[dict[str, Any]] = []
    embedded: list[dict[str, Any]] = []
    for doc, text in sorted(texts.items()):
        for m in pattern.finditer(text):
            start, end = m.span()
            context = text[max(0, start - 30) : end + 30]
            if in_word.match(text[start - 1 : start]) or in_word.match(text[end : end + 1]):
                embedded.append({"doc_id": doc, "start": start, "end": end, "context": context})
                continue
            edits.append(
                {"doc_id": doc, "start": start, "end": end, "expected_old": m.group(), "new_text": new_name}
            )
    return {"old_name": old_name, "new_name": new_name, "edits": edits, "embedded": embedded}


# ---------------------------------------------------------------------------
# verify-agency
# ---------------------------------------------------------------------------
def span_key(span: SourceSpan) -> str | None:
    """The `Constraint.locked_hashes` key of a span, or None when it has no offsets."""
    if span.start is None:
        return None
    where = span.doc_id if span.block_id is None else f"{span.doc_id}:{span.block_id}"
    return f"{where}:{span.start}:{span.end}"


def agency_hash(constraint_id: str, char_id: str, key: str, exact_text: str) -> str:
    """The hash an author stores to confirm that `exact_text` may speak for `char_id`."""
    return _sha(f"{constraint_id}\0{char_id}\0{key}\0{exact_text}")


def verify_agency(store: KBReader, source: ProseSource, *, branch: str = "main") -> dict[str, Any]:
    """Check that every passage speaking for a locked character is one the author confirmed.

    Fails closed: speech with no span, a span with no exact range, a lock no linked passage uses
    and a constraint with nothing to check are all failures.
    """
    snap = live_snapshot(store, branch)
    ignored: list[dict[str, Any]] = []
    by_lock: dict[str, list[dict[str, Any]]] = defaultdict(list)
    locks: list[dict[str, Any]] = []
    for c, char, speech in _speech_locks(store, snap, ignored):
        by_lock[c.id].append(_agency_row(speech, source, c, char))
    for cid, rows in by_lock.items():
        used = {check["span_key"] for row in rows for check in row["checks"]}
        for key in sorted(snap.nodes[cid].locked_hashes.keys() - used):
            rows[0]["checks"].append({"span_key": key, "status": "unlinked_lock"})
        for row in rows:
            row["ok"] = bool(row["checks"]) and all(x["status"] == "confirmed" for x in row["checks"])
            if not row["checks"]:
                row["checks"].append({"span_key": None, "status": "nothing_to_check"})
        locks += rows
    return {
        "ok": all(row["ok"] for row in locks),
        "branch_id": branch,
        "frontier": snap.frontier,
        "locks": locks,
        "ignored_constraints": ignored,
    }


def _speech_locks(
    store: KBReader, snap: Snapshot, ignored: list[dict[str, Any]]
) -> Iterator[tuple[Constraint, str, list[tuple[Record, bool]]]]:
    """Each lock on a character's speech, with the records that speak for them. Adds to `ignored` what locks nothing."""
    events = None
    for c in (n for n in snap.nodes.values() if isinstance(n, Constraint)):
        chars = sorted({char for t in c.forbids_tags if (char := locked_speaker(t)) is not None})
        if not chars:
            continue
        if c.canon_status != "committed" or c.layer != "contract" or c.rigor != "hard":
            reason = "not_committed" if c.canon_status != "committed" else "not_a_hard_contract"
            ignored.append({"constraint_id": c.id, "char_ids": chars, "reason": reason})
            continue
        if events is None:
            events = _speech_by_event(store, snap)
        yield from ((c, char, list(_speech_records(snap, events, char))) for char in chars)


def _agency_row(
    speech: Iterable[tuple[Record, bool]], source: ProseSource, c: Constraint, char: str
) -> dict[str, Any]:
    checks: list[dict[str, Any]] = []
    live_hashes: dict[str, str] = {}
    for rec, must_have_span in speech:
        if must_have_span and not rec.spans:
            checks.append({"record_id": rec.id, "span_key": None, "status": "no_span"})
        for i, span in enumerate(rec.spans):
            key = span_key(span)
            check: dict[str, Any] = {"record_id": rec.id, "span_index": i, "span_key": key}
            checks.append(check)
            prose = source.load(span.doc_id, span.block_id)
            if isinstance(prose, str):
                live, reason = None, prose
            elif key is None:
                live, reason = None, "no_offsets"
            else:
                live, reason = prose.slice(span.start, span.end, utf16=span.block_id is not None)
            if live is None:
                check |= {"status": "unlocatable", "reason": reason}
                continue
            live_hashes[key] = agency_hash(c.id, char, key, live)
            if key not in c.locked_hashes:
                status = "unconfirmed"
            else:
                status = "confirmed" if c.locked_hashes[key] == live_hashes[key] else "changed"
            check |= {"status": status, "live_text": live}
    return {"constraint_id": c.id, "char_id": char, "checks": checks, "live_hashes": live_hashes}


def _speech_by_event(store: KBReader, snap: Snapshot) -> list[tuple[Event, list[DeliveryRecord]]]:
    """Every live event, and each superseded one that live speech still hangs on: superseding an
    event must not take its speech out of the gate."""
    speech = defaultdict(list)
    for d in snap.deliveries.values():
        if d.event_id is not None and d.speech and d.speech.strip():
            speech[d.event_id].append(d)
    raw = store.raw_maps(snap.branch_id, as_of_frontier=snap.frontier)["nodes"]
    superseded = [deserialize_record("nodes", raw[i]) for i in sorted(speech.keys() - snap.nodes.keys()) if i in raw]
    return [(e, speech[e.id]) for e in (*snap.nodes.values(), *superseded) if isinstance(e, Event)]


def _speech_records(
    snap: Snapshot, events: list[tuple[Event, list[DeliveryRecord]]], char: str
) -> Iterable[tuple[Record, bool]]:
    """Records whose spans speak for a character, and whether each must have one itself."""
    for e, speech in events:
        tagged = char in map(locked_speaker, e.tags)
        if tagged or (char in e.actors and speech):
            if e.id in snap.nodes:
                yield e, tagged
            for d in speech:
                yield d, True
