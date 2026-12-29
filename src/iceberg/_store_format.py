"""Record encoding and the v0.5-to-v0.6 upgrade shared by migration and historical reads."""

from __future__ import annotations

import json
from typing import Any, Literal

from pydantic import TypeAdapter

from .schema import (
    BeliefAssertion,
    DeliveryRecord,
    EdgeAssertion,
    Node,
    ReaderAssertion,
    Record,
    SignalAssertion,
    Thread,
)

V05_SCHEMA_VERSION = "0.5.0"
V05_COMMITMENT_KEY = "v05_default_commitment"
type LegacyCommitment = Literal["promised", "ambient"]
type Maps = dict[str, dict[str, str]]

NODE_ADAPTER: TypeAdapter[Node] = TypeAdapter(Node)
RECORD_ADAPTERS: dict[str, TypeAdapter[Any]] = {
    "nodes": NODE_ADAPTER,
    "edges": TypeAdapter(EdgeAssertion),
    "deliveries": TypeAdapter(DeliveryRecord),
    "beliefs": TypeAdapter(BeliefAssertion),
    "reader": TypeAdapter(ReaderAssertion),
    "signals": TypeAdapter(SignalAssertion),
}
MAP_NAMES = tuple(RECORD_ADAPTERS)


def _json(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)


def serialize_record(rec: Record) -> str:
    return _json(rec.model_dump(mode="json"))


def deserialize_record(map_name: str, raw_json: str) -> Record:
    return RECORD_ADAPTERS[map_name].validate_json(raw_json, strict=True)


def legacy_thread_commitment(status: str, default: LegacyCommitment = "promised") -> LegacyCommitment:
    return "ambient" if status == "parked" else default


def upgrade_v05_maps(maps: Maps, default_commitment: LegacyCommitment) -> Maps:
    result: Maps = {}
    for name, entries in maps.items():
        converted = result[name] = {}
        for rid, raw in sorted(entries.items()):
            try:
                rec = deserialize_record(name, raw)
            except ValueError as exc:
                raise ValueError(f"Cannot represent {name}/{rid} in v0.6: {exc}") from exc
            if rec.id != rid:
                raise ValueError(f"Record ID mismatch at {name}/{rid}")
            if isinstance(rec, Thread):
                rec = rec.model_copy(update={"commitment": legacy_thread_commitment(rec.status, default_commitment)})
            converted[rid] = serialize_record(rec)
    return result
