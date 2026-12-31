"""Write ops: the batches a `.loro` store commits."""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import Field, field_validator, model_validator

from .ids import validate_any_id
from .schema import (
    BeliefAssertion,
    CanonStatus,
    DeliveryRecord,
    EdgeAssertion,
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


WriteOp = Annotated[
    UpsertNodeOp
    | AssertEdgeOp
    | RecordDeliveryOp
    | AssertBeliefOp
    | AssertReaderKnowledgeOp
    | AssertSignalOp
    | SupersedeOp
    | SetCanonStatusOp,
    Field(discriminator="op"),
]


class WriteOpBatch(_StrictModel):
    """What to write. Who may write it, and where, is in the `CommitContext`."""

    ops: tuple[WriteOp, ...]
