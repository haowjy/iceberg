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
    {"doc_id":"d","quote":"x"},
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
fn formal_protection() {
    let mut m = setup();
    put(
        &mut m.nodes,
        "r",
        json!({"kind":"Constraint","name":"R","statement":"No","formal_spec":{"template_id":"x","template_version":"1","slot_bindings":{},"confirmed_dep_hashes":{},"confirmed_rule_sha256":"","plain_english_gloss":"","state":"proposed","proposed_by":"author"}}),
    );
    assert_eq!(tx(&setup(), &m).new_errors[0].rule_id, "E1_TRUST_VIOLATION");
    let mut n = m.clone();
    update(&mut n.nodes, "r", json!({"description":"edit"}));
    assert!(tx(&m, &n).ok);
    update(&mut n.nodes, "r", json!({"supersedes":"f"}));
    assert!(!tx(&m, &n).ok);
}

#[test]
fn committed_delivery_isolation() {
    let mut m = setup();
    put(
        &mut m.deliveries,
        "^d",
        json!({"recipient_id":"c","event_id":"e","channel":"visual_action","summary":"E","canon_status":"tentative"}),
    );
    put(
        &mut m.beliefs,
        "^b",
        json!({"holder":"c","target":"e","source_event":"e","delivery_id":"^d","epistemic_state":"knows_true","acquisition":"observed"}),
    );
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
    edge(&mut m, "^a", "f", "refutes", "f");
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
        let mut m = setup();
        put(&mut m.nodes, "a", json!({"kind":kind,"name":"A"}));
        put(
            &mut m.nodes,
            "r",
            json!({"kind":"Constraint","name":"R","statement":"No","layer":"contract","tags":["x"],"forbids_tags":["x"],"cost_or_consequence":"Fine"}),
        );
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
    let mut m = setup();
    put(
        &mut m.nodes,
        "t",
        json!({"kind":"Thread","summary":"T","status":"refuted","closed_by":["f"]}),
    );
    update(&mut m.nodes, "f", json!({"canon_status":"rejected"}));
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
    update(&mut m.nodes, "f", json!({"secret":true}));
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
