"""Multilingual NFC-normalized identifiers and reversible external-ID codec.

All GraphKB IDs are NFC-normalized BEFORE length (<= 128) and regex validation.
Node IDs use `regex.fullmatch` (never `match` with `$`, which accepts trailing `\\n`)
over Unicode `XID_Start` / `XID_Continue` plus `:`, `_`, `-`, `/`.
Assertion and delivery IDs carry a single leading `^` validated separately.
"""

from __future__ import annotations

import base64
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


def locked_speaker(tag: str) -> str | None:
    """The character a `speak_for:<char>` tag names, or None for a plain tag."""
    char = tag.removeprefix("speak_for:")
    return None if char == tag else normalize_id(char)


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


def encode_external_id(raw: str, *, prefix: str | None = None) -> str:
    """Losslessly and reversibly encode an arbitrary non-empty UTF-8 string into a valid node ID.

    Does NOT normalize `raw` prior to encoding so byte-exact round-trip is preserved even
    for non-NFC external identifiers, spaces, punctuation, or leading digits.
    """
    if not isinstance(raw, str) or not raw:
        raise ValueError("External ID must be a non-empty string")
    b64 = base64.urlsafe_b64encode(raw.encode("utf-8")).rstrip(b"=").decode("ascii")
    if prefix is not None:
        clean_prefix = validate_node_id(prefix)
        encoded = f"{clean_prefix}:ext:{b64}"
    else:
        encoded = f"ext:{b64}"
    return validate_node_id(encoded)


def decode_external_id(encoded: str) -> str:
    """Decode an ID produced by `encode_external_id` back to the exact original UTF-8 string."""
    if not isinstance(encoded, str):
        raise TypeError(f"Encoded external ID must be str, got {type(encoded).__name__}")
    prefix, marker, b64 = encoded.rpartition("ext:")
    if not marker or (prefix and not prefix.endswith(":")):
        raise ValueError(f"Not an encoded external ID: {encoded!r}")
    if not b64:
        raise ValueError(f"Empty encoded external ID payload: {encoded!r}")
    pad = (-len(b64)) % 4
    try:
        raw_bytes = base64.b64decode(b64 + ("=" * pad), altchars=b"-_", validate=True)
        return raw_bytes.decode("utf-8")
    except Exception as exc:
        raise ValueError(f"Corrupt encoded external ID {encoded!r}: {exc}") from exc
