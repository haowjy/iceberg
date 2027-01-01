//! Refactoring slices: what falls without a record or Part, and where open problems meet.
//!
//! Link counts only know what was written down. Neither slice scores prose or tells the author to delete.
use super::*;
use crate::parts::{within, Ending, Layout, Telling};
use crate::schema::*;
use crate::slices::{bounded, Notes, SliceResult};
use serde_json::{json, Map, Value};
use std::cmp::Reverse;
use std::collections::VecDeque;

/// Whether a dependency link is a reason (supports its dependent) or an end (a question, plant or reveal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DepKind {
    Reason,
    End,
}

/// Visit every dependency link `(parent, child, edge_record, kind)` in `snap` once.
///
/// Shared by `trace_back`, `trace_forward`, `without`, and `problems` so there is one dependency walk.
pub(crate) fn visit_dependencies<'a>(
    snap: &'a Snapshot,
    mut emit: impl FnMut(&'a str, &'a str, Option<&'a Record>, DepKind),
) {
    let mut link = |parent: Option<&'a String>, child: &'a str, edge: Option<&'a Record>, kind| {
        if let Some(parent) = parent.and_then(|id| snap.get(id)) {
            emit(parent.id.as_str(), child, edge, kind);
        }
    };
    for (r, e) in snap.edges() {
        let (parent, child, kind) = match e.rel {
            Rel::CausedBy | Rel::DependsOn | Rel::Rationalizes => (&e.dst, &e.src, DepKind::Reason),
            Rel::Enables => (&e.src, &e.dst, DepKind::Reason),
            Rel::PayoffFor => (&e.dst, &e.src, DepKind::End),
            Rel::Foreshadows => (&e.src, &e.dst, DepKind::End),
            _ => continue,
        };
        link(Some(parent), child.as_str(), Some(r), kind);
    }
    for (r, b) in snap.beliefs() {
        link(Some(&b.target), &r.id, None, DepKind::End);
        link(b.source_event.as_ref(), &r.id, None, DepKind::End);
        link(b.delivery_id.as_ref(), &r.id, None, DepKind::End);
    }
    for (r, d) in snap.deliveries() {
        link(d.event_id.as_ref(), &r.id, None, DepKind::End);
        link(d.fact_id.as_ref(), &r.id, None, DepKind::End);
    }
    for (r, x) in snap.reader_assertions() {
        link(Some(&x.target), &r.id, None, DepKind::End);
    }
    for (r, s) in snap.signals() {
        link(s.target.as_ref(), &r.id, None, DepKind::Reason);
    }
    for (r, s) in snap.sayings() {
        link(s.target.as_ref(), &r.id, None, DepKind::End);
        link(s.event_id.as_ref(), &r.id, None, DepKind::End);
        link(s.liken_as.as_ref(), &r.id, None, DepKind::End);
    }
    for (r, img) in snap.images() {
        link(img.parent_id.as_ref(), &r.id, None, DepKind::Reason);
    }
    for (r, v) in snap.voices() {
        link(v.char_id.as_ref(), &r.id, None, DepKind::Reason);
    }
    for (r, t) in snap.threads() {
        link(t.parent_id.as_ref(), &r.id, None, DepKind::Reason);
        link(t.setup_event_id.as_ref(), &r.id, None, DepKind::End);
        link(t.payoff_event_id.as_ref(), &r.id, None, DepKind::End);
        for id in &t.closed_by {
            link(Some(id), &r.id, None, DepKind::End);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HangingKind {
    ThreadSetup,
    ThreadPayoff,
    ThreadClosed,
    PayoffLosesPlant,
    PlantLosesPayoff,
    RevealLosesTarget,
    DeliveryLosesEvent,
    DeliveryLosesFact,
    SayingLosesTarget,
    SayingLosesEvent,
    BeliefLosesTarget,
    BeliefLosesSource,
    BeliefLosesDelivery,
}

impl HangingKind {
    fn why(self) -> &'static str {
        match self {
            Self::ThreadSetup => "question loses its setup",
            Self::ThreadPayoff => "question loses its payoff",
            Self::ThreadClosed => "question loses its closing",
            Self::PayoffLosesPlant => "payoff loses its plant",
            Self::PlantLosesPayoff => "plant loses its payoff",
            Self::RevealLosesTarget => "reveal loses its target",
            Self::DeliveryLosesEvent => "delivery loses its event",
            Self::DeliveryLosesFact => "delivery loses its fact",
            Self::SayingLosesTarget => "saying loses its target",
            Self::SayingLosesEvent => "saying loses its event",
            Self::BeliefLosesTarget => "belief loses its target",
            Self::BeliefLosesSource => "belief loses its source",
            Self::BeliefLosesDelivery => "belief loses its delivery",
        }
    }
}

/// Precomputed linear-time adjacency index over one snapshot for `without` and `problems`.
pub(crate) struct DepIndex<'a> {
    forward_reasons: HashMap<&'a str, Vec<&'a str>>,
    reverse_reasons: HashMap<&'a str, Vec<&'a str>>,
    back_all: HashMap<&'a str, Vec<&'a str>>,
    hanging_from: HashMap<&'a str, Vec<(&'a str, HangingKind)>>,
    kept_edges_by_end: HashMap<&'a str, Vec<&'a str>>,
    rationalizes_pairs: HashSet<(&'a str, &'a str)>,
    part_premises: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> DepIndex<'a> {
    pub(crate) fn new(snap: &'a Snapshot) -> Self {
        let mut forward_reasons: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        let mut reverse_reasons: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        let mut back_all: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        let mut hanging_from: HashMap<&'a str, Vec<(&'a str, HangingKind)>> = HashMap::new();
        let mut kept_edges_by_end: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        let mut rationalizes_pairs: HashSet<(&'a str, &'a str)> = HashSet::new();
        let mut part_premises: HashMap<&'a str, Vec<&'a str>> = HashMap::new();

        visit_dependencies(snap, |parent, child, _edge, kind| {
            back_all.entry(child).or_default().push(parent);
            if kind == DepKind::Reason {
                forward_reasons.entry(parent).or_default().push(child);
                reverse_reasons.entry(child).or_default().push(parent);
            }
        });

        for list in forward_reasons
            .values_mut()
            .chain(reverse_reasons.values_mut())
            .chain(back_all.values_mut())
        {
            list.sort_unstable();
            list.dedup();
        }

        for (r, e) in snap.edges() {
            match e.rel {
                Rel::Foreshadows => {
                    if let (Some(src), Some(dst)) = (snap.get(&e.src), snap.get(&e.dst)) {
                        hanging_from
                            .entry(src.id.as_str())
                            .or_default()
                            .push((dst.id.as_str(), HangingKind::PayoffLosesPlant));
                        hanging_from
                            .entry(dst.id.as_str())
                            .or_default()
                            .push((src.id.as_str(), HangingKind::PlantLosesPayoff));
                    }
                }
                Rel::PayoffFor => {
                    if let (Some(src), Some(dst)) = (snap.get(&e.src), snap.get(&e.dst)) {
                        hanging_from
                            .entry(dst.id.as_str())
                            .or_default()
                            .push((src.id.as_str(), HangingKind::PayoffLosesPlant));
                        hanging_from
                            .entry(src.id.as_str())
                            .or_default()
                            .push((dst.id.as_str(), HangingKind::PlantLosesPayoff));
                    }
                }
                Rel::DependsOn => {
                    if let (Some(src), Some(dst)) = (snap.get(&e.src), snap.get(&e.dst)) {
                        if matches!(src.body, Body::Part(_)) && matches!(dst.body, Body::Fact(_)) {
                            part_premises
                                .entry(src.id.as_str())
                                .or_default()
                                .push(dst.id.as_str());
                        }
                    }
                }
                Rel::Rationalizes => {
                    rationalizes_pairs.insert((e.src.as_str(), e.dst.as_str()));
                }
                _ => {}
            }
            if r.keep {
                if let Some(src) = snap.get(&e.src) {
                    kept_edges_by_end
                        .entry(src.id.as_str())
                        .or_default()
                        .push(r.id.as_str());
                }
                if let Some(dst) = snap.get(&e.dst) {
                    kept_edges_by_end
                        .entry(dst.id.as_str())
                        .or_default()
                        .push(r.id.as_str());
                }
            }
        }
        let mut add_hang = |lost_end: Option<&'a String>, affected: &'a str, kind: HangingKind| {
            if let Some(end) = lost_end.and_then(|id| snap.get(id)) {
                hanging_from
                    .entry(end.id.as_str())
                    .or_default()
                    .push((affected, kind));
            }
        };
        for (r, t) in snap.threads() {
            add_hang(t.setup_event_id.as_ref(), &r.id, HangingKind::ThreadSetup);
            add_hang(t.payoff_event_id.as_ref(), &r.id, HangingKind::ThreadPayoff);
            for id in &t.closed_by {
                add_hang(Some(id), &r.id, HangingKind::ThreadClosed);
            }
        }
        for (r, x) in snap.reader_assertions() {
            add_hang(Some(&x.target), &r.id, HangingKind::RevealLosesTarget);
        }
        for (r, d) in snap.deliveries() {
            add_hang(d.event_id.as_ref(), &r.id, HangingKind::DeliveryLosesEvent);
            add_hang(d.fact_id.as_ref(), &r.id, HangingKind::DeliveryLosesFact);
        }
        for (r, s) in snap.sayings() {
            add_hang(s.target.as_ref(), &r.id, HangingKind::SayingLosesTarget);
            add_hang(s.event_id.as_ref(), &r.id, HangingKind::SayingLosesEvent);
            add_hang(s.liken_as.as_ref(), &r.id, HangingKind::SayingLosesTarget);
        }
        for (r, b) in snap.beliefs() {
            add_hang(Some(&b.target), &r.id, HangingKind::BeliefLosesTarget);
            add_hang(
                b.source_event.as_ref(),
                &r.id,
                HangingKind::BeliefLosesSource,
            );
            add_hang(
                b.delivery_id.as_ref(),
                &r.id,
                HangingKind::BeliefLosesDelivery,
            );
        }

        for list in part_premises
            .values_mut()
            .chain(kept_edges_by_end.values_mut())
        {
            list.sort_unstable();
            list.dedup();
        }

        Self {
            forward_reasons,
            reverse_reasons,
            back_all,
            hanging_from,
            kept_edges_by_end,
            rationalizes_pairs,
            part_premises,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImpactStatus {
    Removed,
    Falls,
    Shaken,
    LeftHanging,
}

impl ImpactStatus {
    fn name(self) -> &'static str {
        match self {
            Self::Removed => "removed",
            Self::Falls => "falls",
            Self::Shaken => "shaken",
            Self::LeftHanging => "left_hanging",
        }
    }
}

struct Affected<'a> {
    record: &'a Record,
    status: ImpactStatus,
    why: &'static str,
    lost: Vec<&'a str>,
    remaining: Vec<&'a str>,
    inside: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct WithoutCounts {
    falls: usize,
    shaken: usize,
    left_hanging: usize,
    keeps: usize,
}

impl WithoutCounts {
    fn json(self) -> Value {
        json!({
            "falls": self.falls,
            "shaken": self.shaken,
            "left_hanging": self.left_hanging,
            "keeps": self.keeps,
        })
    }
}

struct WithoutAnalysis<'a> {
    unplaced: bool,
    counts: WithoutCounts,
    items: Vec<Affected<'a>>,
    keep_ids: Vec<&'a str>,
}

fn add_note(notes: &mut Notes, id: &str, value: Value) {
    let Value::Object(mut fields) = value else {
        unreachable!()
    };
    fields.retain(|_, v| match v {
        Value::Null => false,
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => true,
    });
    if !fields.is_empty() {
        notes.entry(id.into()).or_default().extend(fields);
    }
}

fn analyze_without<'a>(telling: &Telling<'a>, target: &'a str) -> WithoutAnalysis<'a> {
    let snap = telling.snap;
    let deps = &telling.deps;
    let Some(root) = snap.get(target) else {
        return WithoutAnalysis {
            unplaced: false,
            counts: WithoutCounts::default(),
            items: Vec::new(),
            keep_ids: Vec::new(),
        };
    };

    let is_part = matches!(root.body, Body::Part(_));
    if is_part && !telling.placed(target) {
        return WithoutAnalysis {
            unplaced: true,
            counts: WithoutCounts::default(),
            items: Vec::new(),
            keep_ids: Vec::new(),
        };
    }

    let mut removed: HashSet<&'a str> = HashSet::new();
    let mut given_in_part: HashSet<&'a str> = HashSet::new();
    let mut origin: HashMap<&'a str, &'a str> = HashMap::new();
    let mut part_hanging: HashMap<&'a str, (&'static str, &'a str)> = HashMap::new();
    let mut setup_lost_threads: Vec<(&'a str, &'a str)> = Vec::new();

    if is_part {
        let stretch = telling.layout.stretches[target];
        let here = |page: i64| within(stretch, page);
        for id in telling.layout.family(target) {
            removed.insert(id);
            origin.insert(id, id);
        }
        for (r, e) in snap.events() {
            if e.t_page.is_some_and(here) {
                removed.insert(&r.id);
                origin.insert(&r.id, &r.id);
            }
        }
        for (r, x) in snap.reader_assertions() {
            if x.revealed_at_page.max(r.valid_from_page).is_some_and(here) {
                removed.insert(&r.id);
                origin.insert(&r.id, &r.id);
            }
        }
        for (r, s) in snap.sayings() {
            if s.t_page
                .max(r.valid_from_page)
                .or_else(|| s.event_id.as_deref().and_then(|id| snap.event(id)?.t_page))
                .is_some_and(here)
            {
                removed.insert(&r.id);
                origin.insert(&r.id, &r.id);
            }
        }
        for (r, s) in snap.signals() {
            if s.t_page.max(r.valid_from_page).is_some_and(here) {
                removed.insert(&r.id);
                origin.insert(&r.id, &r.id);
            }
        }
        for (r, d) in snap.deliveries() {
            let in_part = r.valid_from_page.is_some_and(here)
                || d.event_id.as_deref().is_some_and(|ev| removed.contains(ev));
            if in_part {
                removed.insert(&r.id);
                origin.insert(&r.id, &r.id);
            }
        }
        for t in &telling.questions {
            let open = t.opened.filter(|(_, page)| here(*page));
            match (open, &t.ending) {
                (Some((open_id, _)), Ending::At(_, page)) if here(*page) => {
                    removed.insert(&t.record.id);
                    origin.insert(&t.record.id, open_id);
                }
                (Some((open_id, _)), Ending::At(..)) => {
                    part_hanging.insert(&t.record.id, ("opened here, closed elsewhere", open_id));
                    setup_lost_threads.push((&t.record.id, open_id));
                }
                (Some((open_id, _)), Ending::Open) => {
                    part_hanging.insert(&t.record.id, ("opened here, still open", open_id));
                    setup_lost_threads.push((&t.record.id, open_id));
                }
                (Some((open_id, _)), Ending::Unplaced) => {
                    part_hanging.insert(
                        &t.record.id,
                        ("opened here, no page for its closing", open_id),
                    );
                    setup_lost_threads.push((&t.record.id, open_id));
                }
                (Some((open_id, _)), Ending::SetAside) => {
                    part_hanging.insert(&t.record.id, ("opened here, set aside", open_id));
                    setup_lost_threads.push((&t.record.id, open_id));
                }
                (None, Ending::At(close_id, page)) if here(*page) => {
                    part_hanging.insert(&t.record.id, ("closed here", *close_id));
                }
                _ => {}
            }
        }
        for &(id, page) in &telling.given {
            if here(page) && !removed.contains(id) {
                given_in_part.insert(id);
                origin.entry(id).or_insert(id);
            }
        }
    } else {
        removed.insert(root.id.as_str());
        origin.insert(root.id.as_str(), root.id.as_str());
    }

    // Step 1: Reason propagation (falls and shaken).
    // `gone` tracks everything whose support is lost: removed, given_in_part, and fallen records.
    let mut gone: HashSet<&'a str> = removed.iter().chain(&given_in_part).copied().collect();
    let mut falls: HashSet<&'a str> = HashSet::new();
    let mut lost_reasons: HashMap<&'a str, BTreeSet<&'a str>> = HashMap::new();
    let mut queue: VecDeque<&'a str> = {
        let mut seeds: Vec<&'a str> = gone.iter().copied().collect();
        seeds.sort_unstable();
        seeds.into()
    };
    let mut propagated_threads: HashSet<&'a str> = HashSet::new();
    for &(tid, open_id) in &setup_lost_threads {
        if propagated_threads.insert(tid) {
            origin.entry(tid).or_insert(open_id);
            queue.push_back(tid);
        }
    }

    while let Some(u) = queue.pop_front() {
        let u_origin = origin.get(u).copied().unwrap_or(u);
        for &child in deps.forward_reasons.get(u).into_iter().flatten() {
            if gone.contains(child) {
                continue;
            }
            lost_reasons.entry(child).or_default().insert(u);
            origin.entry(child).or_insert(u_origin);
            let total = deps.reverse_reasons.get(child).map_or(0, Vec::len);
            if total > 0 && lost_reasons[child].len() >= total {
                falls.insert(child);
                gone.insert(child);
                queue.push_back(child);
            }
        }
        // If `u` is actually gone (removed or fell) and opens a Thread, anything that depends on
        // that Thread loses its opening too.
        if removed.contains(u) || falls.contains(u) {
            for &(affected, kind) in deps.hanging_from.get(u).into_iter().flatten() {
                if kind == HangingKind::ThreadSetup
                    && !gone.contains(affected)
                    && propagated_threads.insert(affected)
                {
                    origin.entry(affected).or_insert(u_origin);
                    queue.push_back(affected);
                }
            }
        }
    }

    let actually_gone: HashSet<&'a str> = removed.iter().chain(&falls).copied().collect();

    // Step 2: Left hanging (questions, plants, payoffs, reveals, deliveries, sayings, beliefs).
    let mut hanging: BTreeMap<&'a str, (&'static str, BTreeSet<&'a str>, Option<&'a str>)> =
        BTreeMap::new();
    for (&tid, &(why, inside)) in &part_hanging {
        if !actually_gone.contains(tid) && !lost_reasons.contains_key(tid) {
            hanging
                .entry(tid)
                .or_insert_with(|| (why, BTreeSet::from([inside]), Some(inside)));
        }
    }

    let mut hanging_queue: VecDeque<&'a str> = {
        let mut all: Vec<&'a str> = actually_gone.iter().copied().collect();
        all.sort_unstable();
        all.into()
    };
    let mut visited_hanging_sources: HashSet<&'a str> = actually_gone.clone();

    while let Some(u) = hanging_queue.pop_front() {
        let u_is_gone = actually_gone.contains(u);
        let u_origin = origin.get(u).copied();
        for &(affected, kind) in deps.hanging_from.get(u).into_iter().flatten() {
            // Secondary propagation from a hanging Delivery/Saying only fires for Beliefs citing it.
            if !u_is_gone && kind != HangingKind::BeliefLosesDelivery {
                continue;
            }
            if actually_gone.contains(affected) || lost_reasons.contains_key(affected) {
                continue;
            }
            let entry = hanging.entry(affected).or_insert_with(|| {
                (
                    kind.why(),
                    BTreeSet::new(),
                    if is_part { u_origin } else { None },
                )
            });
            entry.1.insert(u);
            if matches!(
                snap.get(affected).map(|r| &r.body),
                Some(Body::Delivery(_) | Body::Saying(_))
            ) && visited_hanging_sources.insert(affected)
            {
                hanging_queue.push_back(affected);
            }
        }
        // Kept edges touching a gone record (e.g. a kept relates_to edge on a removed character).
        if u_is_gone {
            for &edge_id in deps.kept_edges_by_end.get(u).into_iter().flatten() {
                if actually_gone.contains(edge_id) || lost_reasons.contains_key(edge_id) {
                    continue;
                }
                let entry = hanging.entry(edge_id).or_insert_with(|| {
                    (
                        "link loses an endpoint",
                        BTreeSet::new(),
                        if is_part { u_origin } else { None },
                    )
                });
                entry.1.insert(u);
            }
        }
    }

    // Step 3: Collect items and truthful counts.
    let mut items: Vec<Affected<'a>> = Vec::new();
    let mut keeps_set: BTreeSet<&'a str> = BTreeSet::new();

    if root.keep {
        keeps_set.insert(root.id.as_str());
    }
    if is_part {
        let mut inside_keeps: Vec<&'a Record> = removed
            .iter()
            .filter(|&&id| id != root.id.as_str())
            .filter_map(|&id| snap.get(id))
            .filter(|r| r.keep)
            .collect();
        inside_keeps.sort_by_key(|r| (r.event_page().is_none(), r.event_page(), &r.id));
        for r in inside_keeps {
            keeps_set.insert(r.id.as_str());
            items.push(Affected {
                record: r,
                status: ImpactStatus::Removed,
                why: "inside the removed Part",
                lost: vec![root.id.as_str()],
                remaining: Vec::new(),
                inside: Some(r.id.as_str()),
            });
        }
    }

    let mut fallen_list: Vec<&'a Record> = falls.iter().filter_map(|&id| snap.get(id)).collect();
    fallen_list.sort_by_key(|r| (!r.keep, r.event_page().is_none(), r.event_page(), &r.id));
    let falls_count = fallen_list.len();
    for r in fallen_list {
        if r.keep {
            keeps_set.insert(r.id.as_str());
        }
        let lost: Vec<&str> = lost_reasons
            .get(r.id.as_str())
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let why = if lost.len() == 1 && deps.rationalizes_pairs.contains(&(r.id.as_str(), lost[0]))
        {
            "only rationalizes a removed record"
        } else {
            "every recorded reason is gone"
        };
        items.push(Affected {
            record: r,
            status: ImpactStatus::Falls,
            why,
            lost,
            remaining: Vec::new(),
            inside: is_part
                .then(|| origin.get(r.id.as_str()).copied())
                .flatten(),
        });
    }

    let mut shaken_list: Vec<&'a Record> = lost_reasons
        .keys()
        .filter(|&&id| !gone.contains(id))
        .filter_map(|&id| snap.get(id))
        .collect();
    shaken_list.sort_by_key(|r| (!r.keep, r.event_page().is_none(), r.event_page(), &r.id));
    let shaken_count = shaken_list.len();
    for r in shaken_list {
        if r.keep {
            keeps_set.insert(r.id.as_str());
        }
        let lost: Vec<&str> = lost_reasons[r.id.as_str()].iter().copied().collect();
        let remaining: Vec<&str> = deps
            .reverse_reasons
            .get(r.id.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|p| !gone.contains(p) && !propagated_threads.contains(p))
            .collect();
        items.push(Affected {
            record: r,
            status: ImpactStatus::Shaken,
            why: "loses a reason, still has another",
            lost,
            remaining,
            inside: is_part
                .then(|| origin.get(r.id.as_str()).copied())
                .flatten(),
        });
    }

    let mut hanging_list: Vec<(&'a Record, &'static str, Vec<&'a str>, Option<&'a str>)> = hanging
        .into_iter()
        .filter_map(|(id, (why, lost, inside))| {
            let r = snap.get(id)?;
            Some((r, why, lost.into_iter().collect(), inside))
        })
        .collect();
    hanging_list.sort_by_key(|(r, ..)| (!r.keep, r.event_page().is_none(), r.event_page(), &r.id));
    let left_hanging_count = hanging_list.len();
    for (r, why, lost, inside) in hanging_list {
        if r.keep {
            keeps_set.insert(r.id.as_str());
        }
        items.push(Affected {
            record: r,
            status: ImpactStatus::LeftHanging,
            why,
            lost,
            remaining: Vec::new(),
            inside,
        });
    }

    // Prioritize keeps first so they are never silently dropped by `limit`, then falls, shaken, left_hanging.
    items.sort_by_key(|a| {
        let bucket = match a.status {
            ImpactStatus::Removed => 0,
            ImpactStatus::Falls => 1,
            ImpactStatus::Shaken => 2,
            ImpactStatus::LeftHanging => 3,
        };
        (
            !a.record.keep,
            bucket,
            a.record.event_page().is_none(),
            a.record.event_page(),
            &a.record.id,
        )
    });

    WithoutAnalysis {
        unplaced: false,
        counts: WithoutCounts {
            falls: falls_count,
            shaken: shaken_count,
            left_hanging: left_hanging_count,
            keeps: keeps_set.len(),
        },
        items,
        keep_ids: keeps_set.into_iter().collect(),
    }
}

/// How many records outside a placed Part depend on it (used by `slice shape`).
pub(crate) fn used_elsewhere(telling: &Telling<'_>, part_id: &str) -> usize {
    let a = analyze_without(telling, part_id);
    if a.unplaced {
        0
    } else {
        a.counts.falls + a.counts.shaken + a.counts.left_hanging
    }
}

/// The story without `target` (a record or a Part): what falls, what is shaken, what is left hanging,
/// and which `keep` records are among them.
pub(crate) fn without_slice(
    snap: &Snapshot,
    telling: &Telling<'_>,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let Some(root) = snap.get(target) else {
        return Err(ProjectionError::Invalid(format!(
            "slice 'without' needs a record in this view, not {target}"
        )));
    };
    let analysis = analyze_without(telling, root.id.as_str());
    let mut notes = Notes::new();
    if analysis.unplaced {
        add_note(&mut notes, &root.id, json!({"unplaced": true}));
        return Ok(bounded(limit, [root]).with_notes(notes));
    }

    let keeps_shown: Vec<&str> = analysis.keep_ids.iter().copied().take(limit).collect();
    add_note(
        &mut notes,
        &root.id,
        json!({
            "keep": root.keep.then_some(true),
            "keeps": keeps_shown,
        }),
    );
    for item in &analysis.items {
        add_note(
            &mut notes,
            &item.record.id,
            json!({
                "status": item.status.name(),
                "why": item.why,
                "lost": item.lost,
                "remaining": item.remaining,
                "inside": item.inside,
                "keep": item.record.keep.then_some(true),
            }),
        );
    }

    let totals = BTreeMap::from([
        ("falls", analysis.counts.falls),
        ("shaken", analysis.counts.shaken),
        ("left_hanging", analysis.counts.left_hanging),
        ("keeps", analysis.counts.keeps),
    ]);
    let found = std::iter::once(root).chain(analysis.items.iter().map(|i| i.record));
    let mut result = SliceResult {
        totals,
        ..bounded(limit, found).with_notes(notes)
    };
    result.truncated |= analysis.keep_ids.len() > limit;
    Ok(result)
}

/// Find the innermost placed Part holding a record (or the Part itself if `r` is a Part).
fn record_part<'a>(
    id: &'a str,
    snap: &'a Snapshot,
    layout: &Layout<'a>,
    given_page: &HashMap<&'a str, i64>,
) -> Option<&'a str> {
    let r = snap.get(id)?;
    match &r.body {
        Body::Part(_) => Some(r.id.as_str()),
        Body::Edge(e) => {
            if let Some(p) = r.valid_from_page {
                if let Some(part) = layout.innermost_at(p).into_iter().next() {
                    return Some(part);
                }
            }
            record_part(&e.src, snap, layout, given_page)
                .or_else(|| record_part(&e.dst, snap, layout, given_page))
        }
        Body::Thread(t) => t
            .setup_event_id
            .as_deref()
            .and_then(|ev| record_part(ev, snap, layout, given_page))
            .or_else(|| {
                r.valid_from_page
                    .and_then(|p| layout.innermost_at(p).into_iter().next())
            }),
        _ => {
            let page = Floors::of(r, &snap.records)
                .page
                .or_else(|| given_page.get(r.id.as_str()).copied());
            page.and_then(|p| layout.innermost_at(p).into_iter().next())
        }
    }
}

fn lca_of_parts<'a>(
    layout: &Layout<'a>,
    parts: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<&'a str> {
    let mut iter = parts.into_iter();
    let mut cur = iter.next()??;
    for next in iter {
        let next = next?;
        cur = layout.lca(cur, next)?;
    }
    Some(cur)
}

struct Symptom<'a> {
    id: &'a str,
    is_problem: bool,
    starts: Vec<&'a str>,
    part: Option<&'a str>,
    tried_count: usize,
    excuse_src: Option<&'a str>,
    excuse_dst: Option<&'a str>,
}

/// Open Problems and `rationalizes` workarounds inside `target` (or all, when `target` is empty),
/// what they lead back to, enclosing Parts' premises, and counts from `without`.
pub(crate) fn problems_slice<'a>(
    snap: &'a Snapshot,
    telling: &Telling<'a>,
    target: &str,
    limit: usize,
) -> SliceResult {
    let layout = &telling.layout;
    let deps = &telling.deps;

    let mut given_page: HashMap<&str, i64> = HashMap::new();
    for &(id, page) in &telling.given {
        given_page
            .entry(id)
            .and_modify(|p| *p = (*p).min(page))
            .or_insert(page);
    }

    let scope_family: Option<HashSet<&str>> = if target.is_empty() {
        None
    } else {
        snap.get(target).map(|r| layout.family(r.id.as_str()))
    };
    let in_scope = |part: Option<&str>| match &scope_family {
        None => true,
        Some(fam) => part.is_some_and(|p| fam.contains(p)),
    };

    let mut symptoms: Vec<Symptom<'_>> = Vec::new();

    for (r, p) in snap.problems() {
        if p.status != ProblemStatus::Open {
            continue;
        }
        let where_ids: &[String] = if p.on.is_empty() {
            &p.because_of
        } else {
            &p.on
        };
        let parts: Vec<Option<&str>> = where_ids
            .iter()
            .map(|id| record_part(id, snap, layout, &given_page))
            .collect();
        let included = if scope_family.is_none() {
            true
        } else {
            parts.iter().any(|&pt| in_scope(pt))
                || in_scope(
                    r.valid_from_page
                        .and_then(|pg| layout.innermost_at(pg).into_iter().next()),
                )
        };
        if !included {
            continue;
        }
        let part = if parts.is_empty() {
            r.valid_from_page
                .and_then(|pg| layout.innermost_at(pg).into_iter().next())
        } else {
            lca_of_parts(layout, parts)
        };
        let trace_from: &[String] = if !p.because_of.is_empty() {
            &p.because_of
        } else {
            &p.on
        };
        let starts: Vec<&str> = trace_from
            .iter()
            .filter_map(|id| snap.get(id).map(|rec| rec.id.as_str()))
            .collect();
        symptoms.push(Symptom {
            id: r.id.as_str(),
            is_problem: true,
            starts,
            part,
            tried_count: p.tried.len(),
            excuse_src: None,
            excuse_dst: None,
        });
    }

    for (r, e) in snap.edges() {
        if e.rel != Rel::Rationalizes {
            continue;
        }
        let src_part = record_part(&e.src, snap, layout, &given_page);
        let dst_part = record_part(&e.dst, snap, layout, &given_page);
        let own_part = r
            .valid_from_page
            .and_then(|pg| layout.innermost_at(pg).into_iter().next());
        let included = in_scope(src_part) || in_scope(dst_part) || in_scope(own_part);
        if !included {
            continue;
        }
        let part = src_part.or(dst_part).or(own_part);
        let starts: Vec<&str> = snap
            .get(&e.dst)
            .map(|rec| vec![rec.id.as_str()])
            .unwrap_or_default();
        symptoms.push(Symptom {
            id: r.id.as_str(),
            is_problem: false,
            starts,
            part,
            tried_count: 0,
            excuse_src: Some(e.src.as_str()),
            excuse_dst: Some(e.dst.as_str()),
        });
    }

    // BFS backward from each symptom over `back_all` (exact links `trace_back` follows).
    let mut reached: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    for (idx, sym) in symptoms.iter().enumerate() {
        let mut dists: HashMap<&str, usize> = HashMap::new();
        let mut queue: VecDeque<(&str, usize)> = VecDeque::new();
        for &start in &sym.starts {
            if dists.insert(start, 0).is_none() {
                queue.push_back((start, 0));
            }
        }
        while let Some((cur, d)) = queue.pop_front() {
            for &parent in deps.back_all.get(cur).into_iter().flatten() {
                if dists.insert(parent, d + 1).is_none() {
                    queue.push_back((parent, d + 1));
                }
            }
        }
        for (node, d) in dists {
            reached.entry(node).or_default().push((idx, d));
        }
    }

    struct CauseInfo<'a> {
        id: &'a str,
        indices: Vec<usize>,
        max_dist: usize,
        sum_dist: usize,
        lowest_part: Option<&'a str>,
        depth: usize,
    }

    let mut all_reached: HashMap<&str, CauseInfo<'_>> = HashMap::new();
    for (node, mut hits) in reached {
        hits.sort_unstable_by_key(|&(i, _)| i);
        let indices: Vec<usize> = hits.iter().map(|&(i, _)| i).collect();
        let max_dist = hits.iter().map(|&(_, d)| d).max().unwrap_or(0);
        let sum_dist: usize = hits.iter().map(|&(_, d)| d).sum();
        let lowest_part = lca_of_parts(layout, indices.iter().map(|&i| symptoms[i].part));
        let depth = lowest_part.map_or(0, |p| layout.depth(p));
        all_reached.insert(
            node,
            CauseInfo {
                id: node,
                indices,
                max_dist,
                sum_dist,
                lowest_part,
                depth,
            },
        );
    }

    // Deduplicate: where one record explains the exact same symptoms as another further up, keep the nearer.
    // By monotonicity of reachability, any upstream node with the same explained set has an incoming
    // back_all edge from a node with the same explained set.
    let mut dropped: HashSet<&str> = HashSet::new();
    for (&u, u_info) in &all_reached {
        for &b in deps.back_all.get(u).into_iter().flatten() {
            if let Some(b_info) = all_reached.get(b) {
                if u_info.indices == b_info.indices
                    && (u_info.max_dist, u_info.sum_dist) < (b_info.max_dist, b_info.sum_dist)
                {
                    dropped.insert(b);
                }
            }
        }
    }

    let mut causes: Vec<&CauseInfo<'_>> = all_reached
        .values()
        .filter(|c| !dropped.contains(c.id))
        .collect();
    // Most explained first, then lowest Part (deepest in tree), then nearest, then ID.
    causes.sort_by_key(|c| {
        (
            Reverse(c.indices.len()),
            Reverse(c.depth),
            c.sum_dist,
            c.max_dist,
            c.id,
        )
    });

    // Enclosing Parts' premises: Facts that an enclosing Part `depends_on`.
    let mut enclosing_parts: BTreeSet<&str> = BTreeSet::new();
    if let Some(target_rec) = (!target.is_empty()).then(|| snap.get(target)).flatten() {
        for p in layout.ancestors(target_rec.id.as_str()) {
            enclosing_parts.insert(p);
        }
    }
    for sym in &symptoms {
        if let Some(p) = sym.part {
            for anc in layout.ancestors(p) {
                enclosing_parts.insert(anc);
            }
        }
    }
    if target.is_empty() && enclosing_parts.is_empty() {
        for &part_id in deps.part_premises.keys() {
            enclosing_parts.insert(part_id);
        }
    }

    let mut premise_of: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut premise_entries: Vec<(&str, &str, bool)> = Vec::new();
    for &part_id in &enclosing_parts {
        for &fact_id in deps.part_premises.get(part_id).into_iter().flatten() {
            premise_of.entry(fact_id).or_default().push(part_id);
            premise_entries.push((part_id, fact_id, !all_reached.contains_key(fact_id)));
        }
    }
    for parts in premise_of.values_mut() {
        parts.sort_by_key(|&p| (Reverse(layout.depth(p)), p));
        parts.dedup();
    }
    premise_entries.sort_by_key(|&(p, f, untouched)| (untouched, Reverse(layout.depth(p)), p, f));

    let open_problems = symptoms.iter().filter(|s| s.is_problem).count();
    let workarounds = symptoms.len() - open_problems;
    let repeated_ids: Vec<&str> = symptoms
        .iter()
        .filter(|s| s.is_problem && s.tried_count >= 2)
        .map(|s| s.id)
        .collect();
    let shared_causes = causes.iter().filter(|c| c.indices.len() >= 2).count();
    let share_nothing = symptoms.len() >= 2 && shared_causes == 0;
    let untouched_premises = premise_of
        .keys()
        .filter(|&&f| !all_reached.contains_key(f))
        .count();

    // Priority order for bounded output:
    // 1. target Part (if given)
    // 2. shared causes (most explained first, then lowest)
    // 3. open Problems with 2+ tried
    // 4. enclosing Parts' premises (blamed first, then untouched)
    // 5. remaining open Problems and workarounds
    // 6. remaining single-problem causes
    let mut ordered_ids: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut push_id = |id: &'a str| {
        if seen.insert(id) && snap.get(id).is_some() {
            ordered_ids.push(id);
        }
    };
    if let Some(target_rec) = (!target.is_empty()).then(|| snap.get(target)).flatten() {
        push_id(target_rec.id.as_str());
    }
    for c in causes.iter().filter(|c| c.indices.len() >= 2) {
        push_id(c.id);
    }
    for &id in &repeated_ids {
        push_id(id);
    }
    for &(_, fact_id, _) in &premise_entries {
        push_id(fact_id);
    }
    for sym in &symptoms {
        push_id(sym.id);
    }
    for c in causes.iter().filter(|c| c.indices.len() < 2) {
        push_id(c.id);
    }

    let found_records = ordered_ids.iter().filter_map(|id| snap.get(id));
    let mut result = bounded(limit, found_records);

    // Build notes only for records that survived `bounded(limit)` so `without` runs at most `limit` times.
    let mut notes = Notes::new();

    if let Some(target_rec) = (!target.is_empty()).then(|| snap.get(target)).flatten() {
        let mut tnote = Map::new();
        if !telling.placed(target_rec.id.as_str()) {
            tnote.insert("unplaced".into(), json!(true));
        }
        if share_nothing {
            tnote.insert("problems_share_nothing".into(), json!(true));
        }
        if !repeated_ids.is_empty() {
            let shown: Vec<&str> = repeated_ids.iter().copied().take(limit).collect();
            tnote.insert("repeated_fixes".into(), json!(shown));
        }
        if !premise_entries.is_empty() {
            let list: Vec<Value> = premise_entries
                .iter()
                .take(limit)
                .map(|&(p, f, untouched)| {
                    let mut m = Map::new();
                    m.insert("part".into(), json!(p));
                    m.insert("fact".into(), json!(f));
                    if untouched {
                        m.insert("no_problem_leads_to".into(), json!(true));
                    }
                    Value::Object(m)
                })
                .collect();
            tnote.insert("premises".into(), Value::Array(list));
        }
        if !tnote.is_empty() {
            notes.insert(target_rec.id.clone(), tnote);
        }
    }

    let mut sym_by_id: HashMap<&str, &Symptom<'_>> = HashMap::new();
    for sym in &symptoms {
        sym_by_id.insert(sym.id, sym);
    }

    for id in result.snapshot.records.keys() {
        let id_str = id.as_str();
        if let Some(&sym) = sym_by_id.get(id_str) {
            if sym.is_problem {
                add_note(
                    &mut notes,
                    id_str,
                    json!({
                        "kind": "problem",
                        "part": sym.part,
                        "tried_count": (sym.tried_count > 0).then_some(sym.tried_count),
                        "repeated_fixes": (sym.tried_count >= 2).then_some(true),
                        "shares_nothing": share_nothing.then_some(true),
                    }),
                );
            } else {
                add_note(
                    &mut notes,
                    id_str,
                    json!({
                        "kind": "workaround",
                        "excuse": sym.excuse_src,
                        "for": sym.excuse_dst,
                        "part": sym.part,
                        "shares_nothing": share_nothing.then_some(true),
                    }),
                );
            }
        }

        let is_premise = premise_of.contains_key(id_str);
        if let Some(info) = all_reached.get(id_str) {
            if !dropped.contains(id_str) || is_premise {
                let mut explains: Vec<&str> =
                    info.indices.iter().map(|&i| symptoms[i].id).collect();
                explains.sort_unstable();
                let w = analyze_without(telling, id_str);
                add_note(
                    &mut notes,
                    id_str,
                    json!({
                        "explains": explains,
                        "lowest_part": info.lowest_part,
                        "without": (!w.unplaced).then(|| w.counts.json()),
                        "premise_of": premise_of.get(id_str),
                    }),
                );
            }
        } else if let Some(parts) = premise_of.get(id_str) {
            let w = analyze_without(telling, id_str);
            add_note(
                &mut notes,
                id_str,
                json!({
                    "premise_of": parts,
                    "no_problem_leads_to": true,
                    "without": (!w.unplaced).then(|| w.counts.json()),
                }),
            );
        }
    }

    result.totals = BTreeMap::from([
        ("open_problems", open_problems),
        ("workarounds", workarounds),
        ("repeated_fixes", repeated_ids.len()),
        ("causes", causes.len()),
        ("shared_causes", shared_causes),
        ("premises", premise_of.len()),
        ("untouched_premises", untouched_premises),
    ]);
    result.with_notes(notes)
}
