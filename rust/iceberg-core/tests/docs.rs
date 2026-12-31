//! Progressive-disclosure lookups over the embedded `schema.md` and `errors.md` guides.
use iceberg_core::schema::NODE_KINDS;
use iceberg_core::{
    error_rules, lookup_error, lookup_schema, skill_help, CODES, ERRORS_MD, SCHEMA_MD,
};

#[test]
fn lookup_error_covers_every_rule_and_code() {
    for c in CODES {
        let by_rule = lookup_error(c.rule)
            .unwrap_or_else(|| panic!("missing errors.md section for rule {}", c.rule));
        let by_code = lookup_error(c.code)
            .unwrap_or_else(|| panic!("missing errors.md section for code {}", c.code));
        assert_eq!(by_rule, by_code, "rule {} vs code {}", c.rule, c.code);
        assert!(
            by_rule.starts_with(&format!("## `{}`", c.rule)),
            "section for {} starts unexpectedly: {}",
            c.rule,
            by_rule.lines().next().unwrap_or_default()
        );
        assert!(
            by_rule.contains(&format!("`{}`", c.code)),
            "section for {} does not name code {}",
            c.rule,
            c.code
        );
        // Must not bleed into another `## ` heading.
        assert_eq!(
            by_rule.lines().filter(|l| l.starts_with("## ")).count(),
            1,
            "section for {} includes extra heading",
            c.rule
        );
    }

    // Case-insensitive and whitespace-trimmed lookup
    assert_eq!(
        lookup_error("r6_epistemic_leak"),
        lookup_error("  EPISTEMIC-LEAK-SECRET  ")
    );
    assert!(lookup_error("").is_none());
    assert!(lookup_error("not-a-real-code").is_none());
    assert!(!error_rules().is_empty());
}

#[test]
fn lookup_schema_covers_all_nodes_assertions_and_sections() {
    for kind in NODE_KINDS {
        let section = lookup_schema(kind)
            .unwrap_or_else(|| panic!("missing schema lookup for node kind {kind}"));
        assert!(
            section.contains(&format!("| `{kind}` |")),
            "{kind} lookup missing its row:\n{section}"
        );
        // Case-insensitive
        assert_eq!(lookup_schema(&kind.to_ascii_lowercase()), Some(section));
    }

    // Event, Fact, and Thread include the track/truth_mode legend
    assert!(lookup_schema("Event").unwrap().contains("`track`:"));
    assert!(lookup_schema("Fact").unwrap().contains("`truth_mode`:"));
    assert!(lookup_schema("Thread").unwrap().contains("`track`:"));
    assert!(!lookup_schema("Place").unwrap().contains("`track`:"));

    // All 5 assertion kinds
    for kind in ["Edge", "Delivery", "Belief", "Reader", "Signal"] {
        let section = lookup_schema(kind)
            .unwrap_or_else(|| panic!("missing schema lookup for assertion {kind}"));
        assert!(
            section.contains(&format!("| {kind} |")),
            "{kind} lookup missing its row:\n{section}"
        );
        assert_eq!(lookup_schema(&kind.to_ascii_lowercase()), Some(section));
    }

    // Directives, relations, visibility, spans, and whole sections
    let directives = lookup_schema("directives").unwrap();
    assert!(directives.contains("@reviewed-at") && directives.contains("@allow"));
    assert_eq!(lookup_schema("@allow"), Some(directives));

    let relations = lookup_schema("relations").unwrap();
    assert!(relations.starts_with("## Relations") && relations.contains("`located_at`"));

    let single_rel = lookup_schema("located_at").unwrap();
    assert!(single_rel.contains("`located_at`") && !single_rel.contains("`caused_by`"));

    let visibility = lookup_schema("visibility").unwrap();
    assert!(visibility.contains("| `Fact` |") && visibility.contains("| `Thread` |"));

    let spans = lookup_schema("spans").unwrap();
    assert!(spans.contains("| `spans` |") && spans.contains("`doc_id`"));

    assert!(lookup_schema("line-dsl")
        .unwrap()
        .starts_with("## Line-DSL"));
    assert!(lookup_schema("every-record")
        .unwrap()
        .starts_with("## Every record"));
    assert!(lookup_schema("nodes").unwrap().starts_with("## Nodes"));
    assert!(lookup_schema("assertions")
        .unwrap()
        .starts_with("## Assertions"));

    assert!(lookup_schema("").is_none());
    assert!(lookup_schema("nonexistent_kind").is_none());
}

#[test]
fn skill_help_routes_full_and_filtered_topics() {
    assert_eq!(
        skill_help("schema").unwrap(),
        SCHEMA_MD.replace("\r\n", "\n").trim_end()
    );
    assert_eq!(
        skill_help("errors").unwrap(),
        ERRORS_MD.replace("\r\n", "\n").trim_end()
    );
    assert_eq!(
        skill_help("schema:Event").unwrap(),
        lookup_schema("Event").unwrap()
    );
    assert_eq!(
        skill_help("errors:R6_EPISTEMIC_LEAK").unwrap(),
        lookup_error("R6_EPISTEMIC_LEAK").unwrap()
    );
    assert_eq!(
        skill_help("errors:epistemic-leak-secret").unwrap(),
        lookup_error("R6_EPISTEMIC_LEAK").unwrap()
    );

    let bad_schema = skill_help("schema:Bogus").unwrap_err();
    assert!(bad_schema.contains("Event") && bad_schema.contains("relations"));

    let bad_error = skill_help("errors:no-such-code").unwrap_err();
    assert!(bad_error.contains("R6_EPISTEMIC_LEAK"));

    let bad_topic = skill_help("unknown").unwrap_err();
    assert!(bad_topic.contains("schema") && bad_topic.contains("errors"));
}
