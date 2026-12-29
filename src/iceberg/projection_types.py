"""Projection identity and provenance types shared by projections, formal checks and views."""

from __future__ import annotations

from typing import Literal

from pydantic import Field, field_validator, model_validator

from .ids import validate_any_id, validate_node_id
from .schema import ContentRating, _StrictModel

ProjectionMode = Literal["author", "pov", "reader"]
_UNGROUNDED_STATUSES = frozenset({"inferred_no_quote", "hypothetical_witness"})


class ProjectionKey(_StrictModel):
    """Canonical identity of one projected snapshot: branch, frontier, audience and cutoffs.

    `frontier` is always a concrete frontier string (empty `""` means the empty initial
    frontier, never "current head"). Callers wanting current head must resolve
    `store.head_frontier(branch_id)` explicitly.
    """

    branch_id: str = Field(min_length=1)
    frontier: str = ""
    projection_mode: ProjectionMode
    pov_char_id: str | None = None
    as_of_syuzhet_page: int | None = None
    as_of_fabula_story: int | None = None
    include_tentative: bool = False
    include_undated_reveals: bool = False
    max_content_rating: ContentRating | None = None
    include_quotes: bool = Field(
        default=False, description="Reader mode: quote the records dated on or before the page."
    )

    @field_validator("pov_char_id")
    @classmethod
    def _check_pov_char(cls, v: str | None) -> str | None:
        return None if v is None else validate_node_id(v)

    @model_validator(mode="after")
    def _check_mode(self) -> ProjectionKey:
        if (self.pov_char_id is not None) != (self.projection_mode == "pov"):
            raise ValueError("pov_char_id is required in pov mode and must be None otherwise")
        if self.projection_mode == "reader" and self.as_of_syuzhet_page is None:
            raise ValueError("PROJECTION_CURSOR_REQUIRED: reader mode requires as_of_syuzhet_page")
        if self.include_quotes and self.projection_mode != "reader":
            raise ValueError("include_quotes is for reader mode only: author views always quote, pov views never do")
        return self


class GroundedSpanDTO(_StrictModel):
    """Where a record is grounded in the manuscript, without exposing the raw SourceSpan."""

    record_id: str
    span_status: Literal[
        "verified", "stale_hash", "unverified_no_hash", "inferred_no_quote", "hypothetical_witness"
    ]
    doc_id: str | None = None
    block_id: str | None = None
    start: int | None = None
    end: int | None = None
    cursor_start: str | None = None
    cursor_end: str | None = None
    quote: str | None = None
    plain_english_why: str

    @field_validator("record_id")
    @classmethod
    def _check_record_id(cls, v: str) -> str:
        return validate_any_id(v)

    @model_validator(mode="after")
    def _check_grounding(self) -> GroundedSpanDTO:
        if (self.doc_id is None) != (self.span_status in _UNGROUNDED_STATUSES):
            raise ValueError(f"doc_id must be None iff span_status is one of {sorted(_UNGROUNDED_STATUSES)}")
        return self
