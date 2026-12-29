"""Tests for GraphKB IDs, Unicode NFC normalization, external-ID codec, Layer 1 DSL, and Layer 2 ops."""

from __future__ import annotations

import unicodedata

import pytest
from pydantic import ValidationError

from iceberg import (
    MAX_ID_LENGTH,
    AssertBeliefOp,
    AssertEdgeOp,
    AssertReaderKnowledgeOp,
    BeliefAssertion,
    Char,
    CommitContext,
    DSLParseError,
    DeliveryRecord,
    EdgeAssertion,
    Fact,
    MemoryKBStore,
    Place,
    QueryContext,
    ReaderAssertion,
    RecordDeliveryOp,
    UpsertNodeOp,
    WriteOpBatch,
    decode_external_id,
    dsl_to_op_batch,
    encode_external_id,
    export_write_op_schema,
    extract_op_batch,
    parse_dsl,
    render_dsl,
    validate_assertion_id,
    validate_node_id,
)


def test_unicode_nfc_extb_jamo_and_trailing_newline_ids():
    # NFD vs NFC normalization collapses to identical canonical ID
    nfd = "c:cafe\u0301"
    nfc = "c:caf\u00e9"
    assert unicodedata.normalize("NFC", nfd) == nfc
    assert validate_node_id(nfd) == nfc
    assert validate_node_id(nfc) == nfc

    # Korean Jamo NFD -> NFC Hangul syllable
    jamo_nfd = "c:\u1100\u1161"  # ᄀ + ᅡ -> 가
    assert validate_node_id(jamo_nfd) == "c:가"

    # CJK Extension B (U+20000 𠀀), ZH, JA, KO
    assert validate_node_id("c:𠀀林渊") == "c:𠀀林渊"
    assert validate_node_id("p:東京/港-1_a") == "p:東京/港-1_a"

    # Trailing newline MUST be rejected (fullmatch, never match+$)
    with pytest.raises(ValueError):
        validate_node_id("c:lin\n")
    with pytest.raises(ValueError):
        validate_assertion_id("^a1\n")

    # Leading digit or whitespace rejected
    with pytest.raises(ValueError):
        validate_node_id("1char")
    with pytest.raises(ValueError):
        validate_node_id("c:lin yuan")

    # Single leading ^ for assertion IDs only
    assert validate_assertion_id("^a1") == "^a1"
    assert validate_assertion_id("^d_林渊:1") == "^d_林渊:1"
    with pytest.raises(ValueError):
        validate_assertion_id("a1")
    with pytest.raises(ValueError):
        validate_assertion_id("^")
    with pytest.raises(ValueError):
        validate_assertion_id("^^a1")
    with pytest.raises(ValueError):
        validate_node_id("^a1")

    # Length limit <= 128 post-NFC (an NFD string > 128 codepoints that normalizes to <= 128 passes)
    nfd_128 = "e\u0301" * MAX_ID_LENGTH
    assert len(nfd_128) == 256
    assert len(validate_node_id(nfd_128)) == MAX_ID_LENGTH
    with pytest.raises(ValueError):
        validate_node_id("a" * (MAX_ID_LENGTH + 1))


@pytest.mark.parametrize(
    "raw",
    [
        "en/wikiplots@22d975c92e1a:123",
        "11명",
        "8번째 나나",
        "Abu Bara al Yemeni",
        "Mr. O'Brien (Jr.)",
        "cafe\u0301",  # non-NFC preserved byte-for-byte
        "𠀀 character #1!",
    ],
)
def test_reversible_external_id_codec(raw: str):
    enc = encode_external_id(raw)
    assert validate_node_id(enc) == enc
    assert decode_external_id(enc) == raw

    enc_prefixed = encode_external_id(raw, prefix="c")
    assert enc_prefixed.startswith("c:ext:")
    assert validate_node_id(enc_prefixed) == enc_prefixed
    assert decode_external_id(enc_prefixed) == raw


def test_write_op_batch_strictness_and_extract_op_batch():
    schema = export_write_op_schema()
    assert "ops" in schema["properties"]
    assert "allow_trust_override" not in schema["properties"]
    assert "branch_id" not in schema["properties"]

    # Rejects model-injected trust override or branch_id
    with pytest.raises(ValidationError):
        WriteOpBatch.model_validate_json('{"ops": [], "allow_trust_override": true}')
    with pytest.raises(ValidationError):
        WriteOpBatch.model_validate_json('{"ops": [], "branch_id": "main"}')

    # Ignores tentative JSON inside <think>...</think> and uses the final fenced block
    raw_llm = (
        '<think>\nMaybe emit:\n```json\n{"ops": [{"op": "upsert_node", "node": {"kind": "Fact", "id": "f:bad", "text": "wrong"}}]}\n```\n'
        "</think>\n"
        "First draft:\n```json\n{\"ops\": [{\"op\": \"upsert_node\", \"node\": {\"kind\": \"Fact\", \"id\": \"f:draft\", \"text\": \"draft\"}}]}\n```\n"
        "Final answer:\n```json\n{\"ops\": [{\"op\": \"upsert_node\", \"node\": {\"kind\": \"Fact\", \"id\": \"f:final\", \"text\": \"final\"}}]}\n```\n"
    )
    batch = extract_op_batch(raw_llm)
    assert len(batch.ops) == 1
    assert isinstance(batch.ops[0], UpsertNodeOp)
    assert batch.ops[0].node.id == "f:final"


def test_dsl_canonical_roundtrip_and_rejection_checks():
    dsl_text = "\n".join(
        [
            "# Comment line",
            ':: c:lin [Char committed] {"name":"林渊","aliases":["Lin Yuan"],"lang":"zh","lifecycle":"alive","provenance":"author_stated"}',
            ':: p:harbor [Place committed] {"name":"Harbor","provenance":"author_stated"}',
            ':: o:key [Object committed] {"name":"Brass Key","unique":true,"provenance":"author_stated"}',
            ':: e:burn [Event committed] {"summary":"Harbor burns","t_story":4,"t_page":4,"location_id":"p:harbor","actors":["c:lin"],"provenance":"text_explicit"}',
            ':: t:arson [Thread committed] {"summary":"Who burned the harbor?","status":"open","setup_event_id":"e:burn","provenance":"text_explicit"}',
            ':: f:oil [Fact committed] {"text":"Lamp oil was spilled","tags":["clue"],"provenance":"text_explicit"}',
            'c:lin -located_at-> p:harbor ^a1 [committed] {"valid_from_story":1,"valid_until_story":5,"provenance":"text_explicit"}',
            'delivery(c:lin, visual_action) ^d1 [committed] {"event_id":"e:burn","summary":"Saw smoke from harbor","t_story":4,"seq":1,"provenance":"text_explicit"}',
            'believes(c:lin, f:oil, knows_true) ^b1 [committed] {"value":true,"acquisition":"observed","source_event":"e:burn","delivery_id":"^d1","provenance":"text_explicit"}',
            'reader_knows(f:oil, 4, reliable) ^r1 [committed] {"provenance":"text_explicit"}',
        ]
    )
    parsed = parse_dsl(dsl_text)
    rendered = render_dsl(parsed)
    reparsed = parse_dsl(rendered)
    assert reparsed == parsed
    assert render_dsl(reparsed) == rendered

    # Rejects duplicate NFC IDs
    dup_dsl = (
        ':: c:cafe\u0301 [Char committed] {"name":"A"}\n'
        ':: c:caf\u00e9 [Char committed] {"name":"B"}\n'
    )
    with pytest.raises(DSLParseError, match="duplicate record ID"):
        parse_dsl(dup_dsl)

    # Rejects conflicting header/body fields
    conflict_dsl = ':: c:lin [Char committed] {"name":"Lin","canon_status":"tentative"}'
    with pytest.raises(DSLParseError, match="conflicting header/body field"):
        parse_dsl(conflict_dsl)

    # Rejects invalid intervals
    bad_interval_dsl = 'c:lin -located_at-> p:harbor ^a1 [committed] {"valid_from_story":5,"valid_until_story":5}'
    with pytest.raises(DSLParseError, match="invalid story interval"):
        parse_dsl(bad_interval_dsl)


def test_dsl_vs_json_mutation_equivalence():
    dsl_text = "\n".join(
        [
            ':: c:lin [Char committed] {"name":"林渊","lang":"zh","provenance":"author_stated"}',
            ':: p:harbor [Place committed] {"name":"Harbor","provenance":"author_stated"}',
            ':: f:clue [Fact committed] {"text":"Tide is low","provenance":"text_explicit"}',
            'c:lin -located_at-> p:harbor ^a1 [committed] {"valid_from_story":1,"valid_until_story":5,"provenance":"text_explicit"}',
            'delivery(c:lin, initial_fact) ^d1 [committed] {"fact_id":"f:clue","summary":"Tide is low","t_story":0,"seq":1,"provenance":"text_explicit"}',
            'believes(c:lin, f:clue, knows_true) ^b1 [committed] {"value":true,"acquisition":"observed","delivery_id":"^d1","provenance":"text_explicit"}',
            'reader_knows(f:clue, 1, reliable) ^r1 [committed] {"provenance":"text_explicit"}',
        ]
    )
    json_batch = WriteOpBatch(
        ops=(
            UpsertNodeOp(node=Char(id="c:lin", name="林渊", lang="zh", provenance="author_stated")),
            UpsertNodeOp(node=Place(id="p:harbor", name="Harbor", provenance="author_stated")),
            UpsertNodeOp(node=Fact(id="f:clue", text="Tide is low", provenance="text_explicit")),
            AssertEdgeOp(
                edge=EdgeAssertion(
                    id="^a1",
                    src="c:lin",
                    rel="located_at",
                    dst="p:harbor",
                    valid_from_story=1,
                    valid_until_story=5,
                    provenance="text_explicit",
                )
            ),
            RecordDeliveryOp(
                delivery=DeliveryRecord(
                    id="^d1",
                    recipient_id="c:lin",
                    fact_id="f:clue",
                    channel="initial_fact",
                    summary="Tide is low",
                    t_story=0,
                    seq=1,
                    provenance="text_explicit",
                )
            ),
            AssertBeliefOp(
                belief=BeliefAssertion(
                    id="^b1",
                    holder="c:lin",
                    target="f:clue",
                    epistemic_state="knows_true",
                    value=True,
                    acquisition="observed",
                    delivery_id="^d1",
                    provenance="text_explicit",
                )
            ),
            AssertReaderKnowledgeOp(
                assertion=ReaderAssertion(
                    id="^r1",
                    target="f:clue",
                    revealed_at_page=1,
                    reliability="reliable",
                    provenance="text_explicit",
                )
            ),
        )
    )

    ctx = CommitContext(max_provenance="author_stated", now_iso="2026-12-26T00:00:00+00:00")
    store_dsl = MemoryKBStore()
    store_json = MemoryKBStore()
    try:
        r1 = store_dsl.commit(dsl_to_op_batch(dsl_text), ctx)
        r2 = store_json.commit(json_batch, ctx)
        assert r1.ok and r2.ok
        assert r1.frontier == r2.frontier == "0:1"
        assert store_dsl.snapshot(QueryContext()) == store_json.snapshot(QueryContext())
        assert store_dsl.export_jsonl() == store_json.export_jsonl()
    finally:
        store_dsl.close()
        store_json.close()


def test_parse_dsl_rejects_formal_spec():
    line = (
        ':: k:lock [Constraint committed] '
        '{"name":"Lock","statement":"No entry.","provenance":"author_stated","formal_spec":null}'
    )
    with pytest.raises(DSLParseError, match="formal_spec"):
        parse_dsl(line)
