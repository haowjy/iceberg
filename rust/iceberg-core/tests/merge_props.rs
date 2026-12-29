use iceberg_core::*;
use proptest::prelude::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
enum FactState {
    Absent,
    Present {
        text: u8,
        prov: &'static str,
        status: &'static str,
    },
}

fn fact_state_strategy() -> impl Strategy<Value = FactState> {
    prop_oneof![
        Just(FactState::Absent),
        (
            0u8..4,
            prop_oneof![Just("model_inferred"), Just("author_stated")],
            status_strategy()
        )
            .prop_map(|(text, prov, status)| FactState::Present { text, prov, status }),
    ]
}

fn status_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "committed",
        "tentative",
        "hypothetical",
        "shelved",
        "rejected",
    ])
}

fn maps_from_states(states: &[FactState; 4]) -> RawKbMaps {
    let mut maps = RawKbMaps::default();
    for (idx, st) in states.iter().enumerate() {
        if let FactState::Present { text, prov, status } = st {
            let id = format!("f:k{idx}");
            maps.nodes.insert(
                id.clone(),
                json!({
                    "id": id,
                    "kind": "Fact",
                    "text": format!("fact-{text}"),
                    "provenance": prov,
                    "canon_status": status,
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

    /// Rival replacements conflict exactly when neither side set its own aside, in either direction.
    #[test]
    fn retired_replacements_never_conflict(
        ours in status_strategy(),
        theirs in status_strategy(),
    ) {
        let fact = |id: &str, status: &str, old: Option<&str>| {
            json!({"id": id, "kind": "Fact", "text": id, "canon_status": status, "supersedes": old})
                .to_string()
        };
        let mut base = RawKbMaps::default();
        base.nodes.insert("f:0".into(), fact("f:0", "committed", None));
        let (mut target, mut branch) = (base.clone(), base.clone());
        target.nodes.insert("f:a".into(), fact("f:a", ours, Some("f:0")));
        branch.nodes.insert("f:b".into(), fact("f:b", theirs, Some("f:0")));
        let live = |s: &str| !matches!(s, "shelved" | "rejected");
        for (t, b) in [(&target, &branch), (&branch, &target)] {
            let plan = plan_merge(&base, t, b, &author_ctx(), Pack::Fiction, None);
            let conflicts = plan.conflicts.iter().filter(|c| c.kind == "lineage_conflict").count();
            prop_assert_eq!(conflicts, usize::from(live(ours) && live(theirs)));
            prop_assert_eq!(plan.ok, !(live(ours) && live(theirs)));
        }
    }

    /// No branch edit to an invariant fact or a locked constraint gets through an untrusted merge,
    /// and an author's merge always lets the same edit in.
    #[test]
    fn merge_cannot_smuggle_retcons_or_lock_changes(
        status in status_strategy(),
        text in 0u8..3,
        route in 0u8..7,
    ) {
        let fact = json!({
            "id": "f:1", "kind": "Fact", "text": "0", "mutability": "invariant",
            "provenance": "text_explicit",
        });
        let rule = json!({
            "id": "k:1", "kind": "Constraint", "name": "K", "statement": "No", "layer": "contract",
            "forbids_tags": ["speak_for:c:a"], "locked_hashes": {"d:0:1": "aa"},
        });
        let mut base = RawKbMaps::default();
        base.nodes.insert("f:1".into(), fact.to_string());
        base.nodes.insert("k:1".into(), rule.to_string());
        let mut branch = base.clone();
        let (mut fact2, mut rule2) = (fact.clone(), rule.clone());
        let (id, rule_id) = match route {
            0 => {
                fact2["canon_status"] = json!(status);
                fact2["text"] = json!(text.to_string());
                branch.nodes.insert("f:1".into(), fact2.to_string());
                ("f:1", "R10_INVARIANT_RETCON")
            }
            1 => {
                fact2["mutability"] = json!("conditional");
                branch.nodes.insert("f:1".into(), fact2.to_string());
                ("f:1", "R10_INVARIANT_RETCON")
            }
            2 => {
                fact2["id"] = json!("f:2");
                fact2["supersedes"] = json!("f:1");
                branch.nodes.insert("f:2".into(), fact2.to_string());
                ("f:2", "R10_INVARIANT_RETCON")
            }
            3 => {
                branch.nodes.remove("f:1");
                ("f:1", "R10_INVARIANT_RETCON")
            }
            4 => {
                rule2["locked_hashes"] = json!({"d:0:1": format!("b{text}")});
                branch.nodes.insert("k:1".into(), rule2.to_string());
                ("k:1", "E1_TRUST_VIOLATION")
            }
            5 => {
                rule2["canon_status"] = json!(status);
                rule2["forbids_tags"] = json!([]);
                branch.nodes.insert("k:1".into(), rule2.to_string());
                ("k:1", "E1_TRUST_VIOLATION")
            }
            _ => {
                branch.nodes.remove("k:1");
                ("k:1", "E1_TRUST_VIOLATION")
            }
        };
        prop_assume!(branch != base && !(route == 0 && status == "committed" && text == 0));
        let extractor = CommitContext {
            max_provenance: Provenance::TextExplicit,
            ..CommitContext::default()
        };
        let plan = plan_merge(&base, &base, &branch, &extractor, Pack::Fiction, None);
        prop_assert!(!plan.ok);
        prop_assert!(plan
            .validation
            .new_errors
            .iter()
            .any(|d| d.rule_id == rule_id && d.subject_id == id));
        let plan = plan_merge(&base, &base, &branch, &author_ctx(), Pack::Fiction, None);
        prop_assert!(plan.ok, "{:?}", plan.validation.new_errors);
        prop_assert_eq!(plan.merged_maps, branch);
    }
}
