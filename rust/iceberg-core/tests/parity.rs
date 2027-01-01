//! Validator and text fixtures shared with the WASM package.
use iceberg_core::*;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Fixtures {
    cases: Vec<Case>,
    transactions: Vec<Transaction>,
    wire: Vec<Wire>,
    dsl: Vec<Dsl>,
    allows: Vec<Allows>,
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
#[derive(Deserialize)]
struct Dsl {
    name: String,
    files: Vec<(String, String)>,
    maps: RawKbMaps,
    locations: BTreeMap<String, (String, usize)>,
    #[serde(default)]
    passages: Option<BTreeMap<String, (String, usize, String, String)>>,
    stamps: Vec<ReviewedAtDirective>,
    allows: Vec<AllowDirective>,
    errors: Vec<(String, usize, String)>,
}
#[derive(Deserialize)]
struct Allows {
    name: String,
    files: Vec<(String, String)>,
    active: Vec<(String, String, String)>,
    suppressed: Vec<(String, String, usize)>,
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
fn dsl_files() {
    for c in fixtures().dsl {
        let got = parse_dsl_files(&c.files);
        let locations = got
            .locations
            .into_iter()
            .map(|(id, at)| (id, (at.file, at.line)))
            .collect();
        let passages: BTreeMap<_, _> = got
            .passages
            .into_iter()
            .map(|(id, p)| (id, (p.file, p.line, p.paragraph, p.quote)))
            .collect();
        let errors: Vec<_> = got
            .errors
            .into_iter()
            .map(|e| (e.file, e.line, e.code))
            .collect();
        assert_eq!(got.maps, c.maps, "{}", c.name);
        assert_eq!(c.locations, locations, "{}", c.name);
        if let Some(expected_passages) = c.passages {
            assert_eq!(expected_passages, passages, "{}", c.name);
        }
        assert_eq!(got.stamps, c.stamps, "{}", c.name);
        assert_eq!(got.allows, c.allows, "{}", c.name);
        assert_eq!(errors, c.errors, "{}", c.name);
    }
}

#[test]
fn allow_directives() {
    for c in fixtures().allows {
        let parsed = parse_dsl_files(&c.files);
        let found = validate_raw_maps(&parsed.maps, Pack::Fiction, None, None, None).diagnostics;
        let got = apply_allows(found, &parsed.maps, &parsed.allows);
        let active: Vec<_> = got
            .active
            .into_iter()
            .map(|d| (d.code, d.severity, d.subject_id))
            .collect();
        let suppressed: Vec<_> = got
            .suppressed
            .into_iter()
            .map(|s| (s.diagnostic.code, s.diagnostic.subject_id, s.allow.line))
            .collect();
        assert_eq!(active, c.active, "{}", c.name);
        assert_eq!(suppressed, c.suppressed, "{}", c.name);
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
