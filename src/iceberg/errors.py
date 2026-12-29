"""One shape for every failure the CLI and the MCP server report: what to do, what went wrong, what is valid."""

from __future__ import annotations

import re
from collections.abc import Iterable, Mapping, Sequence
from typing import Any

from pydantic import ValidationError

from .schema import (
    NODE_TYPES,
    BeliefAssertion,
    DeliveryRecord,
    Diagnostic,
    EdgeAssertion,
    ReaderAssertion,
    SignalAssertion,
)
from .store import StoreNameError, UnknownBranchError

_MODELS = {
    **{t.__name__: t for t in NODE_TYPES},
    **{
        name: model
        for op_field, model in (
            ("edge", EdgeAssertion),
            ("delivery", DeliveryRecord),
            ("belief", BeliefAssertion),
            ("assertion", ReaderAssertion),
            ("signal", SignalAssertion),
        )
        for name in (op_field, model.__name__)
    },
}
# Only the author's own tools write these, so no hint offers them.
_AUTHOR_ONLY = {"formal_spec", "locked_hashes", "set_formal_spec"}


class IcebergServiceError(Exception):
    """Usage, IO, or lookup error (CLI exit code 1)."""

    def __init__(
        self, message: str, *, advice: str | None = None, valid_options: Iterable[str] | None = None
    ) -> None:
        super().__init__(message)
        self.advice = advice
        self.valid_options = None if valid_options is None else list(valid_options)

    @property
    def payload(self) -> dict[str, Any]:
        return {
            "ok": False,
            **({"advice": self.advice} if self.advice else {}),
            "error": str(self),
            **({} if self.valid_options is None else {"valid_options": self.valid_options}),
        }


class IcebergValidationError(Exception):
    """Validation or merge-conflict failure carrying structured repair JSON (CLI exit code 2)."""

    def __init__(self, payload: dict[str, Any], message: str = "Validation failed") -> None:
        super().__init__(message)
        self.payload = payload


def dump_diagnostics(diags: Sequence[Diagnostic]) -> list[dict[str, Any]]:
    return [{"advice": d.advice, **d.model_dump(mode="json", exclude={"advice"})} for d in diags]


def _problem(error: Mapping[str, Any], title: str) -> tuple[str, str, list[str] | None]:
    """The field one pydantic error is about, what is wrong with it, and what it may hold."""
    loc, kind, ctx = list(error["loc"]), error["type"], error.get("ctx", {})
    message = error["msg"].removeprefix("Value error, ")
    options = None
    if kind == "union_tag_invalid":
        loc.append(ctx["discriminator"].strip("'"))
        options, message = re.findall(r"'([^']*)'", ctx["expected_tags"]), f"{ctx['tag']!r} is not one of them"
    elif kind == "union_tag_not_found":
        loc.append(ctx["discriminator"].strip("'"))
        message = "missing"
    elif kind == "literal_error":
        options, message = re.findall(r"'([^']*)'", ctx["expected"]), f"{error['input']!r} is not one of them"
    elif kind == "extra_forbidden":
        owner = next((_MODELS[str(x)] for x in reversed(loc[:-1]) if str(x) in _MODELS), _MODELS.get(title))
        options = None if owner is None else list(owner.model_fields)
        message = "belongs inside props" if owner is EdgeAssertion else "no such field"
    elif kind == "missing":
        message = "missing"
    elif prop := re.match(r"\w+\.(\w+) must be one of (\[.*?\])", message):
        loc.append(f"props.{prop[1]}")
        options = re.findall(r"'([^']*)'", prop[2])
    if options is not None:
        options = [x for x in options if x not in _AUTHOR_ONLY]
    field = ".".join(str(x) for x in loc if str(x) not in _MODELS) or "the record"
    return field, message, options


def invalid(what: str, exc: ValidationError) -> IcebergServiceError:
    """Explain a pydantic failure by field, without the input dump and links pydantic prints."""
    problems = [_problem(e, exc.title) for e in exc.errors(include_url=False)]
    # A misspelled field also reads as a missing one, and the misspelling is what to fix.
    field, message, options = next((p for p in problems if p[2]), problems[0])
    if message == "missing":
        advice = f"Set {field} on {what}"
    elif message == "belongs inside props":
        advice = f'Move {field} on {what} into "props", or correct its name'
    elif message == "no such field":
        advice = f"Rename or remove {field} on {what}"
    elif options:
        advice = f"Set {field} on {what} to one of the valid options"
    else:
        advice = f"Correct {field} on {what}: {message}"
    return IcebergServiceError(
        f"Invalid {what}: " + "; ".join(f"{f}: {m}" for f, m, _ in problems), advice=advice, valid_options=options
    )


def describe(exc: Exception) -> tuple[int, dict[str, Any]]:
    """The exit code and payload for a failure. Exit code 3 is reserved for inconclusive formal checks."""
    if isinstance(exc, IcebergValidationError):
        return 2, exc.payload
    if isinstance(exc, UnknownBranchError):
        exc = IcebergServiceError(
            f"Unknown branch: {exc.branch}",
            advice="Name an existing branch, or create this one with 'ikb branch create'",
            valid_options=exc.known,
        )
    elif isinstance(exc, StoreNameError):
        exc = IcebergServiceError(f"A store file must be named *.loro, not {exc.path.name}", advice=exc.advice)
    elif not isinstance(exc, IcebergServiceError):
        # The models raise ValueError with a finished sentence; anything else needs its type to make sense.
        exc = IcebergServiceError(str(exc) if type(exc) is ValueError else f"{type(exc).__name__}: {exc}")
    return 1, exc.payload
