//! The cases `tests/test_v06_validator_parity.py` runs through the Python bindings.
use iceberg_core::*;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Fixtures {
    cases: Vec<Case>,
    transactions: Vec<Transaction>,
    wire: Vec<Wire>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    pack: Pack,
    maps: RawKbMaps,
    source_texts: Option<Strings>,
    historical_status: Option<BTreeMap<String, Historical>>,
    expected_rule_ids: Vec<(String, String, String)>,
}
#[derive(Deserialize)]
struct Transaction {
    name: String,
    ctx: CommitContext,
    before: RawKbMaps,
    after: RawKbMaps,
    expected: Vec<(String, String, String, String, String)>,
}
#[derive(Deserialize)]
struct Wire {
    map: String,
    record: String,
    valid: bool,
}

fn fixtures() -> Fixtures {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/v06_validator_parity_fixtures.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn golden_cases() {
    for c in fixtures().cases {
        let got = validate_raw_maps(
            &c.maps,
            c.pack,
            c.source_texts.as_ref(),
            c.historical_status.as_ref(),
            None,
        );
        let mut got: Vec<_> = got
            .diagnostics
            .into_iter()
            .map(|d| (d.rule_id, d.severity, d.subject_id))
            .collect();
        let mut expected = c.expected_rule_ids;
        got.sort();
        expected.sort();
        assert_eq!(got, expected, "{}", c.name);
    }
}

#[test]
fn transactions() {
    for t in fixtures().transactions {
        let got =
            validate_transaction(&t.before, &t.after, &t.ctx, Pack::Fiction, None, None, None);
        let mut expected = t.expected;
        expected.sort();
        assert_eq!(
            got.ok,
            expected.iter().all(|e| e.2 == "warning"),
            "{}",
            t.name
        );
        let mut got: Vec<_> = got
            .all_diagnostics
            .into_iter()
            .map(|d| {
                (
                    d.rule_id,
                    d.code,
                    d.severity,
                    d.subject_id,
                    d.field.unwrap_or_default(),
                )
            })
            .collect();
        got.sort();
        assert_eq!(got, expected, "{}", t.name);
    }
}

#[test]
fn wire_records() {
    for w in fixtures().wire {
        let mut maps = RawKbMaps::default();
        let (id, map) = if w.map == "nodes" {
            ("x", &mut maps.nodes)
        } else {
            ("^x", &mut maps.edges)
        };
        map.insert(id.into(), w.record.clone());
        let rejected = validate_raw_maps(&maps, Pack::Core, None, None, None)
            .diagnostics
            .iter()
            .any(|d| d.code == "record-invalid");
        assert_eq!(!rejected, w.valid, "{}", w.record);
    }
}

#[test]
fn codes_are_unique_and_severities_known() {
    let slugs: BTreeSet<_> = CODES.iter().map(|c| c.code).collect();
    assert_eq!(slugs.len(), CODES.len());
    assert!(CODES
        .iter()
        .all(|c| matches!(c.severity, "error" | "warning")));
}
