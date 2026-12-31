"""Multilingual NFC-normalized identifiers.

All GraphKB IDs are NFC-normalized BEFORE length (<= 128) and regex validation.
Node IDs use `regex.fullmatch` (never `match` with `$`, which accepts trailing `\\n`)
over Unicode `XID_Start` / `XID_Continue` plus `:`, `_`, `-`, `/`.
Assertion and delivery IDs carry a single leading `^` validated separately.
"""

from __future__ import annotations

import unicodedata

import regex

MAX_ID_LENGTH = 128

_NODE_ID_RE = regex.compile(r"[\p{XID_Start}_][\p{XID_Continue}:_\-/]*")


def normalize_id(raw: str) -> str:
    """Return NFC-normalized string; rejects non-str inputs."""
    if not isinstance(raw, str):
        raise TypeError(f"Identifier must be str, got {type(raw).__name__}")
    return unicodedata.normalize("NFC", raw)


def is_assertion_id(raw: str) -> bool:
    """Return True if raw starts with the assertion sigil `^`."""
    return isinstance(raw, str) and raw.startswith("^")


def validate_node_id(raw: str) -> str:
    """NFC-normalize and validate a node ID (no leading `^`, <= 128 chars post-NFC)."""
    nfc = normalize_id(raw)
    if not nfc:
        raise ValueError("Node ID must not be empty")
    if len(nfc) > MAX_ID_LENGTH:
        raise ValueError(f"Node ID exceeds {MAX_ID_LENGTH} chars after NFC normalization: {len(nfc)}")
    if nfc.startswith("^"):
        raise ValueError(f"Node ID must not start with '^': {nfc!r}")
    if _NODE_ID_RE.fullmatch(nfc) is None:
        raise ValueError(f"Invalid node ID {nfc!r}: start with a letter, then use letters, digits and : _ - /")
    return nfc


def validate_assertion_id(raw: str) -> str:
    """NFC-normalize and validate an assertion/delivery ID (single leading `^` + node ID body)."""
    nfc = normalize_id(raw)
    if not nfc.startswith("^"):
        raise ValueError(f"Assertion/delivery ID must start with '^': {nfc!r}")
    if nfc.startswith("^^"):
        raise ValueError(f"Assertion/delivery ID must have a single leading '^': {nfc!r}")
    if len(nfc) > MAX_ID_LENGTH:
        raise ValueError(f"Assertion/delivery ID exceeds {MAX_ID_LENGTH} chars after NFC normalization: {len(nfc)}")
    body = nfc[1:]
    if not body or _NODE_ID_RE.fullmatch(body) is None:
        raise ValueError(f"Invalid assertion/delivery ID {nfc!r}")
    return nfc


def validate_any_id(raw: str) -> str:
    """NFC-normalize and validate either a node ID or an assertion/delivery ID."""
    nfc = normalize_id(raw)
    if nfc.startswith("^"):
        return validate_assertion_id(nfc)
    return validate_node_id(nfc)
