"""Layer 1: UTF-8 Line-DSL reading through `iceberg_core`, canonical renderer, and op-batch converter."""

from __future__ import annotations

import json
import re
from collections.abc import Iterable
from dataclasses import dataclass, field
from typing import Literal

import iceberg_core
from pydantic import ValidationError

from ._store_format import MAP_NAMES, deserialize_record
from .ops import (
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    AssertSignalOp,
    RecordDeliveryOp,
    UpsertNodeOp,
    WriteOp,
    WriteOpBatch,
)
from .schema import (
    NODE_TYPES,
    BeliefAssertion,
    DeliveryRecord,
    DSLParseResult,
    EdgeAssertion,
    Event,
    Fact,
    Node,
    ReaderAssertion,
    Record,
    SignalAssertion,
    Snapshot,
    Thread,
)

Detail = Literal["full", "compact", "names_only"]


class DSLParseError(ValueError):
    """Raised when Layer 1 Line-DSL fails syntax, conflict, duplicate-ID, or interval checks."""


@dataclass(frozen=True)
class ParsedDSL:
    nodes: dict[str, Node]
    edges: dict[str, EdgeAssertion]
    deliveries: dict[str, DeliveryRecord]
    beliefs: dict[str, BeliefAssertion]
    reader_assertions: dict[str, ReaderAssertion]
    signals: dict[str, SignalAssertion] = field(default_factory=dict)


_NODE_KIND_ORDER = {t.__name__: i for i, t in enumerate(NODE_TYPES)}

# What an author confirmed about a Constraint. Writing a DSL line to a store leaves the stored values alone.
_AUTHOR_ONLY = {"formal_spec", "locked_hashes"}

def parse_dsl_files(files: Iterable[tuple[str, str]]) -> DSLParseResult:
    """Parse `(path, text)` files as one knowledge base. A `.md` file is read for its fenced `ikb` blocks.

    Every problem is in `errors`; none is raised.
    """
    return DSLParseResult.model_validate_json(iceberg_core.parse_dsl_files([(path, text) for path, text in files]))


def parse_dsl(text: str) -> ParsedDSL:
    """Parse Line-DSL that is to be written to a store, and raise `DSLParseError` at the first bad line.

    A store has no place for directives, and only an author's `WriteOpBatch` changes author-only fields, so
    both are refused here. `parse_dsl_files` reads them.
    """
    result = parse_dsl_files([("", text)])
    problems = {e.line: e.message for e in result.errors}
    for directive in (*result.stamps, *result.allows):
        problems[directive.line] = "a directive belongs in an .ikb or .md file, not in a store"
    last = min(problems, default=None)
    records: dict[str, dict[str, Record]] = {name: {} for name in MAP_NAMES}
    located = ((result.locations[rid].line, name, rid, raw) for name, m in result.maps.items() for rid, raw in m.items())
    for line, name, rid, raw in sorted(located):
        if last is not None and line > last:
            break
        try:
            rec = deserialize_record(name, raw)
        except ValidationError as exc:
            raise DSLParseError(f"Line {line}: validation failed: {exc}") from exc
        if hidden := sorted(_AUTHOR_ONLY & rec.model_fields_set):
            raise DSLParseError(
                f"Line {line}: {hidden[0]!r} is not permitted in Line-DSL; only an author's "
                "WriteOpBatch can change it"
            )
        records[name][rid] = rec
    if last is not None:
        raise DSLParseError(f"Line {last}: {problems[last]}")
    records["reader_assertions"] = records.pop("reader")
    return ParsedDSL(**records)


def _dump_tail(rec: Record, exclude_keys: set[str]) -> str:
    data = rec.model_dump(mode="json", exclude=exclude_keys, exclude_defaults=True)
    # Keep provenance explicit when it differs from default or always? Always keeping provenance
    # makes DSL human-readable and unambiguous while still lossless.
    if "provenance" not in exclude_keys:
        data["provenance"] = rec.provenance
    return json.dumps(data, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)


def render_record(rec: Record) -> str:
    """Render a single GraphKB record as a canonical Layer 1 DSL line.

    Lossless except for `Constraint.formal_spec` and `Constraint.locked_hashes`, which only the
    store and JSONL carry.
    """
    if isinstance(rec, NODE_TYPES):
        tail = _dump_tail(rec, {"id", "kind", "canon_status", *_AUTHOR_ONLY})
        return f":: {rec.id} [{rec.kind} {rec.canon_status}] {tail}"
    if isinstance(rec, EdgeAssertion):
        tail = _dump_tail(rec, {"id", "src", "rel", "dst", "canon_status"})
        return f"{rec.src} -{rec.rel}-> {rec.dst} {rec.id} [{rec.canon_status}] {tail}"
    if isinstance(rec, DeliveryRecord):
        tail = _dump_tail(rec, {"id", "recipient_id", "channel", "canon_status"})
        return f"delivery({rec.recipient_id}, {rec.channel}) {rec.id} [{rec.canon_status}] {tail}"
    if isinstance(rec, BeliefAssertion):
        tail = _dump_tail(rec, {"id", "holder", "target", "epistemic_state", "canon_status"})
        return f"believes({rec.holder}, {rec.target}, {rec.epistemic_state}) {rec.id} [{rec.canon_status}] {tail}"
    if isinstance(rec, ReaderAssertion):
        tail = _dump_tail(rec, {"id", "target", "revealed_at_page", "reliability", "canon_status"})
        page = "-" if rec.revealed_at_page is None else rec.revealed_at_page
        return f"reader_knows({rec.target}, {page}, {rec.reliability}) {rec.id} [{rec.canon_status}] {tail}"
    if isinstance(rec, SignalAssertion):
        tail = _dump_tail(rec, {"id", "concept", "target", "value", "canon_status"})
        concept = rec.concept
        if re.search(r'[",\s]', concept):
            concept = json.dumps(concept, ensure_ascii=False)
        return f"signal({concept}, {rec.target or '-'}, {rec.value}) {rec.id} [{rec.canon_status}] {tail}"
    raise TypeError(f"Unsupported record type: {type(rec).__name__}")


def node_label(n: Node) -> str:
    if isinstance(n, Fact):
        return n.text
    return n.summary if isinstance(n, (Event, Thread)) else n.name


# Where a record came from, not what it says about the story.
_BOOKKEEPING = {
    "spans",
    "meta",
    "provenance",
    "variance",
    "attestation",
    "supersedes",
    "content_rating",
    "lang",
    "external_id",
}


# How sure the holder is. `epistemic_state` also says whether they are right, which is the author's to know.
_STANCES = {"knows_true": "certain", "believes_false": "disbelieves"}


def render_brief(rec: Record, *, names_only: bool = False, stance: bool = False) -> str:
    """One short line per record, for reading only.

    It never parses as Line-DSL: applying a line without its spans and provenance would erase them.
    `stance` words a belief as its holder would, for a view that is theirs.
    """
    marks = [rec.canon_status] if rec.canon_status != "committed" else []
    if (visibility := getattr(rec, "visibility", "local")) != "local":
        marks.append(visibility)
    marks += [name for name in ("secret", "concealed") if getattr(rec, name, False)]
    if isinstance(rec, NODE_TYPES):
        label = "text" if isinstance(rec, Fact) else "summary" if isinstance(rec, (Event, Thread)) else "name"
        said = {"kind", label}
        line = f"{rec.id} [{' '.join([rec.kind, *marks])}] {' '.join(node_label(rec).split())}"
    else:
        if isinstance(rec, EdgeAssertion):
            said, claim = {"src", "rel", "dst"}, f"{rec.src} -{rec.rel}-> {rec.dst}"
        elif isinstance(rec, DeliveryRecord):
            said, claim = {"recipient_id", "channel"}, f"delivery({rec.recipient_id}, {rec.channel})"
        elif isinstance(rec, BeliefAssertion):
            said = {"holder", "target", "epistemic_state"}
            state = _STANCES.get(rec.epistemic_state, rec.epistemic_state) if stance else rec.epistemic_state
            claim = f"believes({rec.holder}, {rec.target}, {state})"
        elif isinstance(rec, ReaderAssertion):
            said = {"target", "revealed_at_page"}
            page = "-" if rec.revealed_at_page is None else rec.revealed_at_page
            claim = f"reader_knows({rec.target}, {page})"
        else:
            said = {"concept", "target", "value"}
            claim = f"signal({rec.concept}, {rec.target or '-'}, {rec.value})"
        line = f"{rec.id}{f' [{" ".join(marks)}]' if marks else ''} {claim}"
    if names_only:
        return line
    hidden = {"id", "canon_status", "visibility", "secret", "concealed", *_AUTHOR_ONLY, *_BOOKKEEPING, *said}
    tail = rec.model_dump(mode="json", exclude=hidden, exclude_defaults=True)
    return f"{line} {json.dumps(tail, ensure_ascii=False, sort_keys=True, separators=(',', ':'))}" if tail else line


def render_dsl(
    source: Snapshot | ParsedDSL | Iterable[Record], detail: Detail = "full", *, stance: bool = False
) -> str:
    """Render a Snapshot, ParsedDSL, or iterable of records into canonical UTF-8 Line-DSL.

    Only `full` is Line-DSL; the other levels use `render_brief`, which is what `stance` applies to.
    """
    if isinstance(source, (Snapshot, ParsedDSL)):
        nodes = list(source.nodes.values())
        edges = list(source.edges.values())
        deliveries = list(source.deliveries.values())
        beliefs = list(source.beliefs.values())
        readers = list(source.reader_assertions.values())
        signals = list(source.signals.values())
    else:
        nodes, edges, deliveries, beliefs, readers = [], [], [], [], []
        signals = []
        for rec in source:
            if isinstance(rec, NODE_TYPES):
                nodes.append(rec)
            elif isinstance(rec, EdgeAssertion):
                edges.append(rec)
            elif isinstance(rec, DeliveryRecord):
                deliveries.append(rec)
            elif isinstance(rec, BeliefAssertion):
                beliefs.append(rec)
            elif isinstance(rec, ReaderAssertion):
                readers.append(rec)
            elif isinstance(rec, SignalAssertion):
                signals.append(rec)
            else:
                raise TypeError(f"Unsupported record type: {type(rec).__name__}")

    ordered = [
        *sorted(nodes, key=lambda x: (_NODE_KIND_ORDER[x.kind], x.id)),
        *(r for group in (edges, deliveries, beliefs, readers, signals) for r in sorted(group, key=lambda x: x.id)),
    ]
    if detail == "full":
        return "\n".join(render_record(r) for r in ordered)
    return "\n".join(render_brief(r, names_only=detail == "names_only", stance=stance) for r in ordered)


def dsl_to_op_batch(text: str) -> WriteOpBatch:
    """Parse Layer 1 Line-DSL and convert to an equivalent Layer 2 `WriteOpBatch`."""
    parsed = parse_dsl(text)
    ops: list[WriteOp] = []
    for n in sorted(parsed.nodes.values(), key=lambda x: (_NODE_KIND_ORDER[x.kind], x.id)):
        ops.append(UpsertNodeOp(node=n))
    for e in sorted(parsed.edges.values(), key=lambda x: x.id):
        ops.append(AssertEdgeOp(edge=e))
    for d in sorted(parsed.deliveries.values(), key=lambda x: x.id):
        ops.append(RecordDeliveryOp(delivery=d))
    for b in sorted(parsed.beliefs.values(), key=lambda x: x.id):
        ops.append(AssertBeliefOp(belief=b))
    for r in sorted(parsed.reader_assertions.values(), key=lambda x: x.id):
        ops.append(AssertReaderKnowledgeOp(assertion=r))
    for s in sorted(parsed.signals.values(), key=lambda x: x.id):
        ops.append(AssertSignalOp(signal=s))
    return WriteOpBatch(ops=tuple(ops))
