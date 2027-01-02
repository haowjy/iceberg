use iceberg_core::*;
use serde_json::{json, Value};

fn put(map: &mut Strings, id: &str, mut v: Value) {
    v["id"] = json!(id);
    map.insert(id.into(), v.to_string());
}
fn update(map: &mut Strings, id: &str, patch: Value) {
    let mut v: Value = serde_json::from_str(&map[id]).unwrap();
    v.as_object_mut()
        .unwrap()
        .extend(patch.as_object().unwrap().clone());
    put(map, id, v);
}
fn edge(m: &mut RawKbMaps, id: &str, a: &str, rel: &str, b: &str) {
    put(&mut m.edges, id, json!({"src":a,"rel":rel,"dst":b}));
}
fn check(m: &RawKbMaps) -> Vec<Diagnostic> {
    validate_raw_maps(m, Pack::Fiction, None, None, None).diagnostics
}
fn rules(m: &RawKbMaps) -> Vec<String> {
    check(m).into_iter().map(|d| d.rule_id).collect()
}
fn tx(a: &RawKbMaps, b: &RawKbMaps) -> TransactionValidationResult {
    validate_transaction(
        a,
        b,
        &CommitContext::default(),
        Pack::Fiction,
        None,
        None,
        None,
    )
}
fn dsl(text: &str) -> RawKbMaps {
    let parsed = parse_dsl_files(&[("test.ikb".into(), text.into())]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    parsed.maps
}
fn setup() -> RawKbMaps {
    let mut m = RawKbMaps::default();
    put(&mut m.nodes, "c", json!({"kind":"Char","name":"C"}));
    put(&mut m.nodes, "f", json!({"kind":"Fact","text":"X"}));
    put(&mut m.nodes, "p", json!({"kind":"Place","name":"P"}));
    put(
        &mut m.nodes,
        "e",
        json!({"kind":"Event","summary":"E","t_story":4}),
    );
    m
}

#[test]
fn invalid_wire_and_actionable_refs() {
    let mut m = setup();
    edge(&mut m, "^bad", "p", "holds", "unknown");
    let result = validate_transaction(
        &setup(),
        &m,
        &CommitContext::default(),
        Pack::Core,
        None,
        Some(&[("^bad".into(), 2)].into()),
        None,
    );
    assert_eq!(result.new_errors.len(), 2);
    let d = &result.new_errors[1];
    assert_eq!(d.rule_id, "R1_DANGLING_REF");
    assert_eq!(d.field.as_deref(), Some("src"));
    assert_eq!(d.actual_kind.as_deref(), Some("Place"));
    assert_eq!(d.expected_kinds, ["Char"]);
    assert_eq!(d.op_index, Some(2));
    assert_eq!(result.new_errors[0].actual_kind.as_deref(), Some("missing"));
    m.edges.clear();
    m.nodes.insert("bad".into(), "{".into());
    put(&mut m.nodes, "other", json!({"kind":"Unknown"}));
    edge(&mut m, "^old", "c", "owns", "p");
    update(&mut m.nodes, "c", json!({"view":"W"}));
    assert_eq!(rules(&m), ["R1_DANGLING_REF"; 4]);
    put(&mut m.reader, "^old", json!({"target":"e"}));
    assert!(rules(&m).iter().any(|r| r == "E4_KIND_IMMUTABILITY"));
}

#[test]
fn span_anchors_and_intervals() {
    let mut m = setup();
    let texts = [("d".into(), "😀 world".into())].into();
    let spans = json!([
        {"doc_id":"d","quote":"😀"},
        {"doc_id":"","quote":"😀"},
        {"doc_id":"d"},
        {"doc_id":"d","quote":"   "},
        {"doc_id":"d","quote":""}
    ]);
    update(
        &mut m.nodes,
        "c",
        json!({"spans":spans,"valid_from_page":4,"valid_until_page":4,"valid_from_story":0,"valid_until_story":-1}),
    );
    let d = validate_raw_maps(&m, Pack::Core, Some(&texts), None, None).diagnostics;
    assert_eq!(
        d.iter()
            .filter(|d| d.rule_id == "E2_INVALID_SPAN")
            .map(|d| d.field.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["spans[1]", "spans[2]", "spans[3]", "spans[4]"]
    );
    assert_eq!(
        d.iter()
            .filter(|d| d.rule_id == "E3_INVALID_INTERVAL")
            .count(),
        2
    );
}

#[test]
fn trust_and_immutability() {
    let mut m = setup();
    let mut n = m.clone();
    put(&mut n.nodes, "c", json!({"kind":"Object","name":"C"}));
    assert_eq!(tx(&m, &n).new_errors[0].rule_id, "E4_KIND_IMMUTABILITY");
    update(&mut m.nodes, "c", json!({"provenance":"author_stated"}));
    assert!(!tx(&m, &setup()).ok);
    assert!(!tx(&setup(), &m).ok);
    let mut memory = setup();
    update(&mut memory.nodes, "f", json!({"provenance":"from_memory"}));
    assert!(!tx(&RawKbMaps::default(), &memory).ok);
    update(&mut memory.nodes, "f", json!({"canon_status":"tentative"}));
    assert!(tx(&RawKbMaps::default(), &memory).ok);
    assert!(!tx(&setup(), &memory).ok);
    assert!(!tx(&memory, &setup()).ok);
    let mut replacement = setup();
    put(
        &mut replacement.nodes,
        "r",
        json!({"kind":"Char","name":"R","supersedes":"c"}),
    );
    update(
        &mut replacement.nodes,
        "c",
        json!({"provenance":"author_stated"}),
    );
    assert!(!tx(&m, &replacement).ok);
}

#[test]
fn committed_delivery_isolation() {
    let mut m = dsl(r#"
:: c [Char committed] {"name":"C"}
:: e [Event committed] {"summary":"E","t_story":4}
delivery(c, visual_action) ^d [tentative] {"event_id":"e","summary":"E"}
believes(c, e, knows_true) ^b [committed] {"source_event":"e","delivery_id":"^d","acquisition":"observed"}
"#);
    assert_eq!(rules(&m), ["R1_DANGLING_REF", "R6_EPISTEMIC_LEAK"]);
    update(&mut m.deliveries, "^d", json!({"canon_status":"committed"}));
    assert!(check(&m).is_empty());
    let mut changed = m.clone();
    update(&mut changed.deliveries, "^d", json!({"summary":"Changed"}));
    assert!(tx(&m, &changed).ok);
}

#[test]
fn warrants() {
    let mut m = setup();
    edge(&mut m, "^a", "e", "refutes", "f");
    edge(&mut m, "^b", "f", "implies", "^a");
    edge(&mut m, "^c", "f", "implies", "^b");
    assert!(check(&m).is_empty());
    edge(&mut m, "^z", "c", "located_at", "p");
    update(&mut m.edges, "^z", json!({"supersedes":"^a"}));
    assert_eq!(rules(&m), ["R7_STALE_DEPENDENCY"]);
    edge(&mut m, "^b", "f", "implies", "^z");
    assert_eq!(rules(&m), ["R1_DANGLING_REF"]);
    edge(&mut m, "^b", "f", "implies", "^c");
    assert_eq!(rules(&m), ["R2_CAUSAL_CYCLE"; 2]);
}

#[test]
fn temporal_exemption_and_large_integers() {
    let mut m = setup();
    put(
        &mut m.nodes,
        "事件",
        json!({"kind":"Event","summary":"雪","t_story":i64::MAX}),
    );
    update(&mut m.nodes, "e", json!({"t_story":i64::MAX-1}));
    edge(&mut m, "^前", "e", "enables", "事件");
    assert!(check(&m).is_empty());
    edge(&mut m, "^後", "事件", "enables", "e");
    assert_eq!(rules(&m), ["R2_CAUSAL_CYCLE"; 2]);
    m.edges.remove("^前");
    assert_eq!(rules(&m), ["R3_TEMPORAL_PARADOX"]);
    update(&mut m.edges, "^後", json!({"props":{"anachrony":true}}));
    assert_eq!(tx(&setup(), &m).new_errors[0].rule_id, "E1_TRUST_VIOLATION");
    let ctx = CommitContext {
        allow_anachrony_exemption: true,
        ..Default::default()
    };
    let res = validate_transaction(&setup(), &m, &ctx, Pack::Fiction, None, None, None);
    assert!(res.ok);
    assert_eq!(res.warnings[0].rule_id, "R3_TEMPORAL_PARADOX");
}

#[test]
fn fiction_conflicts_and_pack() {
    let mut m = setup();
    put(&mut m.nodes, "q", json!({"kind":"Place","name":"Q"}));
    put(&mut m.nodes, "d", json!({"kind":"Char","name":"D"}));
    put(
        &mut m.nodes,
        "o",
        json!({"kind":"Object","name":"O","unique":true}),
    );
    put(
        &mut m.nodes,
        "g",
        json!({"kind":"Group","name":"G","leader_id":"c"}),
    );
    update(
        &mut m.nodes,
        "c",
        json!({"lifecycle":"dead","valid_from_story":2}),
    );
    update(&mut m.nodes, "e", json!({"actors":["c"]}));
    for (i, c) in ["c", "d"].iter().enumerate() {
        edge(&mut m, &format!("^h{i}"), c, "holds", "o");
        edge(&mut m, &format!("^x{i}"), c, "controls", "p");
        update(
            &mut m.edges,
            &format!("^x{i}"),
            json!({"props":{"exclusive":true}}),
        );
    }
    edge(&mut m, "^p", "c", "located_at", "p");
    edge(&mut m, "^q", "c", "located_at", "q");
    assert_eq!(
        rules(&m),
        [
            "F2_EXCLUSIVE_CONTROL_CONFLICT",
            "F3_DEAD_LEADER_OR_DISSOLVED_GROUP",
            "R4_SPATIAL_CYCLE_AND_MULTI_LOC",
            "R5_DEAD_ACTOR_ACTING",
            "R8_DUPLICATE_UNIQUE_CUSTODY"
        ]
    );
    assert!(validate_raw_maps(&m, Pack::Core, None, None, None)
        .diagnostics
        .is_empty());
}

#[test]
fn violations_exemptions_and_forbidden_tags() {
    for kind in ["Char", "Group"] {
        let mut m = dsl(&format!(
            r#"
:: a [{kind} committed] {{"name":"A"}}
:: r [Constraint committed] {{"name":"R","statement":"No","layer":"contract","tags":["x"],"forbids_tags":["x"],"cost_or_consequence":"Fine"}}
"#
        ));
        assert!(check(&m).is_empty());
        edge(&mut m, "^v", "a", "violates", "r");
        update(&mut m.edges, "^v", json!({"props":{"cost_paid":true}}));
        assert_eq!(rules(&m), ["F1_HARD_CONSTRAINT_BREACH"]);
        assert!(!check(&m)[0].message.contains("cost_paid"));
        update(&mut m.nodes, "r", json!({"layer":"diegetic"}));
        assert!(check(&m).is_empty());
        edge(&mut m, "^v", "a", "violates", "r");
        assert!(check(&m)[0].message.contains("cost_paid"));
        edge(&mut m, "^x", "a", "bound_by", "r");
        update(&mut m.edges, "^x", json!({"props":{"exempt":true}}));
        assert!(check(&m).is_empty());
    }
}

#[test]
fn lineage_cycles_and_reopening() {
    let mut m = dsl(r#"
:: c [Char committed] {"name":"C"}
:: f [Fact rejected] {"text":"X"}
:: t [Thread committed] {"summary":"T","status":"refuted","closed_by":["f"]}
"#);
    assert_eq!(rules(&m), ["R7_REOPENABLE_BRANCH"]);
    for id in ["a", "b"] {
        put(
            &mut m.nodes,
            id,
            json!({"kind":"Fact","text":"X","supersedes":"c"}),
        );
    }
    assert_eq!(rules(&m)[1], "R9_DUPLICATE_SUCCESSOR");
    update(&mut m.nodes, "a", json!({"supersedes":"b"}));
    update(&mut m.nodes, "b", json!({"supersedes":"a"}));
    assert_eq!(rules(&m)[1], "R9_SUPERSESSION_CYCLE");
}

#[test]
fn delta_tracks_pass_not_display_or_operation() {
    let mut m = setup();
    edge(&mut m, "^x", "c", "located_at", "unknown");
    update(&mut m.edges, "^x", json!({"canon_status":"tentative"}));
    let mut n = m.clone();
    update(&mut n.nodes, "p", json!({"name":"Updated"}));
    let res = tx(&m, &n);
    assert!(res.ok);
    assert_eq!(res.pre_existing_errors.len(), 1);
    update(&mut n.nodes, "p", json!({"provenance":"author_stated"}));
    assert_eq!(tx(&m, &n).new_errors[0].rule_id, "E1_TRUST_VIOLATION");
    update(&mut n.edges, "^x", json!({"canon_status":"committed"}));
    assert_eq!(tx(&m, &n).new_errors[1].rule_id, "R1_DANGLING_REF");
}

#[test]
fn three_way_merge() {
    let base = setup();
    let (mut target, mut branch) = (base.clone(), base.clone());
    let merge = |t: &RawKbMaps, b: &RawKbMaps| {
        plan_merge(&base, t, b, &CommitContext::default(), Pack::Fiction, None)
    };
    update(&mut target.nodes, "c", json!({"name":"New"}));
    update(&mut branch.nodes, "p", json!({"name":"Other"}));
    let clean = merge(&target, &branch);
    assert!(clean.ok);
    assert_eq!(clean.merged_maps.nodes["p"], branch.nodes["p"]);
    assert_eq!(clean.merged_maps.nodes["c"], target.nodes["c"]);
    branch
        .nodes
        .insert("c".into(), format!("  {}", target.nodes["c"]));
    assert!(merge(&target, &branch).ok);
    update(&mut branch.nodes, "c", json!({"name":"Conflict"}));
    assert_eq!(merge(&target, &branch).conflicts[0].kind, "key_conflict");
    branch = base.clone();
    put(
        &mut target.nodes,
        "x",
        json!({"kind":"Fact","text":"X","supersedes":"f"}),
    );
    put(
        &mut branch.nodes,
        "y",
        json!({"kind":"Fact","text":"Y","supersedes":"f"}),
    );
    assert_eq!(
        merge(&target, &branch).conflicts[0].kind,
        "lineage_conflict"
    );
    branch = base.clone();
    edge(&mut branch, "^a", "f", "about", "c");
    let invalid = merge(&target, &branch);
    assert!(!invalid.ok && invalid.conflicts.is_empty() && !invalid.validation.ok);
}

#[test]
fn remembered_history_and_signal_propagation() {
    let mut m = setup();
    put(&mut m.reader, "^r", json!({"target":"old"}));
    put(
        &mut m.signals,
        "^s",
        json!({"target":"^r","concept":"danger","value":0.9}),
    );
    let history = [("old".into(), Historical::Superseded)].into();
    let result = validate_raw_maps(&m, Pack::Core, None, Some(&history), None);
    assert_eq!(result.diagnostics.len(), 2);
    assert!(result
        .diagnostics
        .iter()
        .all(|d| d.rule_id == "R7_STALE_DEPENDENCY" && d.severity == "warning"));
    update(&mut m.reader, "^r", json!({"target":"f"}));
    assert!(check(&m).is_empty());
    let result = validate_raw_maps(&m, Pack::Core, None, None, Some(&["f".into()]));
    assert_eq!(result.diagnostics.len(), 2);
}

#[test]
fn explicit_sightline_and_secret_delivery() {
    let mut m = setup();
    put(&mut m.nodes, "q", json!({"kind":"Place","name":"Q"}));
    update(&mut m.nodes, "e", json!({"location_id":"q"}));
    put(
        &mut m.beliefs,
        "^b",
        json!({"holder":"c","target":"e","source_event":"e","epistemic_state":"knows_true","acquisition":"observed"}),
    );
    edge(&mut m, "^loc", "c", "located_at", "p");
    edge(&mut m, "^view", "p", "sightline_to", "q");
    assert!(check(&m).is_empty());
    edge(&mut m, "^door", "q", "connected_to", "p");
    update(&mut m.edges, "^door", json!({"props":{"door":"closed"}}));
    assert!(check(&m).is_empty());
    m.edges.remove("^view");
    assert_eq!(rules(&m), ["R6_EPISTEMIC_LEAK"]);
    update(&mut m.nodes, "f", json!({"visibility":"secret"}));
    put(&mut m.nodes, "c2", json!({"kind":"Char","name":"B"}));
    update(
        &mut m.beliefs,
        "^b",
        json!({"target":"f","delivery_id":"^d","valid_from_story":3}),
    );
    put(
        &mut m.sayings,
        "^d",
        json!({"speaker":"c2","target":"f","how":"asserts","to":["c"],"private":true,"words":"secret","t_story":4}),
    );
    assert_eq!(rules(&m), ["R6_EPISTEMIC_LEAK"]);
    update(&mut m.beliefs, "^b", json!({"valid_from_story":4}));
    assert!(check(&m).is_empty());
}

#[test]
fn direct_presence_and_silent_secret_observation() {
    for role in ["actors", "participants", "observers"] {
        let m = dsl(&format!(
            r#"
:: c:alice [Char committed] {{"name":"Alice"}}
:: f:plain [Fact committed] {{"text":"Plain"}}
:: f:secret [Fact committed] {{"text":"Torn ledger","visibility":"secret"}}
:: e:vault [Event committed] {{"summary":"Vault entry","t_story":30,"{role}":["c:alice"]}}
f:secret -about-> e:vault ^about [committed] {{}}
believes(c:alice, f:secret, knows_true) ^bs [committed] {{"source_event":"e:vault","acquisition":"observed","valid_from_story":30}}
believes(c:alice, f:plain, knows_true) ^bp [committed] {{"source_event":"e:vault","acquisition":"observed","valid_from_story":30}}
"#
        ));
        assert!(check(&m).is_empty(), "direct presence via {role}");
    }

    // Bypasses: (a) unrelated event without `about`, (b) overheard via `sound_bleeds_to`,
    // (c) `told_by` with `visual_action` delivery, (d) belief predates event, (e) dream event.
    let cases: &[(&str, &[&str])] = &[
        (
            r#"
:: c:bob [Char committed] {"name":"Bob"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:ev [Event committed] {"summary":"Other","t_story":30,"actors":["c:bob"]}
believes(c:bob, f:s, knows_true) ^b [committed] {"source_event":"e:ev","acquisition":"observed","valid_from_story":30}
"#,
            &["R6_EPISTEMIC_LEAK"],
        ),
        (
            r#"
:: c:a [Char committed] {"name":"Alice"}
:: c:b [Char committed] {"name":"Bob"}
:: p:v [Place committed] {"name":"Vault"}
:: p:h [Place committed] {"name":"Hall"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:v [Event committed] {"summary":"Vault","t_story":30,"location_id":"p:v","actors":["c:a"]}
f:s -about-> e:v ^about [committed] {}
c:b -located_at-> p:h ^loc [committed] {}
p:v -sound_bleeds_to-> p:h ^bleed [committed] {}
believes(c:b, f:s, knows_true) ^b [committed] {"source_event":"e:v","acquisition":"observed","valid_from_story":30}
"#,
            &["R6_EPISTEMIC_LEAK"],
        ),
        (
            r#"
:: c:a [Char committed] {"name":"Ann"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:v [Event committed] {"summary":"E","t_story":4}
delivery(c:a, visual_action) ^d [committed] {"fact_id":"f:s","event_id":"e:v","summary":"Saw","t_story":4}
believes(c:a, f:s, knows_true) ^b [committed] {"source_event":"e:v","delivery_id":"^d","acquisition":"told_by","valid_from_story":4}
"#,
            &["R6_EPISTEMIC_LEAK"],
        ),
        (
            r#"
:: c:a [Char committed] {"name":"Ann"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:v [Event committed] {"summary":"E","t_story":30,"actors":["c:a"]}
f:s -about-> e:v ^about [committed] {}
believes(c:a, f:s, knows_true) ^b [committed] {"source_event":"e:v","acquisition":"observed","valid_from_story":29}
"#,
            &["R6_EPISTEMIC_LEAK"],
        ),
        (
            r#"
:: c:a [Char committed] {"name":"Ann"}
:: f:p [Fact committed] {"text":"Plain"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:sleep [Event committed] {"summary":"Sleep","t_story":30,"actors":["c:a"]}
:: e:v [Event committed] {"summary":"Dream","frame_id":"e:sleep","t_story":30,"actors":["c:a"]}
f:s -about-> e:v ^about [committed] {}
believes(c:a, f:s, knows_true) ^bs [committed] {"source_event":"e:v","acquisition":"observed","valid_from_story":30}
believes(c:a, f:p, knows_true) ^bp [committed] {"source_event":"e:v","acquisition":"observed","valid_from_story":30}
"#,
            &["R6_EPISTEMIC_LEAK", "R6_EPISTEMIC_LEAK"],
        ),
    ];
    for (src, expected) in cases {
        assert_eq!(rules(&dsl(src)), *expected);
    }
}

#[test]
fn unresolved_refutation_warning_and_resolutions() {
    let base = || {
        dsl(r#"
:: f:1 [Fact committed] {"text":"Door was locked"}
:: f:2 [Fact committed] {"text":"Door was open"}
f:1 -refutes-> f:2 ^ref [committed] {}
"#)
    };
    let diags = check(&base());
    assert_eq!(diags.len(), 1);
    assert_eq!(
        (
            diags[0].rule_id.as_str(),
            diags[0].code.as_str(),
            diags[0].severity.as_str(),
            diags[0].subject_id.as_str(),
        ),
        (
            "R7_UNRESOLVED_CONTRADICTION",
            "unresolved-refutation",
            "warning",
            "^ref",
        )
    );

    let cleared = |clean: bool, patch: &dyn Fn(&mut RawKbMaps)| {
        let mut m = base();
        patch(&mut m);
        if clean {
            assert!(
                check(&m).is_empty(),
                "resolution should leave no diagnostics"
            );
        } else {
            assert!(
                !rules(&m).iter().any(|r| r == "R7_UNRESOLVED_CONTRADICTION"),
                "resolution should clear warning"
            );
        }
    };
    cleared(false, &|m| {
        put(
            &mut m.nodes,
            "f:3",
            json!({"kind":"Fact","text":"Door was ajar","supersedes":"f:2"}),
        )
    });
    cleared(false, &|m| {
        update(&mut m.nodes, "f:2", json!({"canon_status":"tentative"}))
    });
    cleared(true, &|m| {
        update(&mut m.nodes, "f:1", json!({"valid_until_story":10}));
        update(&mut m.nodes, "f:2", json!({"valid_from_story":10}));
    });
    cleared(true, &|m| {
        for frame in ["frame:a", "frame:b"] {
            put(
                &mut m.nodes,
                frame,
                json!({"kind":"Event","summary":"Tale"}),
            );
        }
        update(&mut m.nodes, "f:1", json!({"frame_id":"frame:a"}));
        update(&mut m.nodes, "f:2", json!({"frame_id":"frame:b"}));
    });
    for role in ["claim", "alibi", "red_herring", "evidence", "tombstone"] {
        cleared(true, &|m| {
            update(&mut m.nodes, "f:2", json!({"role": role}))
        });
    }
}

#[test]
fn quote_span_literal_verification() {
    let mut m = setup();
    let texts = [(
        "doc:1".into(),
        "héllo 😀\r\n<!-- note --> world world".into(),
    )]
    .into();
    let spans = json!([
        {"doc_id":"doc:1","quote":"héllo 😀 world"},
        {"doc_id":"doc:1","quote":"world"},
        {"doc_id":"doc:1","quote":"absent"},
        {"doc_id":"doc:missing","quote":"anything"}
    ]);
    update(&mut m.nodes, "f", json!({"spans": spans}));
    let diags = validate_raw_maps(&m, Pack::Core, Some(&texts), None, None).diagnostics;
    let bad: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "R11_SPAN_QUOTE")
        .map(|d| {
            (
                d.field.as_deref().unwrap(),
                d.code.as_str(),
                d.severity.as_str(),
            )
        })
        .collect();
    assert_eq!(
        bad,
        [
            ("spans[1]", "span-quote-ambiguous", "warning"),
            ("spans[2]", "span-quote-missing", "warning"),
            ("spans[3]", "span-quote-missing", "warning"),
        ]
    );
}

#[test]
fn required_node_fields_error_at_deserialization() {
    assert!(serde_json::from_str::<schema::Char>("{}").is_err());
    assert!(serde_json::from_str::<schema::Place>("{}").is_err());
    assert!(serde_json::from_str::<schema::Object>("{}").is_err());
    assert!(serde_json::from_str::<schema::Event>("{}").is_err());
    assert!(serde_json::from_str::<schema::Thread>("{}").is_err());
    assert!(serde_json::from_str::<schema::Fact>("{}").is_err());
    assert!(serde_json::from_str::<schema::Group>("{}").is_err());
    assert!(serde_json::from_str::<schema::Constraint>("{}").is_err());
    assert!(serde_json::from_str::<schema::Part>("{}").is_err());

    for (line, expected) in [
        (":: c [Char committed] {}", "missing field `name`"),
        (":: p [Place committed] {}", "missing field `name`"),
        (":: o [Object committed] {}", "missing field `name`"),
        (":: g [Group committed] {}", "missing field `name`"),
        (":: e [Event committed] {}", "missing field `summary`"),
        (":: t [Thread committed] {}", "missing field `summary`"),
        (":: part [Part committed] {}", "missing field `summary`"),
        (":: f [Fact committed] {}", "missing field `text`"),
        (
            r#":: k [Constraint committed] {"name":"K"}"#,
            "missing field `statement`",
        ),
    ] {
        let diags = check(&dsl(line));
        assert_eq!(diags.len(), 1, "{line}");
        assert!(
            diags[0].message.contains(expected),
            "{line}: got {:?}",
            diags[0].message
        );
    }
}

#[test]
fn overlapping_claims_order_advice_by_id() {
    let m = dsl(r#"
:: c [Char committed] {"name":"C"}
:: d [Char committed] {"name":"D"}
:: p [Place committed] {"name":"P"}
:: q [Place committed] {"name":"Q"}
:: o [Object committed] {"name":"O","unique":true}
c -located_at-> p ^loc_b [committed] {"valid_from_story":5}
c -located_at-> q ^loc_a [committed] {"valid_from_story":5}
c -holds-> o ^hold_b [committed] {"valid_from_story":5}
d -holds-> o ^hold_a [committed] {"valid_from_story":5}
"#);
    // Repeated runs construct fresh HashMaps with new random seeds; tie-breaking must never flip.
    for _ in 0..100 {
        let diags = check(&m);
        let loc = diags
            .iter()
            .find(|d| d.rule_id == "R4_SPATIAL_CYCLE_AND_MULTI_LOC")
            .unwrap();
        assert_eq!(
            loc.advice.as_deref(),
            Some("Give ^loc_a and ^loc_b different starts, or correct one")
        );
        let hold = diags
            .iter()
            .find(|d| d.rule_id == "R8_DUPLICATE_UNIQUE_CUSTODY")
            .unwrap();
        assert_eq!(
            hold.advice.as_deref(),
            Some("Give ^hold_a and ^hold_b different starts, or correct one")
        );
    }
}

#[test]
fn saying_secret_boundary_and_schema_guards() {
    // Public saying at an event Alice attends authorizes secret knowledge.
    let public_ok = dsl(r#"
:: c:alice [Char committed] {"name":"Alice"}
:: c:bob [Char committed] {"name":"Bob"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:room [Event committed] {"summary":"Talk","t_story":5,"actors":["c:bob"],"observers":["c:alice"]}
says(c:bob, f:s, asserts) ^say [committed] {"event_id":"e:room","words":"The key is under the stair."}
believes(c:alice, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^say","valid_from_story":5}
"#);
    assert!(check(&public_ok).is_empty(), "{:?}", check(&public_ok));

    let mut postponed = public_ok.clone();
    update(
        &mut postponed.nodes,
        "e:room",
        json!({"valid_from_story":6}),
    );
    assert_eq!(rules(&postponed), ["R6_EPISTEMIC_LEAK"]);

    // Each boundary bypass must fail with R6_EPISTEMIC_LEAK.
    let bypasses: &[(&str, &str)] = &[
        (
            "private_blocks_bystander",
            r#"
:: c:alice [Char committed] {"name":"Alice"}
:: c:bob [Char committed] {"name":"Bob"}
:: c:cat [Char committed] {"name":"Cat"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: e:room [Event committed] {"summary":"Whisper","t_story":5,"actors":["c:bob","c:cat"],"observers":["c:alice"]}
says(c:bob, f:s, asserts) ^say [committed] {"event_id":"e:room","to":["c:cat"],"private":true,"words":"Under the stair."}
believes(c:alice, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^say","valid_from_story":5}
"#,
        ),
        (
            "blank_words",
            r#"
:: c:alice [Char committed] {"name":"Alice"}
:: c:bob [Char committed] {"name":"Bob"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
says(c:bob, f:s, asserts) ^say [committed] {"to":["c:alice"],"private":true,"words":"   "}
believes(c:alice, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^say"}
"#,
        ),
        (
            "hides_cannot_authorize",
            r#"
:: c:alice [Char committed] {"name":"Alice"}
:: c:bob [Char committed] {"name":"Bob"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
says(c:bob, f:s, hides) ^say [committed] {"to":["c:alice"],"private":true,"words":"Nothing happened."}
believes(c:alice, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^say"}
"#,
        ),
        (
            "an_evasion_about_its_own_event_cannot_authorize",
            r#"
:: c:alice [Char committed] {"name":"Alice"}
:: c:bob [Char committed] {"name":"Bob"}
:: e:x [Event committed] {"summary":"Theft","t_story":1,"actors":["c:bob"]}
says(c:bob, e:x, hides) ^say [committed] {"event_id":"e:x","to":["c:alice"],"private":true,"words":"What a day."}
believes(c:alice, e:x, knows_true) ^b [committed] {"acquisition":"observed","delivery_id":"^say"}
"#,
        ),
        (
            "narrator_voice_cannot_authorize",
            r#"
:: c:alice [Char committed] {"name":"Alice"}
:: v:nar [Voice committed] {"name":"Narrator","person":"third","tense":"past"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
says(v:nar, f:s, asserts) ^say [committed] {"to":["c:alice"],"words":"Under the stair."}
believes(c:alice, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^say"}
"#,
        ),
        (
            "self_spoken_cannot_authorize",
            r#"
:: c:alice [Char committed] {"name":"Alice"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
says(c:alice, f:s, asserts) ^say [committed] {"to":["c:alice"],"private":true,"words":"Under the stair."}
believes(c:alice, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^say"}
"#,
        ),
        (
            "wrong_target_fact",
            r#"
:: c:alice [Char committed] {"name":"Alice"}
:: c:bob [Char committed] {"name":"Bob"}
:: f:s [Fact committed] {"text":"Secret","visibility":"secret"}
:: f:other [Fact committed] {"text":"Weather","visibility":"common"}
says(c:bob, f:other, asserts) ^say [committed] {"to":["c:alice"],"private":true,"words":"It rained."}
believes(c:alice, f:s, knows_true) ^b [committed] {"acquisition":"told_by","delivery_id":"^say"}
"#,
        ),
    ];
    for (name, text) in bypasses {
        assert_eq!(rules(&dsl(text)), ["R6_EPISTEMIC_LEAK"], "{name}");
    }

    // Schema guards on Saying and Part.distance.
    for (line, needle) in [
        (
            r#"says(c:a, f:s, likens) ^s [committed] {"words":"Like fire"}"#,
            "likens requires 'as'",
        ),
        (
            r#"says(c:a, f:s, asserts) ^s [committed] {"as":"i:fire","words":"Fire"}"#,
            "only for how='likens'",
        ),
        (
            r#":: part:a [Part committed] {"summary":"Ch 1","distance":6}"#,
            "must be 1..=5",
        ),
        (
            r#":: part:a [Part committed] {"summary":"Ch 1","distance":0}"#,
            "must be 1..=5",
        ),
    ] {
        let diags = check(&dsl(line));
        assert!(
            diags.iter().any(|d| d.message.contains(needle)),
            "{line}: got {diags:?}"
        );
    }
}

#[test]
fn voice_knowledge_and_part_perspective_warnings() {
    // Voice with char_id defaults to knows=own: speaking about an unknown secret warns.
    let mut m = dsl(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: v:ann [Voice committed] {"name":"Ann narrating","char_id":"c:ann","person":"first","tense":"past"}
:: f:secret [Fact committed] {"text":"Bo took the ring","visibility":"secret"}
says(v:ann, f:secret, asserts) ^s [committed] {"t_page":2,"t_story":2,"words":"Bo took the ring."}
"#);
    assert_eq!(rules(&m), ["R12_VOICE_KNOWLEDGE"]);
    // If Ann only learns the secret at a later story time, R12 still fires and names the later belief.
    let later = dsl(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: v:ann [Voice committed] {"name":"Ann narrating","char_id":"c:ann"}
:: f:secret [Fact committed] {"text":"Bo took the ring","visibility":"secret"}
delivery(c:ann, initial_fact) ^d [committed] {"fact_id":"f:secret","t_story":9,"summary":"Later"}
believes(c:ann, f:secret, knows_true) ^b_later [committed] {"acquisition":"initial","delivery_id":"^d","valid_from_story":9}
says(v:ann, f:secret, asserts) ^s [committed] {"t_page":2,"t_story":2,"words":"Bo took the ring."}
"#);
    let later_diags = check(&later);
    assert_eq!(rules(&later), ["R12_VOICE_KNOWLEDGE"]);
    assert!(
        later_diags[0].message.contains("^b_later"),
        "{:?}",
        later_diags
    );
    // A Voice saying is always narration (even with char_id and no person/tense), never authorizes a secret for listeners.
    let voice_cannot_authorize = dsl(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: v:bo [Voice committed] {"name":"Bo's voice","char_id":"c:bo"}
:: e:talk [Event committed] {"summary":"Talk","t_page":2,"t_story":2,"actors":["c:ann","c:bo"]}
:: f:secret [Fact committed] {"text":"Bo took the ring","visibility":"secret"}
delivery(c:bo, initial_fact) ^d_bo [committed] {"fact_id":"f:secret","summary":"Bo did it"}
believes(c:bo, f:secret, knows_true) ^b_bo [committed] {"acquisition":"initial","delivery_id":"^d_bo"}
says(v:bo, f:secret, asserts) ^nar [committed] {"event_id":"e:talk","words":"Bo took the ring."}
believes(c:ann, f:secret, knows_true) ^b_ann [committed] {"acquisition":"told_by","delivery_id":"^nar"}
"#);
    assert_eq!(rules(&voice_cannot_authorize), ["R6_EPISTEMIC_LEAK"]);

    update(&mut m.nodes, "v:ann", json!({"knows":"everything"}));
    assert!(check(&m).is_empty());

    // Part.seen_by inherited down to child Part; grandchild override clears warning for its pages.
    let inherited = dsl(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: part:act [Part committed] {"summary":"Act 1","from_page":1,"seen_by":"c:ann"}
:: part:sc1 [Part committed] {"summary":"Scene 1","parent_id":"part:act","from_page":2}
:: part:sc2 [Part committed] {"summary":"Scene 2","parent_id":"part:act","from_page":5,"seen_by":"c:bo"}
:: e:missing [Event committed] {"summary":"Bo alone","t_page":3,"actors":["c:bo"]}
:: e:overridden [Event committed] {"summary":"Bo alone in sc2","t_page":6,"actors":["c:bo"]}
"#);
    let diags = check(&inherited);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].rule_id, "R13_PART_PERSPECTIVE");
    assert_eq!(diags[0].subject_id, "e:missing");
}

#[test]
fn problem_rationalizes_and_keep_guards() {
    // Open rationalizes accepts any record on either side; Problem validates `on` and `because_of`.
    let clean = dsl(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: f:premise [Fact committed] {"text":"The bridge is out"}
:: t:crossing [Thread committed] {"summary":"How to cross"}
:: e:detour [Event committed] {"summary":"Ann takes the gorge"}
c:ann -rationalizes-> t:crossing ^rat1 [committed] {}
^rat1 -rationalizes-> f:premise ^rat2 [committed] {}
:: prob:1 [Problem committed] {"text":"Feels forced","on":["e:detour"],"because_of":["f:premise"],"tried":["cut a line","moved it earlier"]}
"#);
    assert!(check(&clean).is_empty(), "{:?}", check(&clean));

    // Dangling reference on Problem emits ref-missing; fixed Problem allows superseded target.
    let bad = dsl(r#"
:: f:old [Fact committed] {"text":"Old"}
:: f:new [Fact committed] {"text":"New","supersedes":"f:old"}
:: prob:open_old [Problem committed] {"text":"Still open","because_of":["f:old"]}
:: prob:fixed_old [Problem committed] {"text":"Done","because_of":["f:old"],"status":"fixed"}
:: prob:missing [Problem committed] {"text":"Missing","on":["e:nope"]}
"#);
    let mut got: Vec<_> = check(&bad)
        .into_iter()
        .map(|d| (d.subject_id, d.code, d.field.unwrap_or_default()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("prob:missing".into(), "ref-missing".into(), "on".into()),
            (
                "prob:open_old".into(),
                "ref-inactive".into(),
                "because_of".into()
            ),
        ]
    );

    // Author can mark keep on a Delivery or invariant Fact without triggering immutability/retcon errors;
    // a model cannot set, clear, remove, retire, or supersede a kept record.
    let before = dsl(r#"
:: c:ann [Char committed] {"name":"Ann"}
:: f:inv [Fact committed] {"text":"Iron burns","mutability":"invariant","provenance":"author_stated"}
delivery(c:ann, initial_fact) ^d [committed] {"fact_id":"f:inv","summary":"Ann always knew"}
"#);
    let mut after_author_keep = before.clone();
    update(&mut after_author_keep.nodes, "f:inv", json!({"keep": true}));
    update(
        &mut after_author_keep.deliveries,
        "^d",
        json!({"keep": true}),
    );
    let author_ctx = CommitContext {
        max_provenance: Provenance::AuthorStated,
        allow_trust_override: true,
        ..CommitContext::default()
    };
    let ok = validate_transaction(
        &before,
        &after_author_keep,
        &author_ctx,
        Pack::Fiction,
        None,
        None,
        None,
    );
    assert!(ok.ok, "{:?}", ok.all_diagnostics);

    let model_ctx = CommitContext::default();
    let set_by_model = validate_transaction(
        &before,
        &after_author_keep,
        &model_ctx,
        Pack::Fiction,
        None,
        None,
        None,
    );
    assert!(!set_by_model.ok);
    let codes: Vec<_> = set_by_model
        .new_errors
        .iter()
        .map(|d| (d.subject_id.as_str(), d.code.as_str()))
        .collect();
    assert!(codes.contains(&("f:inv", "keep-unauthored")), "{codes:?}");
    assert!(codes.contains(&("^d", "keep-unauthored")), "{codes:?}");
}

#[test]
fn a_model_cannot_trim_a_joint_reason_for_a_keep() {
    let before = dsl(r#"
:: a [Fact committed] {"text":"A"}
:: b [Fact committed] {"text":"B"}
:: c [Fact committed] {"text":"C","keep":true}
c -depends_on-> a + b ^both [committed] {}
"#);
    let mut after = before.clone();
    update(&mut after.edges, "^both", json!({"dst":"a"}));
    assert!(tx(&before, &after)
        .new_errors
        .iter()
        .any(|d| d.code == "keep-unauthored"));
    let mut reordered = before.clone();
    update(&mut reordered.edges, "^both", json!({"dst":["b","a"]}));
    assert!(tx(&before, &reordered).new_errors.is_empty());
}

#[test]
fn joint_caused_by_checks_cycles_and_dsl_rejects_bad_joint_edges() {
    let cycle = dsl(r#"
:: a [Event committed] {"summary":"A"}
:: b [Event committed] {"summary":"B"}
:: c [Event committed] {"summary":"C"}
a -caused_by-> b + c ^ab [committed] {}
c -caused_by-> a ^ca [committed] {}
"#);
    let diags = validate_raw_maps(&cycle, Pack::Core, None, None, None).diagnostics;
    assert!(diags.iter().any(|d| d.code == "causal-cycle"), "{diags:?}");

    for bad in [
        ":: a [Fact committed] {\"text\":\"A\"}\n:: b [Fact committed] {\"text\":\"B\"}\na -depends_on-> b + b ^dup [committed] {}\n",
        ":: a [Char committed] {\"name\":\"A\"}\n:: p1 [Place committed] {\"name\":\"P1\"}\n:: p2 [Place committed] {\"name\":\"P2\"}\na -located_at-> p1 + p2 ^bad [committed] {}\n",
    ] {
        let maps = dsl(bad);
        let diags = validate_raw_maps(&maps, Pack::Core, None, None, None).diagnostics;
        assert!(diags.iter().any(|d| d.code == "record-invalid"), "{diags:?}");
    }
}

#[test]
fn kept_content_and_support_survive_model_transactions() {
    let base = dsl(r#"
:: f:p [Fact committed] {"text":"The only key"}
:: e:a [Event committed] {"summary":"The delay"}
:: e:b [Event committed] {"summary":"The descent","keep":true}
e:a -depends_on-> f:p ^first [committed] {}
e:b -depends_on-> e:a ^second [committed] {}
"#);
    let denied = |after: &RawKbMaps| {
        let result = tx(&base, after);
        assert!(
            !result.ok
                && result
                    .new_errors
                    .iter()
                    .any(|d| d.code == "keep-unauthored"),
            "{:?}",
            result.all_diagnostics
        );
    };
    for change in [
        json!({"summary":"Nothing happens"}),
        json!({"canon_status":"tentative"}),
        json!({"canon_status":"hypothetical"}),
        json!({"valid_until_page":1}),
    ] {
        let mut after = base.clone();
        update(&mut after.nodes, "e:b", change);
        denied(&after);
    }
    let mut renamed = base.clone();
    let mut record: Value = serde_json::from_str(&renamed.nodes.remove("e:b").unwrap()).unwrap();
    record["keep"] = json!(false);
    put(&mut renamed.nodes, "e:c", record);
    update(&mut renamed.edges, "^second", json!({"src":"e:c"}));
    denied(&renamed);

    // Any assertion can supersede another assertion, even in another map.
    let mut marked = base.clone();
    update(&mut marked.edges, "^second", json!({"keep":true}));
    let mut replaced = marked.clone();
    put(
        &mut replaced.reader,
        "^other",
        json!({"target":"f:p","supersedes":"^second"}),
    );
    let result = tx(&marked, &replaced);
    assert!(result
        .new_errors
        .iter()
        .any(|d| d.code == "keep-unauthored" && d.subject_id == "^other"));

    let mut cut = base.clone();
    cut.edges.remove("^first");
    cut.nodes.remove("f:p");
    denied(&cut);
    let mut changed = base.clone();
    update(&mut changed.edges, "^second", json!({"rel":"foreshadows"}));
    denied(&changed);

    let mut two_reasons = base.clone();
    edge(&mut two_reasons, "^also", "e:b", "depends_on", "f:p");
    let mut one = two_reasons.clone();
    one.edges.remove("^second");
    assert!(tx(&two_reasons, &one).ok);
    assert!(
        validate_transaction(
            &base,
            &cut,
            &CommitContext {
                allow_trust_override: true,
                ..Default::default()
            },
            Pack::Fiction,
            None,
            None,
            None
        )
        .ok
    );
}

#[test]
fn a_model_cannot_silently_withhold_a_kept_facts_only_reveal() {
    let before = dsl(r#"
:: f:a [Fact committed] {"text":"A","keep":true}
reader_knows(f:a, 2, reliable) ^r [committed] {}
"#);
    let mut after = before.clone();
    update(&mut after.reader, "^r", json!({"exposure":"withheld"}));
    assert!(tx(&before, &after)
        .new_errors
        .iter()
        .any(|d| d.code == "keep-unauthored"));
}

#[test]
fn kept_scene_edits_are_distinct_from_edits_to_the_cast() {
    let before = dsl(r#"
:: c:a [Char committed] {"name":"Ann"}
:: c:b [Char committed] {"name":"Bo"}
:: e:a [Event committed] {"summary":"A","actors":["c:a"],"keep":true,"t_page":2}
"#);
    for patch in [json!({"actors":["c:a","c:b"]}), json!({"t_page":3})] {
        let mut after = before.clone();
        update(&mut after.nodes, "e:a", patch);
        assert!(tx(&before, &after)
            .new_errors
            .iter()
            .any(|d| d.code == "keep-unauthored"));
    }
    let mut after = before.clone();
    update(&mut after.nodes, "c:a", json!({"name":"Anna"}));
    update(&mut after.nodes, "e:a", json!({"observers":[]}));
    assert!(tx(&before, &after).ok);
}

#[test]
fn a_kept_draft_cannot_lose_its_last_reason_in_the_tentative_view() {
    let before = dsl(r#"
:: f:a [Fact committed] {"text":"A"}
:: e:a [Event tentative] {"summary":"A","keep":true}
e:a -depends_on-> f:a ^d [tentative] {}
"#);
    let mut after = before.clone();
    update(
        &mut after.edges,
        "^d",
        json!({"canon_status":"hypothetical"}),
    );
    assert!(tx(&before, &after)
        .new_errors
        .iter()
        .any(|d| d.code == "keep-unauthored"));
}

#[test]
fn tellings_voice_dead_teller_and_event_refutation() {
    let valid = dsl(r#"
:: v:chron [Voice committed] {"name":"Chronicler","person":"third","tense":"past"}
:: c:ann [Char committed] {"name":"Ann"}
:: c:dead [Char committed] {"name":"Dead","lifecycle":"dead","valid_from_story":1}
:: e:real [Event committed] {"summary":"Real","t_story":2,"actors":["c:ann"]}
:: e:parable [Event committed] {"summary":"Parable","t_story":3,"teller":"v:chron"}
:: e:ghost_tale [Event committed] {"summary":"Letter","t_story":3,"teller":"c:dead","posthumous_actors":["c:dead"],"observers":["c:ann"]}
:: e:bent [Event committed] {"summary":"Bent","frame_id":"e:parable","t_story":2,"true_in_story":false}
:: f:bent [Fact committed] {"text":"Bent claim","frame_id":"e:parable","true_in_story":false}
e:real -refutes-> e:bent ^ref [committed] {"frame_id":"e:parable","true_in_story":true}
"#);
    assert!(check(&valid).is_empty(), "{:?}", check(&valid));

    let dead_teller = dsl(r#"
:: c:dead [Char committed] {"name":"Dead","lifecycle":"dead","valid_from_story":1}
:: c:ann [Char committed] {"name":"Ann"}
:: e:tale [Event committed] {"summary":"Tale","t_story":3,"teller":"c:dead","observers":["c:ann"]}
"#);
    let diags = check(&dead_teller);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].code, "dead-actor-acting");
    assert_eq!(diags[0].field.as_deref(), Some("teller"));
}

#[test]
fn memberships_and_control_end_no_later_than_the_group() {
    let story = r#"
:: a [Char] {"name":"Al"}
:: p [Place] {"name":"Pier"}
:: g [Group] {"name":"Guild","valid_until_story":10}
a -member_of-> g ^in {"valid_until_story":10}
g -controls-> p ^run {"valid_until_story":9}
"#;
    let mut m = dsl(story);
    assert!(check(&m).is_empty());
    update(&mut m.edges, "^in", json!({"valid_until_story":11}));
    update(
        &mut m.edges,
        "^run",
        json!({"valid_from_story":10, "valid_until_story":null}),
    );
    let errors = check(&m);
    assert_eq!(errors.len(), 2);
    for d in errors {
        assert_eq!(d.code, "group-dissolved");
        assert_eq!(d.witness_ids, ["g"]);
        assert!(d.advice.unwrap().contains("10"));
    }
    update(&mut m.nodes, "g", json!({"valid_until_story":null}));
    assert!(check(&m).is_empty());
    update(&mut m.nodes, "g", json!({"dissolved":true}));
    assert!(!check(&m).is_empty());
}

#[test]
fn each_change_of_hands_needs_a_new_scene() {
    let story = r#"
:: a [Char] {"name":"Anna"}
:: b [Char] {"name":"Bea"}
:: cup [Object] {"name":"Cup","unique":true}
:: inn [Place] {"name":"Inn"}
cup -located_at-> inn ^shelf {"valid_from_story":1}
a -holds-> cup ^take {"valid_from_story":2}
:: lift [Event] {"summary":"Anna takes it","t_story":2,"mentions":["cup"]}
b -holds-> cup ^receive {"valid_from_story":5}
"#;
    for time in [1, 2, 4, 5, 6] {
        let handoff = format!(
            r#":: pass [Event] {{"summary":"Anna passes it","t_story":{time},"mentions":["cup"]}}"#
        );
        let found = check(&dsl(&format!("{story}{handoff}")));
        if (3..=5).contains(&time) {
            assert!(found.is_empty(), "{found:?}");
        } else {
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].code, "unexplained-move");
            assert_eq!(found[0].witness_ids, ["^receive", "^take"]);
        }
    }
}

#[test]
fn a_holder_and_the_item_can_agree_on_a_room_or_building() {
    let story = r#"
:: ivo [Char] {"name":"Ivo"}
:: house [Place] {"name":"House"}
:: kitchen [Place] {"name":"Kitchen","parent_place_id":"house"}
:: quay [Place] {"name":"Quay"}
:: spade [Object] {"name":"Spade","unique":true}
spade -located_at-> house ^lies {"valid_from_story":2}
ivo -holds-> spade ^has {"valid_from_story":2}
:: dig [Event] {"summary":"Digging","actors":["ivo"],"location_id":"quay","t_story":2}
"#;
    let found = check(&dsl(story));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].witness_ids, ["^has", "^lies", "dig"]);
    assert!(check(&dsl(
        &story.replace("\"location_id\":\"quay\"", "\"location_id\":\"kitchen\"")
    ))
    .is_empty());
    assert!(check(&dsl(&story.replace("\"t_story\":2", "\"t_story\":3"))).is_empty());
    let nested = story
        .replace("-> house", "-> quay")
        .replace("\"quay\",\"t_story\"", "\"kitchen\",\"t_story\"");
    let also_home = r#"ivo -located_at-> house ^at {"valid_from_story":2}"#;
    let found = check(&dsl(&format!("{nested}{also_home}")));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].witness_ids, ["^has", "^lies", "dig"]);
}
