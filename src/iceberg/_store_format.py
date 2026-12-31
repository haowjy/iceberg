"""How records are encoded in every store."""

from __future__ import annotations

import json
from typing import Any

from pydantic import TypeAdapter

from .schema import (
    BeliefAssertion,
    DeliveryRecord,
    EdgeAssertion,
    Node,
    ReaderAssertion,
    Record,
    SignalAssertion,
)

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
