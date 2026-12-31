"""Whether a chapter's notes were last reviewed against the prose as it stands: `@reviewed-at` stamps.

The notes of `story/ch03.md` are in `story/ch03.md.ikb`, and so is their stamp. A stamp says that someone looked at
those paragraphs, never that every fact in them was recorded.
"""

from __future__ import annotations

import difflib
import hashlib
import json
import re
from collections.abc import Sequence
from pathlib import PurePosixPath
from typing import Any, Literal, NamedTuple

import iceberg_core

from ._store_format import deserialize_record, serialize_record
from .project import in_folder, in_project
from .schema import ReviewedAtDirective
from .spans import MARKDOWN_SUFFIXES, ProseSource
from .store import TextKBStore

ChapterStatus = Literal["current", "stale", "unstamped", "missing"]
_COMMENT = re.compile(r"<!--.*?-->", re.S)
_STAMP_LINE = re.compile(r"\s*@(?:reviewed-at|covers)(?:\s|$)")
_PREVIEW = 80


class Paragraph(NamedTuple):
    label: str
    line: int
    hash: str
    text: str


def paragraphs(text: str) -> list[Paragraph]:
    """The paragraphs a reader sees. A comment changes nothing, wherever it is put."""
    # A removed comment leaves \0, so a line that held nothing else is dropped and does not split its paragraph,
    # and \1 for each of its line breaks, which keeps the line numbers right.
    text = _COMMENT.sub(lambda m: "\0" + "\1" * m[0].count("\n"), text.replace("\r\n", "\n"))
    found: list[Paragraph] = []
    lines: list[str] = []
    start, number = 0, 1
    for raw in [*text.split("\n"), ""]:
        line = raw.replace("\0", "").replace("\1", "")
        if line.strip():
            start = start if lines else number
            lines.append(line)
        elif "\0" not in raw and lines:
            body = "\n".join(lines)
            digest = iceberg_core.normalize_paragraph_hash(body)
            found.append(Paragraph(f"p{len(found) + 1}", start, digest, " ".join(body.split())))
            lines = []
        number += 1 + raw.count("\1")
    return found


def paragraph_changes(old: Sequence[tuple[str, str]], new: Sequence[Paragraph]) -> list[dict[str, Any]]:
    """What was edited, added and removed since a stamp, which holds labels and hashes but no text."""

    def row(change: str, was: tuple[str, str] | None, now: Paragraph | None) -> dict[str, Any]:
        out: dict[str, Any] = {"change": change, "was": was and was[0], "now": now and now.label}
        if now is not None:
            text = now.text if len(now.text) <= _PREVIEW else now.text[: _PREVIEW - 1] + "…"
            out |= {"line": now.line, "preview": text}
        return out

    changes = []
    match = difflib.SequenceMatcher(None, [h for _, h in old], [p.hash for p in new], autojunk=False)
    for tag, a, b, c, d in match.get_opcodes():
        if tag == "equal":
            continue
        both = min(b - a, d - c)
        changes += [row("edited", old[a + i], new[c + i]) for i in range(both)]
        changes += [row("removed", was, None) for was in old[a + both : b]]
        changes += [row("added", None, now) for now in new[c + both : d]]
    return changes


def sidecar_of(chapter: str) -> str:
    return f"{chapter}.ikb"


def _chapter_of(sidecar: str) -> str | None:
    """The chapter a file holds the notes of, if it is named as a sidecar."""
    path = PurePosixPath(sidecar)
    return str(path.with_suffix("")) if path.suffix == ".ikb" and is_chapter(str(path.with_suffix(""))) else None


def is_chapter(doc: str) -> bool:
    return PurePosixPath(doc).suffix.lower() in MARKDOWN_SUFFIXES


def stamp_of(store: TextKBStore, chapter: str) -> ReviewedAtDirective | None:
    return next((s for s in reversed(store.stamps) if s.file == sidecar_of(chapter)), None)


def records_digest(store: TextKBStore, chapter: str) -> str:
    """A hash of what the chapter's notes say, whatever their order or spacing."""
    sidecar = sidecar_of(chapter)
    content = [
        serialize_record(deserialize_record(name, raw))
        for name, entries in store.raw_maps().items()
        for rid, raw in sorted(entries.items())
        if store.locations[rid].file == sidecar
    ]
    return hashlib.sha256(json.dumps(content, ensure_ascii=False).encode()).hexdigest()[:8]


def chapter_state(
    store: TextKBStore, source: ProseSource, chapter: str
) -> tuple[ChapterStatus, list[Paragraph], list[dict[str, Any]]]:
    prose = source.load(chapter)
    if isinstance(prose, str):
        return "missing", [], []
    live = paragraphs(prose.text)
    stamp = stamp_of(store, chapter)
    if stamp is None:
        return "unstamped", live, []
    changes = paragraph_changes(stamp.paragraphs, live)
    return "stale" if changes else "current", live, changes


def freshness(store: TextKBStore, source: ProseSource) -> dict[str, Any] | None:
    """The status of every chapter that has notes of its own or is in `story_dirs`, or None if there is none."""
    chapters = {
        chapter for doc in store.files
        if (chapter := _chapter_of(doc)) is not None and in_project(store.root, chapter, store.config)
    }
    if store.config.story_dirs:
        chapters |= {
            d for d in source.documents()
            if in_folder(d, store.config.story_dirs) and in_project(store.root, d, store.config)
        }
    misplaced = [f"{s.file}:{s.line}" for s in store.stamps if _chapter_of(s.file) is None]
    if not chapters and not misplaced:
        return None
    out: dict[str, Any] = {"total": len(chapters), "current": [], "stale": [], "unstamped": [], "missing": []}
    for chapter in sorted(chapters):
        out[chapter_state(store, source, chapter)[0]].append(chapter)
    return out | {"misplaced": misplaced}


def with_stamp(text: str, stamp: str) -> str:
    """The sidecar with `stamp` as its first line and no other."""
    newline = "\r\n" if "\r\n" in text else "\n"
    # Like the DSL parser, split only at LF: U+2028 can be part of a JSON string.
    kept = "\n".join(line for line in text.split("\n") if not _STAMP_LINE.match(line))
    return f"{stamp}{newline}{kept}"
