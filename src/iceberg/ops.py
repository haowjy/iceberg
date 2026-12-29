"""Layer 2: Strict JSON WriteOpBatch schema, JSON Schema export, and free-form extractor."""

from __future__ import annotations

import re
from typing import Annotated, Any, Literal

from pydantic import Field, field_validator, model_validator

from .ids import validate_any_id, validate_node_id
from .schema import (
    BeliefAssertion,
    CanonStatus,
    Constraint,
    DeliveryRecord,
    EdgeAssertion,
    FormalRuleSpec,
    Node,
    Provenance,
    ReaderAssertion,
    Record,
    SignalAssertion,
    _StrictModel,
)


class UpsertNodeOp(_StrictModel):
    op: Literal["upsert_node"] = "upsert_node"
    node: Node


class AssertEdgeOp(_StrictModel):
    op: Literal["assert_edge"] = "assert_edge"
    edge: EdgeAssertion


class RecordDeliveryOp(_StrictModel):
    op: Literal["record_delivery"] = "record_delivery"
    delivery: DeliveryRecord


class AssertBeliefOp(_StrictModel):
    op: Literal["assert_belief"] = "assert_belief"
    belief: BeliefAssertion


class AssertReaderKnowledgeOp(_StrictModel):
    op: Literal["assert_reader_knowledge"] = "assert_reader_knowledge"
    assertion: ReaderAssertion


class AssertSignalOp(_StrictModel):
    op: Literal["assert_signal"] = "assert_signal"
    signal: SignalAssertion


class SupersedeOp(_StrictModel):
    op: Literal["supersede"] = "supersede"
    target_id: str
    replacement: Record

    @field_validator("target_id")
    @classmethod
    def _check_target_id(cls, v: str) -> str:
        return validate_any_id(v)

    @model_validator(mode="after")
    def _check_replacement_supersedes(self) -> SupersedeOp:
        if self.target_id.startswith("^") != self.replacement.id.startswith("^"):
            raise ValueError("Cannot supersede a node with an assertion or vice versa")
        if self.replacement.supersedes is not None and self.replacement.supersedes != self.target_id:
            raise ValueError(
                f"SupersedeOp target_id {self.target_id!r} conflicts with replacement.supersedes "
                f"{self.replacement.supersedes!r}"
            )
        if isinstance(self.replacement, Constraint) and self.replacement.formal_spec is not None:
            raise ValueError(
                "A superseding Constraint starts with formal_spec=None; confirm it again with SetFormalSpecOp"
            )
        return self


class SetCanonStatusOp(_StrictModel):
    op: Literal["set_canon_status"] = "set_canon_status"
    target_id: str
    canon_status: CanonStatus
    provenance: Provenance = "model_inferred"
    reason: str | None = Field(
        default=None,
        description="Saved as disposition_reason. Without one, a record that returns to an active status "
        "loses the reason it was set aside for.",
    )

    @field_validator("target_id")
    @classmethod
    def _check_target_id(cls, v: str) -> str:
        return validate_any_id(v)


class SetFormalSpecOp(_StrictModel):
    """Set, update, suspend or clear (`None`) `Constraint.formal_spec`.

    Requires `CommitContext.allow_formal_spec_write`.
    """

    op: Literal["set_formal_spec"] = "set_formal_spec"
    target_id: str
    formal_spec: FormalRuleSpec | None

    @field_validator("target_id")
    @classmethod
    def _check_target_id(cls, v: str) -> str:
        return validate_node_id(v)


WriteOp = Annotated[
    UpsertNodeOp
    | AssertEdgeOp
    | RecordDeliveryOp
    | AssertBeliefOp
    | AssertReaderKnowledgeOp
    | AssertSignalOp
    | SupersedeOp
    | SetCanonStatusOp
    | SetFormalSpecOp,
    Field(discriminator="op"),
]


class WriteOpBatch(_StrictModel):
    """Model-emitted mutation batch; NEVER carries branch_id or allow_trust_override."""

    ops: tuple[WriteOp, ...]


def export_write_op_schema() -> dict[str, Any]:
    """Export the model-facing JSON Schema for `WriteOpBatch` (structured decoding / tool contracts).

    Formal specs and locked hashes are written only by trusted callers, so the schema never offers them.
    """
    schema = WriteOpBatch.model_json_schema()
    defs = schema["$defs"]
    del defs["SetFormalSpecOp"], defs["FormalRuleSpec"]
    for name in ("formal_spec", "locked_hashes"):
        del defs["Constraint"]["properties"][name]
    ops = schema["properties"]["ops"]["items"]
    ops["oneOf"] = [o for o in ops["oneOf"] if o["$ref"] != "#/$defs/SetFormalSpecOp"]
    del ops["discriminator"]["mapping"]["set_formal_spec"]
    return schema


_FENCED_JSON_RE = re.compile(r"```(?:json)?[ \t]*\r?\n(.*?)```", re.DOTALL | re.IGNORECASE)
_THINK_OPEN_RE = re.compile(r"<think>", re.IGNORECASE)
_THINK_CLOSE_RE = re.compile(r"</think>", re.IGNORECASE)


def extract_raw_json_candidate(raw_text: str) -> str:
    """Return the JSON payload strictly after `</think>` or from the final fenced block.

    Never returns tentative JSON inside `<think>...</think>` reasoning blocks (case-insensitive).
    """
    if not isinstance(raw_text, str):
        raise TypeError(f"Expected str, got {type(raw_text).__name__}")

    close_matches = list(_THINK_CLOSE_RE.finditer(raw_text))
    candidate = raw_text[close_matches[-1].end() :] if close_matches else raw_text
    if _THINK_OPEN_RE.search(candidate):
        raise ValueError("Unclosed reasoning block")
    fenced = _FENCED_JSON_RE.findall(candidate)
    return fenced[-1] if fenced else candidate.strip()


def extract_op_batch(raw_text: str) -> WriteOpBatch:
    """Extract a `WriteOpBatch` strictly after `</think>` or from the final fenced JSON block.

    Never parses tentative JSON inside `<think>...</think>` reasoning blocks (case-insensitive).
    """
    return WriteOpBatch.model_validate_json(extract_raw_json_candidate(raw_text))
