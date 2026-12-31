"""Layer 1: UTF-8 Line-DSL parser, canonical renderer, and op-batch converter."""

from __future__ import annotations

import json
import re
from collections.abc import Iterable
from dataclasses import dataclass, field
from typing import Any, Literal

from pydantic import ValidationError

from ._store_format import NODE_ADAPTER
from .ids import normalize_id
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

# What an author confirmed about a Constraint. Reading a DSL line back leaves the stored values alone.
_AUTHOR_ONLY = {"formal_spec", "locked_hashes"}

_NODE_LINE_RE = re.compile(r"^::\s+(\S+)\s+\[(\S+)\s+(\S+)\]\s+(\{.*\})$")
_EDGE_LINE_RE = re.compile(r"^(\S+)\s+-([A-Za-z_][A-Za-z0-9_]*)->\s+(\S+)\s+(\^\S+)\s+\[(\S+)\]\s+(\{.*\})$")
_DELIVERY_LINE_RE = re.compile(r"^delivery\(\s*([^,\s]+)\s*,\s*([^)\s]+)\s*\)\s+(\^\S+)\s+\[(\S+)\]\s+(\{.*\})$")
_BELIEF_LINE_RE = re.compile(
    r"^believes\(\s*([^,\s]+)\s*,\s*([^,\s]+)\s*,\s*([^)\s]+)\s*\)\s+(\^\S+)\s+\[(\S+)\]\s+(\{.*\})$"
)
_SIGNAL_LINE_RE = re.compile(
    r'^signal\(\s*("(?:[^"\\]|\\.)*"|[^",\s]+)\s*,\s*([^,\s]+)\s*,\s*([^)\s]+)\s*\)'
    r'\s+(\^\S+)\s+\[(\S+)\]\s+(\{.*\})$'
)
_READER_LINE_RE = re.compile(
    r"^reader_knows\(\s*([^,\s]+)\s*,\s*(-?\d+|-)\s*,\s*([^)\s]+)\s*\)\s+(\^\S+)\s+\[(\S+)\]\s+(\{.*\})$"
)


def _merge_header_and_body(header: dict[str, Any], raw_json: str, line_no: int) -> dict[str, Any]:
    try:
        body = json.loads(raw_json)
    except json.JSONDecodeError as exc:
        raise DSLParseError(f"Line {line_no}: invalid JSON tail: {exc}") from exc
    if not isinstance(body, dict):
        raise DSLParseError(f"Line {line_no}: JSON tail must be an object")

    merged = dict(body)
    for key, hval in header.items():
        if key in body:
            bval = body[key]
            # Normalize string IDs before comparing so NFC-equivalent forms don't spuriously conflict
            if isinstance(hval, str) and isinstance(bval, str):
                if normalize_id(hval) != normalize_id(bval):
                    raise DSLParseError(
                        f"Line {line_no}: conflicting header/body field {key!r}: header={hval!r}, body={bval!r}"
                    )
            elif type(bval) is not type(hval) or bval != hval:
                raise DSLParseError(
                    f"Line {line_no}: conflicting header/body field {key!r}: header={hval!r}, body={bval!r}"
                )
        merged[key] = hval
    return merged


def _check_intervals(rec: Record, line_no: int) -> None:
    if (
        rec.valid_from_story is not None
        and rec.valid_until_story is not None
        and rec.valid_from_story >= rec.valid_until_story
    ):
        raise DSLParseError(
            f"Line {line_no}: invalid story interval [{rec.valid_from_story}, {rec.valid_until_story})"
        )
    if (
        rec.valid_from_page is not None
        and rec.valid_until_page is not None
        and rec.valid_from_page >= rec.valid_until_page
    ):
        raise DSLParseError(
            f"Line {line_no}: invalid page interval [{rec.valid_from_page}, {rec.valid_until_page})"
        )


def parse_dsl(text: str) -> ParsedDSL:
    """Parse Layer 1 UTF-8 Line-DSL into validated records.

    Rejects duplicate NFC IDs, conflicting header/body fields, and invalid intervals.
    """
    nodes: dict[str, Node] = {}
    edges: dict[str, EdgeAssertion] = {}
    deliveries: dict[str, DeliveryRecord] = {}
    beliefs: dict[str, BeliefAssertion] = {}
    reader_assertions: dict[str, ReaderAssertion] = {}
    signals: dict[str, SignalAssertion] = {}
    seen_ids: set[str] = set()

    for line_no, raw_line in enumerate(text.split("\n"), start=1):
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue

        try:
            if m := _NODE_LINE_RE.match(line):
                rid, kind, canon_status, raw_json = m.groups()
                merged = _merge_header_and_body(
                    {"id": rid, "kind": kind, "canon_status": canon_status},
                    raw_json,
                    line_no,
                )
                if hidden := sorted(_AUTHOR_ONLY & merged.keys()):
                    raise DSLParseError(
                        f"Line {line_no}: {hidden[0]!r} is not permitted in Line-DSL; only an author's "
                        "WriteOpBatch can change it"
                    )
                rec = NODE_ADAPTER.validate_json(json.dumps(merged, allow_nan=False))
                nodes[rec.id] = rec

            elif m := _DELIVERY_LINE_RE.match(line):
                recipient_id, channel, rid, canon_status, raw_json = m.groups()
                merged = _merge_header_and_body(
                    {
                        "id": rid,
                        "recipient_id": recipient_id,
                        "channel": channel,
                        "canon_status": canon_status,
                    },
                    raw_json,
                    line_no,
                )
                rec = DeliveryRecord.model_validate_json(json.dumps(merged, allow_nan=False))
                deliveries[rec.id] = rec

            elif m := _BELIEF_LINE_RE.match(line):
                holder, target, epistemic_state, rid, canon_status, raw_json = m.groups()
                merged = _merge_header_and_body(
                    {
                        "id": rid,
                        "holder": holder,
                        "target": target,
                        "epistemic_state": epistemic_state,
                        "canon_status": canon_status,
                    },
                    raw_json,
                    line_no,
                )
                rec = BeliefAssertion.model_validate_json(json.dumps(merged, allow_nan=False))
                beliefs[rec.id] = rec

            elif m := _READER_LINE_RE.match(line):
                target, page_str, reliability, rid, canon_status, raw_json = m.groups()
                merged = _merge_header_and_body(
                    {
                        "id": rid,
                        "target": target,
                        "revealed_at_page": None if page_str == "-" else int(page_str),
                        "reliability": reliability,
                        "canon_status": canon_status,
                    },
                    raw_json,
                    line_no,
                )
                rec = ReaderAssertion.model_validate_json(json.dumps(merged, allow_nan=False))
                reader_assertions[rec.id] = rec

            elif m := _SIGNAL_LINE_RE.match(line):
                concept, target, value, rid, canon_status, raw_json = m.groups()
                merged = _merge_header_and_body(
                    {
                        "id": rid,
                        "concept": json.loads(concept) if concept.startswith('"') else concept,
                        "target": None if target == "-" else target,
                        "value": json.loads(value),
                        "canon_status": canon_status,
                    },
                    raw_json,
                    line_no,
                )
                rec = SignalAssertion.model_validate_json(json.dumps(merged, allow_nan=False))
                signals[rec.id] = rec

            elif m := _EDGE_LINE_RE.match(line):
                src, rel, dst, rid, canon_status, raw_json = m.groups()
                merged = _merge_header_and_body(
                    {
                        "id": rid,
                        "src": src,
                        "rel": rel,
                        "dst": dst,
                        "canon_status": canon_status,
                    },
                    raw_json,
                    line_no,
                )
                rec = EdgeAssertion.model_validate_json(json.dumps(merged, allow_nan=False))
                edges[rec.id] = rec

            else:
                raise DSLParseError(f"Line {line_no}: unrecognized DSL syntax: {line!r}")

            _check_intervals(rec, line_no)
            if rec.id in seen_ids:
                raise DSLParseError(f"Line {line_no}: duplicate record ID {rec.id!r}")
            seen_ids.add(rec.id)

        except DSLParseError:
            raise
        except (ValidationError, ValueError, TypeError) as exc:
            raise DSLParseError(f"Line {line_no}: validation failed: {exc}") from exc

    return ParsedDSL(
        nodes=nodes,
        edges=edges,
        deliveries=deliveries,
        beliefs=beliefs,
        reader_assertions=reader_assertions,
        signals=signals,
    )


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
