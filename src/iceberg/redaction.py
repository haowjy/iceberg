"""Content-rating redaction: what is left of a record rated above the caller's ceiling.

Every field of every record type is classified here. A field nobody classified is cleared, so
new prose cannot slip past a route's ceiling; `tests/test_v06_redaction.py` fails until it is
added. What the validator reads keeps its truth value (a stub for non-empty prose, tags and
references untouched), so a redacted snapshot breaks the same rules as the real one.
"""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from pydantic import BaseModel

from .schema import (
    CONTENT_RATING_RANK,
    EDGE_PROSE_PROPS,
    BeliefAssertion,
    Char,
    Constraint,
    ContentRating,
    DeliveryRecord,
    EdgeAssertion,
    Event,
    Fact,
    Group,
    Object,
    Place,
    ReaderAssertion,
    Record,
    SignalAssertion,
    Thread,
    known_edge_props,
)

REDACTED = "[REDACTED: content_rating exceeds route clearance]"

type _Rule = Callable[[Any, Any], Any]


def _keep(value: Any, rec: Any) -> Any:
    return value


def _stub(value: Any, rec: Any) -> Any:
    return REDACTED if value else value


def _clear(value: Any, rec: Any) -> Any:
    raise AssertionError("cleared fields take their default")


def _speech(value: str | None, rec: Any) -> str | None:
    # Blank speech authorizes nothing, so it must not become a stub that does.
    return REDACTED if value and value.strip() else None


def _stakes(value: Any, rec: Any) -> Any:
    return value and value.model_copy(update={"cost_if_fail": "", "gain_if_succeed": ""})


def _spec(value: Any, rec: Any) -> Any:
    return value and value.model_copy(update={"plain_english_gloss": REDACTED})


def _value(value: Any, rec: Any) -> Any:
    return None if isinstance(value, str) else value


def _props(value: dict[str, Any], rec: EdgeAssertion) -> dict[str, Any]:
    structural = known_edge_props(rec.rel) - EDGE_PROSE_PROPS
    return {k: v for k, v in value.items() if k in structural}


def _all(rule: _Rule, *names: str) -> dict[str, _Rule]:
    return dict.fromkeys(names, rule)


_BASE = {
    **_all(
        _keep,
        "id",
        "frame_id",
        "canon_status",
        "scaffolding",
        "content_rating",
        "provenance",
        "variance",
        "attestation",
        "valid_from_story",
        "valid_until_story",
        "valid_from_page",
        "valid_until_page",
        "supersedes",
    ),
    **_all(_clear, "disposition_reason", "spans", "meta"),
}
_NODE = {**_BASE, **_all(_keep, "kind", "tags"), **_all(_clear, "description")}
_NAMED = {**_NODE, **_all(_keep, "name", "aliases", "lang")}

RATING_RULES: dict[type[BaseModel], dict[str, _Rule]] = {
    Char: {
        **_NAMED,
        **_all(_keep, "public_name", "lifecycle", "external_id"),
        **_all(
            _clear,
            "skills_and_limits",
            "wants",
            "boundaries",
            "voice_notes",
            "motive",
            "wound",
            "social_role",
            "public_role",
            "blind_spots",
        ),
    },
    Place: {**_NAMED, **_all(_keep, "parent_place_id", "external_id")},
    Object: {**_NAMED, **_all(_keep, "unique", "concealed", "condition", "quantity", "external_id")},
    Event: {
        **_NODE,
        **_all(_stub, "summary"),
        **_all(
            _keep,
            "t_story",
            "t_page",
            "location_id",
            "role",
            "track",
            "turn_type",
            "actors",
            "participants",
            "observers",
            "kills",
            "posthumous_actors",
            "mentions",
            "staging_pos",
            "staging_mode",
            "referenced_event_id",
            "external_id",
        ),
        **_all(_clear, "temporal_rel", "duration_mode"),
    },
    Thread: {
        **_NODE,
        **_all(_stub, "summary"),
        **_all(
            _keep,
            "status",
            "affect_type",
            "mode",
            "truth_mode",
            "track",
            "parent_id",
            "setup_event_id",
            "payoff_event_id",
            "deadline",
            "visibility",
            "closed_by",
            "commitment",
            "target_payoff_page",
            "last_touched_page",
            "needs_plant_before_page",
        ),
        **_all(_clear, "projected_outcome", "visible_sign", "closure_note"),
        "stakes": _stakes,
    },
    Fact: {
        **_NODE,
        **_all(_stub, "text"),
        **_all(_keep, "visibility", "truth_mode", "role", "mutability", "decay_after_story"),
        **_all(_clear, "observable_sign"),
    },
    Group: {
        **_NAMED,
        **_all(_keep, "leader_id", "home_place_id", "dissolved"),
        **_all(_clear, "group_kind", "public_face", "impulse"),
    },
    Constraint: {
        **_NODE,
        **_all(_keep, "name", "layer", "rigor", "enforced_by", "forbids_tags"),
        **_all(_stub, "statement", "cost_or_consequence"),
        **_all(_clear, "observable_sign", "exception_or_dissent", "locked_hashes"),
        "formal_spec": _spec,
    },
    EdgeAssertion: {**_BASE, **_all(_keep, "src", "rel", "dst"), "props": _props},
    DeliveryRecord: {
        **_BASE,
        **_all(_keep, "recipient_id", "event_id", "fact_id", "channel", "t_story", "seq", "addressed_to"),
        **_all(_stub, "summary"),
        "speech": _speech,
    },
    BeliefAssertion: {
        **_BASE,
        **_all(
            _keep,
            "holder",
            "target",
            "epistemic_state",
            "acquisition",
            "modality",
            "origin_event_id",
            "source_event",
            "delivery_id",
        ),
        "value": _value,
    },
    ReaderAssertion: {
        **_BASE,
        **_all(
            _keep,
            "target",
            "revealed_at_page",
            "reliability",
            "exposure",
            "omitted_by_narrator",
            "narrator_id",
        ),
        **_all(_clear, "framing"),
    },
    SignalAssertion: {
        **_BASE,
        **_all(_keep, "concept", "target", "t_page", "t_story", "value", "phase", "cycle", "secret"),
        **_all(_clear, "phase_label", "note"),
    },
}


def redact_for_rating(rec: Record, ceiling: ContentRating) -> Record:
    """`rec` as a route cleared up to `ceiling` may see it."""
    if ceiling == "explicit":
        return rec
    if CONTENT_RATING_RANK[rec.content_rating] <= CONTENT_RATING_RANK[ceiling]:
        # A gloss spells out the summaries of the records its rule binds, whatever they are rated.
        if isinstance(rec, Constraint) and rec.formal_spec is not None:
            return rec.model_copy(update={"formal_spec": _spec(rec.formal_spec, rec)})
        return rec
    rules = RATING_RULES[type(rec)]
    changes = {}
    for name, info in type(rec).model_fields.items():
        rule = rules.get(name, _clear)
        changes[name] = (
            info.get_default(call_default_factory=True) if rule is _clear else rule(getattr(rec, name), rec)
        )
    return rec.model_copy(update=changes)
