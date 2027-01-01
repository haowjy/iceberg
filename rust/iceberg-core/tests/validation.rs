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
fn span_units_anchors_and_intervals() {
    let mut m = setup();
    let texts = [("d".into(), "😀".into()), ("d:b".into(), "😀".into())].into();
    let spans = json!([
    {"doc_id":"d","start":0,"end":2},
    {"doc_id":"d","block_id":"b","start":0,"end":2},
    {"doc_id":"d","block_id":"b","start":0,"end":3},
    {"doc_id":"d","quote":"😀"},
    {"doc_id":"d","cursor_start":"a","cursor_end":"b"},
    {"doc_id":"d","cursor_start":"a","quote":"x"},
    {"doc_id":"d","start":0},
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
        ["spans[0]", "spans[2]", "spans[5]", "spans[6]", "spans[7]"]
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
    assert_eq!(
        tx(&m, &changed).new_errors[0].rule_id,
        "E4_KIND_IMMUTABILITY"
    );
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
fn perception_blocker_and_secret_delivery() {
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
    assert_eq!(rules(&m), ["R6_EPISTEMIC_LEAK"]);
    update(&mut m.nodes, "f", json!({"visibility":"secret"}));
    update(
        &mut m.beliefs,
        "^b",
        json!({"target":"f","delivery_id":"^d","valid_from_story":3}),
    );
    put(
        &mut m.deliveries,
        "^d",
        json!({"recipient_id":"c","fact_id":"f","channel":"private_speech","summary":"X","speech":"secret","t_story":4}),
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
:: e:v [Event committed] {"summary":"Dream","t_story":30,"actors":["c:a"],"staging_mode":"dream"}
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
        update(&mut m.nodes, "f:1", json!({"frame_id":"frame:a"}));
        update(&mut m.nodes, "f:2", json!({"frame_id":"frame:b"}));
    });
    for role in [
        "claim",
        "alibi",
        "red_herring",
        "evidence",
        "hot_note",
        "tombstone",
    ] {
        cleared(true, &|m| {
            update(&mut m.nodes, "f:2", json!({"role": role}))
        });
    }
}

#[test]
fn quote_span_literal_verification() {
    let mut m = setup();
    let texts = [
        ("doc:1".into(), "héllo 😀 world".into()),
        ("doc:1:blk".into(), "héllo 😀 world".into()),
    ]
    .into();
    // "héllo 😀 world":
    // chars: h(0) é(1) l(2) l(3) o(4) ' '(5) 😀(6) ' '(7) w(8) o(9) r(10) l(11) d(12)
    // utf16: h(0) é(1) l(2) l(3) o(4) ' '(5) 😀(6..8) ' '(8) w(9) ...
    let spans = json!([
        {"doc_id":"doc:1","start":0,"end":7,"quote":"héllo 😀"},
        {"doc_id":"doc:1","start":0,"end":7,"quote":"wrong"},
        {"doc_id":"doc:1","block_id":"blk","start":6,"end":8,"quote":"😀"},
        {"doc_id":"doc:1","block_id":"blk","start":6,"end":8,"quote":"nope"},
        {"doc_id":"doc:1","quote":"😀 world"},
        {"doc_id":"doc:1","quote":"absent"},
        {"doc_id":"doc:missing","quote":"anything"}
    ]);
    update(&mut m.nodes, "f", json!({"spans": spans}));
    let diags = validate_raw_maps(&m, Pack::Core, Some(&texts), None, None).diagnostics;
    let bad: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "E2_INVALID_SPAN")
        .map(|d| d.field.as_deref().unwrap())
        .collect();
    assert_eq!(bad, ["spans[1]", "spans[3]", "spans[5]", "spans[6]"]);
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
            Some("Set valid_until_story on ^loc_a no later than ^loc_b begins, or reject one of them")
        );
        let hold = diags
            .iter()
            .find(|d| d.rule_id == "R8_DUPLICATE_UNIQUE_CUSTODY")
            .unwrap();
        assert_eq!(
            hold.advice.as_deref(),
            Some("Set valid_until_story on ^hold_a no later than ^hold_b begins, or reject one of them")
        );
    }
}
