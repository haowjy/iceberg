use iceberg_core::*;
use proptest::prelude::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
enum FactState {
    Absent,
    Present { text: u8, prov: &'static str },
}

fn fact_state_strategy() -> impl Strategy<Value = FactState> {
    prop_oneof![
        Just(FactState::Absent),
        (0u8..4, prop_oneof![Just("model_inferred"), Just("author_stated")])
            .prop_map(|(text, prov)| FactState::Present { text, prov }),
    ]
}

fn maps_from_states(states: &[FactState; 4]) -> RawKbMaps {
    let mut maps = RawKbMaps::default();
    for (idx, st) in states.iter().enumerate() {
        if let FactState::Present { text, prov } = st {
            let id = format!("f:k{idx}");
            maps.nodes.insert(
                id.clone(),
                json!({
                    "id": id,
                    "kind": "Fact",
                    "text": format!("fact-{text}"),
                    "provenance": prov,
                })
                .to_string(),
            );
        }
    }
    maps
}

fn author_ctx() -> CommitContext {
    CommitContext {
        branch_id: "main".into(),
        max_provenance: Provenance::AuthorStated,
        allow_trust_override: true,
        allow_formal_spec_write: true,
        allow_anachrony_exemption: true,
    }
}

fn key_conflicts(plan: &MergePlanResult) -> BTreeSet<(String, String)> {
    plan.conflicts
        .iter()
        .filter(|c| c.kind == "key_conflict")
        .map(|c| (c.map_name.clone(), c.record_id.clone()))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// 3-way merge identity laws:
    /// - Merging branch into unchanged target (target == base) adopts all branch changes with 0 key conflicts.
    /// - Merging unchanged branch (branch == base) into target preserves target with 0 key conflicts.
    #[test]
    fn merge_identity_laws(
        base_s in prop::array::uniform4(fact_state_strategy()),
        other_s in prop::array::uniform4(fact_state_strategy()),
    ) {
        let base = maps_from_states(&base_s);
        let other = maps_from_states(&other_s);
        let ctx = author_ctx();

        let adopt = plan_merge(&base, &base, &other, &ctx, Pack::Fiction, None);
        prop_assert!(key_conflicts(&adopt).is_empty());
        prop_assert_eq!(&adopt.merged_maps.nodes, &other.nodes);

        let keep = plan_merge(&base, &other, &base, &ctx, Pack::Fiction, None);
        prop_assert!(key_conflicts(&keep).is_empty());
        prop_assert_eq!(&keep.merged_maps.nodes, &other.nodes);
    }

    /// Convergence / idempotence: when both sides make identical edits, merge has 0 key conflicts and equals x.
    #[test]
    fn merge_convergence_idempotence(
        base_s in prop::array::uniform4(fact_state_strategy()),
        side_s in prop::array::uniform4(fact_state_strategy()),
    ) {
        let base = maps_from_states(&base_s);
        let side = maps_from_states(&side_s);
        let ctx = author_ctx();

        let res = plan_merge(&base, &side, &side, &ctx, Pack::Fiction, None);
        prop_assert!(key_conflicts(&res).is_empty());
        prop_assert_eq!(res.merged_maps.nodes, side.nodes);
    }

    /// Symmetry of key-conflict detection & preservation of all one-sided edits when conflict-free.
    #[test]
    fn merge_conflict_symmetry_and_no_dropped_one_sided_edits(
        base_s in prop::array::uniform4(fact_state_strategy()),
        target_s in prop::array::uniform4(fact_state_strategy()),
        branch_s in prop::array::uniform4(fact_state_strategy()),
    ) {
        let base = maps_from_states(&base_s);
        let target = maps_from_states(&target_s);
        let branch = maps_from_states(&branch_s);
        let ctx = author_ctx();

        let fwd = plan_merge(&base, &target, &branch, &ctx, Pack::Fiction, None);
        let rev = plan_merge(&base, &branch, &target, &ctx, Pack::Fiction, None);

        prop_assert_eq!(key_conflicts(&fwd), key_conflicts(&rev));

        if key_conflicts(&fwd).is_empty() {
            // Commutative when conflict-free
            prop_assert_eq!(&fwd.merged_maps.nodes, &rev.merged_maps.nodes);
            // Every one-sided edit from either side must be preserved
            for idx in 0..4 {
                let id = format!("f:k{idx}");
                let b = base.nodes.get(&id);
                let t = target.nodes.get(&id);
                let s = branch.nodes.get(&id);
                let m = fwd.merged_maps.nodes.get(&id);
                if s != b && t == b {
                    prop_assert_eq!(m, s);
                }
                if t != b && s == b {
                    prop_assert_eq!(m, t);
                }
            }
        }
    }

    /// Untrusted CommitContext cannot smuggle higher provenance, anachrony, or formal_spec via merge.
    #[test]
    fn merge_untrusted_context_blocks_escalation(
        text in 0u8..8,
        attack in 0u8..3,
    ) {
        let mut base = RawKbMaps::default();
        base.nodes.insert(
            "e:1".into(),
            json!({"id": "e:1", "kind": "Event", "summary": "A", "t_story": 1}).to_string(),
        );
        base.nodes.insert(
            "e:2".into(),
            json!({"id": "e:2", "kind": "Event", "summary": "B", "t_story": 2}).to_string(),
        );
        let target = base.clone();
        let mut branch = base.clone();

        match attack {
            0 => {
                // Provenance escalation
                branch.nodes.insert(
                    "f:esc".into(),
                    json!({
                        "id": "f:esc",
                        "kind": "Fact",
                        "text": format!("secret-{text}"),
                        "provenance": "author_stated",
                    })
                    .to_string(),
                );
            }
            1 => {
                // Anachrony bypass
                branch.edges.insert(
                    "^ana".into(),
                    json!({
                        "id": "^ana",
                        "src": "e:2",
                        "rel": "caused_by",
                        "dst": "e:1",
                        "props": {"anachrony": true},
                    })
                    .to_string(),
                );
            }
            _ => {
                // FormalRuleSpec write
                branch.nodes.insert(
                    "k:rule".into(),
                    json!({
                        "id": "k:rule",
                        "kind": "Constraint",
                        "name": format!("Rule-{text}"),
                        "statement": "No entry",
                        "formal_spec": {
                            "template_id": "x",
                            "template_version": "1",
                            "slot_bindings": BTreeMap::<String, String>::new(),
                            "confirmed_dep_hashes": BTreeMap::<String, String>::new(),
                            "confirmed_rule_sha256": "",
                            "plain_english_gloss": "",
                            "state": "proposed",
                            "proposed_by": "author",
                        },
                    })
                    .to_string(),
                );
            }
        }

        let untrusted = CommitContext::default();
        let plan = plan_merge(&base, &target, &branch, &untrusted, Pack::Fiction, None);
        prop_assert!(!plan.ok);
        prop_assert!(plan.validation.new_errors.iter().any(|d| d.rule_id == "E1_TRUST_VIOLATION"));
    }
}
