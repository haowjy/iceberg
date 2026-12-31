"""Record encoding, and the upgrades from v0.5 and v0.6 that migration and historical reads share."""

from __future__ import annotations

import json
from collections.abc import Callable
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
)

V05_SCHEMA_VERSION = "0.5.0"
V06_SCHEMA_VERSION = "0.6.0"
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


def set_visibility(data: dict[str, Any]) -> None:
    if data["kind"] in ("Fact", "Thread"):
        data["visibility"] = "secret" if data.pop("secret", False) else "local"


def _upgrade(maps: Maps, change: Callable[[dict[str, Any]], None]) -> Maps:
    """Apply `change` to every node, and write each record as this version does."""
    result: Maps = {}
    for name, entries in maps.items():
        converted = result[name] = {}
        for rid, raw in sorted(entries.items()):
            try:
                if name == "nodes":
                    data = json.loads(raw)
                    change(data)
                    raw = _json(data)
                rec = deserialize_record(name, raw)
            except (ValueError, KeyError) as exc:
                raise ValueError(f"Cannot represent {name}/{rid} in v0.7: {exc}") from exc
            if rec.id != rid:
                raise ValueError(f"Record ID mismatch at {name}/{rid}")
            converted[rid] = serialize_record(rec)
    return result


def upgrade_v06_maps(maps: Maps) -> Maps:
    """`secret` becomes `visibility`. What was not secret becomes `local`: v0.6 never said it was common."""
    return _upgrade(maps, set_visibility)


def upgrade_v05_maps(maps: Maps, default_commitment: LegacyCommitment) -> Maps:
    def change(data: dict[str, Any]) -> None:
        set_visibility(data)
        if data["kind"] == "Thread":
            data["commitment"] = legacy_thread_commitment(data.get("status", "open"), default_commitment)

    return _upgrade(maps, change)
