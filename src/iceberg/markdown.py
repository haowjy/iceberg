"""Markdown briefs, for reading or for pasting into a prompt. They show what they are given and nothing about the rest."""

from __future__ import annotations

from collections.abc import Iterable, Mapping, Sequence
from typing import Any

from .dsl import _json, brief_marks, brief_tail, node_label, stance_of
from .schema import (
    NODE_TYPES,
    BeliefAssertion,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    ReaderAssertion,
    Record,
    Thread,
)

_SECTIONS = {
    "People, places and things": ("Char", "Group", "Place", "Object"),
    "Events": ("Event",),
    "Facts": ("Fact",),
    "Threads": ("Thread",),
    "Rules": ("Constraint",),
    "How they relate": ("EdgeAssertion",),
    "What was told": ("DeliveryRecord",),
    "Beliefs": ("BeliefAssertion",),
    "What the reader knows": ("ReaderAssertion",),
    "Signals": ("SignalAssertion",),
}


def _bullet(rec: Record, labels: Mapping[str, str], names_only: bool) -> str:
    def name(rid: str | None) -> str:
        return labels.get(rid, f"`{rid}`") if rid is not None else "nothing"

    marks = brief_marks(rec)
    if isinstance(rec, NODE_TYPES):
        label = "text" if isinstance(rec, Fact) else "summary" if isinstance(rec, (Event, Thread)) else "name"
        said, claim = {"kind", label}, f"**{labels[rec.id]}**"
        if not isinstance(rec, (Fact, Event, Thread)):
            marks = [rec.kind, *marks]
    elif isinstance(rec, EdgeAssertion):
        said, claim = {"src", "rel", "dst"}, f"{name(rec.src)} → {rec.rel.replace('_', ' ')} → {name(rec.dst)}"
    elif isinstance(rec, DeliveryRecord):
        said = {"recipient_id", "channel", "summary"}
        claim = f"{name(rec.recipient_id)}, by {rec.channel.replace('_', ' ')}: {_one_line(rec.summary)}"
    elif isinstance(rec, BeliefAssertion):
        said = {"holder", "target", "epistemic_state"}
        claim = f"{name(rec.holder)} ({stance_of(rec).replace('_', ' ')}): {name(rec.target)}"
    elif isinstance(rec, ReaderAssertion):
        said = {"target", "revealed_at_page"}
        page = "" if rec.revealed_at_page is None else f" (page {rec.revealed_at_page})"
        claim = f"{name(rec.target)}{page}"
    else:
        said = {"concept", "target", "value"}
        claim = f"{_one_line(rec.concept)} {rec.value}" + (f" for {name(rec.target)}" if rec.target else "")
    line = f"- {claim} ({', '.join([f'`{rec.id}`', *marks])})"
    if not names_only and (tail := brief_tail(rec, said)):
        line += " " + "; ".join(f"{key}: {v if isinstance(v, str) else _json(v)}" for key, v in tail.items())
    return _one_line(line)


def _one_line(text: str) -> str:
    return " ".join(text.split())


def records_brief(title: str, records: Iterable[Record], *, notes: Sequence[str] = (), names_only: bool = False) -> str:
    """A character's or a scene's records by kind. A belief is worded as its holder would, never as right or wrong."""
    records = list(records)
    labels = {r.id: _one_line(node_label(r)) for r in records if isinstance(r, NODE_TYPES)}
    lines = [f"# {title}"]
    for heading, kinds in _SECTIONS.items():
        rows = [_bullet(r, labels, names_only) for r in records if type(r).__name__ in kinds]
        if rows:
            lines += ["", f"## {heading}", "", *rows]
    if notes:
        lines += ["", "## In plain sight", "", *(f"- {_one_line(n)}" for n in notes)]
    return "\n".join(lines)


def _where(row: Mapping[str, Any]) -> str:
    if row.get("file"):
        return f"{row['file']}:{row['line']}"
    return row.get("subject_id") or "-"


def diagnostic_line(row: Mapping[str, Any]) -> str:
    """`file:line: severity [code]: message — advice`, or the record's ID where no file holds it."""
    advice = f" — {row['advice']}" if row["advice"] else ""
    return f"{_where(row)}: {row['severity']} [{row['code']}]: {row['message']}{advice}"


def change_line(chapter: str, row: Mapping[str, Any]) -> str:
    if row["change"] == "removed":
        return f"{chapter}: removed {row['was']}"
    was = f" (was {row['was']})" if row["was"] not in (None, row["now"]) else ""
    return f"{chapter}:{row['line']}: {row['change']} {row['now']}{was}: {row['preview']}"


def stamps_line(stamps: Mapping[str, Any]) -> str:
    stale = [*stamps["stale"], *(f"{chapter} is missing" for chapter in stamps["missing"])]
    behind = [f"{name}: {', '.join(docs)}" for name, docs in (("stale", stale), ("unstamped", stamps["unstamped"])) if docs]
    listed = f" ({'; '.join(behind)})" if behind else ""
    return (
        f"reviewed: {len(stamps['current'])}/{stamps['total']} chapters current{listed}"
        " — note: @reviewed-at tracks review against prose, not extraction completeness"
    )


def check_brief(result: Mapping[str, Any]) -> str:
    """The Markdown form of a check."""

    def count(n: int, what: str) -> str:
        return f"{n} {what}{'' if n == 1 else 's'}"

    rows = result["diagnostics"]
    errors = [r for r in rows if r["severity"] == "error"]
    ripple = [r for r in rows if r["severity"] == "warning" and r["rule_id"] == "R7_STALE_DEPENDENCY"]
    other = [r for r in rows if r["severity"] == "warning" and r not in ripple]
    lines = [f"# Continuity check: {count(len(errors), 'error')}, {count(len(ripple) + len(other), 'warning')}"]
    if note := base_line(result):
        lines += ["", note]
    for heading, group in (("Errors", errors), ("Ripple: reread these", ripple), ("Other warnings", other)):
        if group:
            lines += ["", f"## {heading}", ""]
            lines += [f"- `{_where(r)}` **{r['code']}** {_one_line(r['message'])}" + (
                f". *To do:* {_one_line(r['advice'])}" if r["advice"] else ""
            ) for r in group]
    if suppressed := result.get("suppressed"):
        lines += ["", "## Suppressed warnings", "", *(f"- {suppressed_line(s)}" for s in suppressed)]
    if chapter := result.get("chapter"):
        lines += ["", f"## `{chapter['doc_id']}`: {chapter['status']}", ""]
        lines += [f"- {line}" for line in chapter_lines(chapter)]
        if chapter["status"] == "current" and not chapter["unanchored"]:
            lines.append("Nothing changed since it was last reviewed.")
    if stamps := result.get("stamps"):
        lines += ["", stamps_line(stamps)]
    return "\n".join(lines)


def base_line(result: Mapping[str, Any]) -> str:
    if "base" not in result:
        return ""
    if (base := result["base"]) is None:
        return "no base revision: ripple and trust-delta checks skipped"
    note = f"compared with {base['ref']} ({base['commit'][:8]})"
    if base["unread_lines"]:
        note += f", without the {base['unread_lines']} line(s) there that cannot be read"
    return note


def suppressed_line(row: Mapping[str, Any]) -> str:
    allow = row["allow"]
    return (
        f"{allow['file']}:{allow['line']}: allowed [{allow['code']}] on {allow['target']} by {allow['by']}"
        f" (hash={allow['hash']}): {allow['reason']}"
    )


def chapter_lines(chapter: Mapping[str, Any]) -> list[str]:
    lines = [change_line(chapter["doc_id"], row) for row in chapter["changes"]]
    for f in chapter["unanchored"]:
        quote = f" “{_one_line(f['quote'])}”" if f["quote"] else ""
        at = f"{f['file']}:{f['line']}: " if f.get("file") else ""
        lines.append(f"{at}{f['record_id']} quotes text that is {f['status']} ({f['reason']}){quote}")
    return lines
