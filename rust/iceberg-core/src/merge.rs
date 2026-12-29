use super::*;
use transaction::equal;

#[derive(Debug, Serialize, Deserialize)]
pub struct MergeConflict {
    pub kind: String,
    pub map_name: String,
    pub record_id: String,
    pub target_json: Option<String>,
    pub branch_json: Option<String>,
    pub base_json: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MergePlanResult {
    pub ok: bool,
    pub merged_maps: RawKbMaps,
    pub conflicts: Vec<MergeConflict>,
    pub validation: TransactionValidationResult,
}

fn merge_map(
    name: &str,
    base: &Strings,
    target: &Strings,
    branch: &Strings,
    conflicts: &mut Vec<MergeConflict>,
) -> Strings {
    let mut merged = target.clone();
    for id in base.keys().chain(branch.keys()).collect::<BTreeSet<_>>() {
        let (b, t, s) = (base.get(id), target.get(id), branch.get(id));
        if equal(s, b) || equal(s, t) {
            continue;
        }
        if !equal(t, b) {
            conflicts.push(MergeConflict {
                kind: "key_conflict".into(),
                map_name: name.into(),
                record_id: id.clone(),
                target_json: t.cloned(),
                branch_json: s.cloned(),
                base_json: b.cloned(),
                message: format!("Both sides changed {id}"),
            });
        } else if let Some(raw) = s {
            merged.insert(id.clone(), raw.clone());
        } else {
            merged.remove(id);
        }
    }
    merged
}

#[derive(Deserialize)]
struct Link {
    supersedes: Option<String>,
    #[serde(default)]
    canon_status: Status,
}

fn links(maps: &RawKbMaps) -> BTreeMap<String, Vec<(&str, &str, &String)>> {
    let mut result: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for (name, map) in maps.maps() {
        for (id, json) in map {
            if let Ok(Link {
                supersedes: Some(old),
                canon_status,
            }) = serde_json::from_str(json)
            {
                if canon_status.retired().is_none() {
                    result
                        .entry(old)
                        .or_default()
                        .push((name, id.as_str(), json));
                }
            }
        }
    }
    result
}

pub fn plan_merge(
    base: &RawKbMaps,
    target: &RawKbMaps,
    branch: &RawKbMaps,
    ctx: &CommitContext,
    pack: Pack,
    source_texts: Option<&Strings>,
) -> MergePlanResult {
    let mut conflicts = vec![];
    let merged_maps = RawKbMaps {
        nodes: merge_map(
            "nodes",
            &base.nodes,
            &target.nodes,
            &branch.nodes,
            &mut conflicts,
        ),
        edges: merge_map(
            "edges",
            &base.edges,
            &target.edges,
            &branch.edges,
            &mut conflicts,
        ),
        beliefs: merge_map(
            "beliefs",
            &base.beliefs,
            &target.beliefs,
            &branch.beliefs,
            &mut conflicts,
        ),
        deliveries: merge_map(
            "deliveries",
            &base.deliveries,
            &target.deliveries,
            &branch.deliveries,
            &mut conflicts,
        ),
        reader: merge_map(
            "reader",
            &base.reader,
            &target.reader,
            &branch.reader,
            &mut conflicts,
        ),
        signals: merge_map(
            "signals",
            &base.signals,
            &target.signals,
            &branch.signals,
            &mut conflicts,
        ),
    };
    let base_links = links(base);
    let merged_links = links(&merged_maps);
    let target_links = links(target);
    for (old, changes) in links(branch) {
        let Some(other) = target_links.get(&old) else {
            continue;
        };
        let active = |maps: &BTreeMap<String, Vec<(&str, &str, &String)>>, id: &str| {
            maps.get(&old)
                .is_some_and(|xs| xs.iter().any(|&(_, x, _)| x == id))
        };
        for (name, y, b) in changes {
            for &(_, x, t) in other {
                if x == y
                    || (active(&base_links, x) && active(&base_links, y))
                    || !active(&merged_links, x)
                    || !active(&merged_links, y)
                {
                    continue;
                }
                conflicts.push(MergeConflict {
                    kind: "lineage_conflict".into(),
                    map_name: name.into(),
                    record_id: old.clone(),
                    target_json: Some(t.clone()),
                    branch_json: Some(b.clone()),
                    base_json: base
                        .maps()
                        .into_iter()
                        .find_map(|(_, m)| m.get(&old))
                        .cloned(),
                    message: format!("{x} and {y} both supersede {old}"),
                });
            }
        }
    }
    let validation =
        validate_transaction(target, &merged_maps, ctx, pack, source_texts, None, None);
    MergePlanResult {
        ok: conflicts.is_empty() && validation.ok,
        conflicts,
        merged_maps,
        validation,
    }
}
