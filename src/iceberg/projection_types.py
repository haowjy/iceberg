"""Projection identity shared by projections and views."""

from __future__ import annotations

from typing import Literal

from pydantic import Field, field_validator, model_validator

from .ids import validate_node_id
from .schema import ContentRating, _StrictModel

ProjectionMode = Literal["author", "pov", "reader"]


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
