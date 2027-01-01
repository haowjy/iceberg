//! What a change costs, and where the author's complaints meet.
use super::*;
use crate::parts::Telling;
use crate::schema::*;
use crate::slices::{bounded, SliceResult};
use serde_json::json;
use std::cmp::Reverse;

#[derive(Clone, Copy, PartialEq)]
enum Strength {
    Must,
    Reason,
    End,
    /// Who and where. A scene has to be recast without them, but they don't explain it.
    Setting,
}

#[derive(Clone, Copy)]
pub(crate) struct Link<'a> {
    pub from: &'a str,
    pub to: &'a str,
    pub edge: Option<&'a Record>,
    strength: Strength,
    word: &'static str,
}

/// The same links for tracing in either direction, taking records out, and finding causes.
/// An edge is both a record that needs its endpoints and evidence for a link between them.
pub(crate) fn visit_dependencies<'a>(snap: &'a Snapshot, mut emit: impl FnMut(Link<'a>)) {
    use Strength::*;
    let mut reveals = BTreeMap::new();
    let mut add = |from: &'a str, to: &'a str, strength, word, edge| {
        if snap.get(from).is_some() && snap.get(to).is_some() {
            emit(Link {
                from,
                to,
                strength,
                word,
                edge,
            });
        }
    };
    for r in snap.records.values() {
        let id = r.id.as_str();
        let mut needs = |from: Option<&'a String>, strength, word| {
            if let Some(from) = from {
                add(from, id, strength, word, None);
            }
        };
        match &r.body {
            Body::Edge(e) => {
                let (a, b) = (&e.src, &e.dst);
                needs(Some(a), Must, "source");
                needs(Some(b), Must, "destination");
                let mut link = |from, to, strength, word| add(from, to, strength, word, Some(r));
                match e.rel {
                    Rel::DependsOn
                        if snap.get(a).is_some_and(|r| matches!(r.body, Body::Part(_)))
                            && snap.get(b).is_some_and(|r| matches!(r.body, Body::Fact(_))) =>
                    {
                        link(b, a, End, "premise");
                    }
                    Rel::DependsOn => link(b, a, Reason, "depends_on"),
                    Rel::CausedBy => link(b, a, Reason, "cause"),
                    Rel::Rationalizes => link(b, a, Reason, "rationalizes"),
                    Rel::Enables => link(a, b, Reason, "enabler"),
                    Rel::PayoffFor | Rel::Foreshadows => {
                        let (plant, payoff) = if e.rel == Rel::PayoffFor {
                            (b, a)
                        } else {
                            (a, b)
                        };
                        link(plant, payoff, End, "plant");
                        link(payoff, plant, End, "payoff");
                    }
                    _ => {}
                }
            }
            Body::Event(e) => {
                needs(e.location_id.as_ref(), Setting, "place");
                for who in e.present_chars().collect::<BTreeSet<_>>() {
                    add(who, id, Setting, "character", None);
                }
            }
            Body::Belief(b) => {
                needs(Some(&b.target), Must, "target");
                needs(Some(&b.holder), Must, "holder");
                needs(b.source_event.as_ref(), Reason, "source");
                needs(b.origin_event_id.as_ref(), Reason, "origin");
                needs(b.delivery_id.as_ref(), Reason, "delivery");
            }
            Body::Delivery(d) => {
                needs(d.event_id.as_ref(), Must, "event");
                needs(d.fact_id.as_ref(), Must, "fact");
                needs(Some(&d.recipient_id), Must, "recipient");
            }
            Body::Saying(s) => {
                needs(Some(&s.speaker), Must, "speaker");
                needs(s.event_id.as_ref(), Must, "event");
                needs(s.target.as_ref(), Must, "target");
                needs(s.liken_as.as_ref(), Must, "image");
            }
            Body::Reader(x) => {
                needs(Some(&x.target), Must, "target");
                if x.exposure != Exposure::Withheld {
                    reveals
                        .entry(x.target.as_str())
                        .and_modify(|only| *only = None)
                        .or_insert(Some(id));
                }
            }
            Body::Thread(t) => {
                needs(t.parent_id.as_ref(), Reason, "parent");
                needs(t.setup_event_id.as_ref(), End, "setup");
                for end in t.closers() {
                    needs(Some(end), End, "closing");
                }
            }
            Body::Signal(s) => needs(s.target.as_ref(), Must, "target"),
            Body::Voice(v) => needs(v.char_id.as_ref(), Must, "character"),
            Body::Image(i) => needs(i.parent_id.as_ref(), Reason, "parent"),
            _ => {}
        }
    }
    for (to, only) in reveals {
        if let (Some(from), Some(Body::Fact(_))) = (only, snap.get(to).map(|r| &r.body)) {
            add(from, to, End, "reveal", None);
        }
    }
}

#[derive(Default)]
pub(crate) struct DepIndex<'a> {
    back: HashMap<&'a str, Inputs<'a>>,
    forward: HashMap<&'a str, Vec<Link<'a>>>,
}

#[derive(Default)]
struct Inputs<'a> {
    links: Vec<Link<'a>>,
    reasons: usize,
    ends: usize,
}

#[derive(Default)]
pub(crate) struct Loss {
    reasons: usize,
    ends: usize,
    setting: bool,
    falls: bool,
}

impl Link<'_> {
    pub(crate) fn explains(&self) -> bool {
        self.strength != Strength::Setting
    }
}

impl<'a> DepIndex<'a> {
    pub(crate) fn new(snap: &'a Snapshot) -> Self {
        let mut index = Self::default();
        visit_dependencies(snap, |link| {
            let inputs = index.back.entry(link.to).or_default();
            inputs.links.push(link);
            inputs.reasons += usize::from(link.strength == Strength::Reason);
            inputs.ends += usize::from(link.strength == Strength::End);
            // Removing the edge itself also removes the reason. Losing either endpoint
            // already takes the edge with it, so count the loss just once, at the edge.
            let trigger = link.edge.map_or(link.from, |r| r.id.as_str());
            index.forward.entry(trigger).or_default().push(link);
        });
        index
    }

    fn incoming(&self, id: &str) -> &[Link<'a>] {
        self.back.get(id).map_or(&[], |i| &i.links)
    }

    fn explanations(&self, id: &str) -> impl Iterator<Item = &Link<'a>> {
        self.incoming(id).iter().filter(|l| l.explains())
    }

    /// Each fallen record joins the work list once. A partial loss never propagates.
    pub(crate) fn sweep(&self, removed: &HashSet<&'a str>) -> HashMap<&'a str, Loss> {
        let mut pending: Vec<_> = removed.iter().copied().collect();
        let mut losses = HashMap::<_, Loss>::new();
        while let Some(id) = pending.pop() {
            for link in self.forward.get(id).into_iter().flatten() {
                let to = link.to;
                if removed.contains(to) {
                    continue;
                }
                let inputs = &self.back[to];
                let loss = losses.entry(to).or_default();
                if loss.falls {
                    continue;
                }
                loss.falls = match link.strength {
                    Strength::Must => true,
                    Strength::Reason => {
                        loss.reasons += 1;
                        loss.reasons == inputs.reasons
                    }
                    Strength::End => {
                        loss.ends += 1;
                        // Two links can name the same closing or plant.
                        loss.ends == inputs.ends
                            && inputs.links.iter().any(|other| {
                                other.strength == Strength::End && other.from != link.from
                            })
                    }
                    Strength::Setting => {
                        loss.setting = true;
                        false
                    }
                };
                if loss.falls {
                    pending.push(to);
                }
            }
        }
        losses
    }
}

type Counts = BTreeMap<&'static str, usize>;

struct Impact<'a> {
    removed: HashSet<&'a str>,
    losses: HashMap<&'a str, Loss>,
    counts: Counts,
}

impl Loss {
    pub(crate) fn breaks_keep(&self) -> bool {
        self.falls || self.ends > 0 || self.setting
    }

    fn status(&self) -> &'static str {
        if self.falls {
            "falls"
        } else if self.reasons > 0 {
            "shaken"
        } else {
            "left_hanging"
        }
    }
}

impl<'a> Telling<'a> {
    fn without(&self, target: &'a str) -> Impact<'a> {
        let removed = if self.has(target) {
            self.contents(target)
        } else {
            HashSet::from([target])
        };
        let losses = self.deps.sweep(&removed);
        let keeps = removed
            .iter()
            .chain(losses.keys())
            .filter(|&&id| self.snap.records[id].keep)
            .count();
        let mut counts = Counts::from([
            ("falls", 0),
            ("shaken", 0),
            ("left_hanging", 0),
            ("assertions", 0),
            ("keeps", keeps),
        ]);
        for (&id, loss) in &losses {
            let r = &self.snap.records[id];
            if r.is_node() || r.keep {
                *counts.get_mut(loss.status()).unwrap() += 1;
            } else if loss.falls {
                *counts.get_mut("assertions").unwrap() += 1;
            }
        }
        Impact {
            removed,
            losses,
            counts,
        }
    }

    pub(crate) fn used_elsewhere(&self, id: &'a str) -> usize {
        let n = self.without(id).counts;
        n["falls"] + n["shaken"] + n["left_hanging"]
    }
}

pub(crate) fn without_slice<'a>(
    snap: &'a Snapshot,
    telling: &Telling<'a>,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let root = snap.get(target).ok_or_else(|| {
        ProjectionError::Invalid(format!(
            "slice 'without' needs a record in this view, not {target}"
        ))
    })?;
    let impact = telling.without(&root.id);
    let (removed, losses) = (&impact.removed, &impact.losses);
    let mut items: Vec<_> = losses
        .keys()
        .chain(removed)
        .map(|&id| &snap.records[id])
        .filter(|r| r.keep || (r.is_node() && !removed.contains(r.id.as_str())))
        .collect();
    items.sort_by_key(|r| {
        let loss = losses.get(r.id.as_str());
        let page = r.own_dates().page;
        (
            !r.keep,
            loss.map(|l| (!l.falls, l.reasons == 0)),
            page.is_none(),
            page,
            &r.id,
        )
    });
    let mut result = bounded(limit, std::iter::once(root).chain(items));
    result.totals = impact.counts;
    for id in &result.order {
        let r = &snap.records[id];
        let note = result.notes.entry(id.clone()).or_default();
        if r.keep {
            note.insert("keep".into(), json!(true));
        }
        if id == target {
            if telling.has(id) && !telling.placed(id) {
                note.insert("unplaced".into(), json!(true));
            }
            continue;
        }
        let Some(loss) = losses.get(id.as_str()) else {
            note.insert("status".into(), json!("removed"));
            continue;
        };
        let mut lost = BTreeMap::<_, BTreeSet<_>>::new();
        let mut remaining = BTreeSet::new();
        for link in telling.deps.incoming(id) {
            let source = link
                .edge
                .filter(|e| removed.contains(e.id.as_str()))
                .map_or(link.from, |e| &e.id);
            if removed.contains(source) || losses.get(source).is_some_and(|l| l.falls) {
                lost.entry(link.word).or_default().insert(source);
            } else if link.strength == Strength::Reason {
                remaining.insert(source);
            }
        }
        note.insert("status".into(), json!(loss.status()));
        note.insert("lost".into(), json!(lost));
        if !loss.falls && loss.reasons > 0 {
            note.insert("remaining".into(), json!(remaining));
        }
    }
    result.notes.retain(|_, note| !note.is_empty());
    Ok(result)
}

type Explanations<'a> = HashMap<&'a str, Vec<&'a str>>;

impl<'a> DepIndex<'a> {
    /// Walk back once per complaint. The first visits also give a depth-first
    /// finishing order for the union of the walks, even when links form cycles.
    fn causes(&self, starts: &BTreeMap<&'a str, Vec<&'a str>>) -> (Explanations<'a>, Vec<&'a str>) {
        let mut explains = Explanations::new();
        let mut finished = Vec::new();
        for (&problem, roots) in starts {
            let mut stack: Vec<_> = roots.iter().map(|&id| (id, false)).collect();
            while let Some((id, done)) = stack.pop() {
                if done {
                    finished.push(id);
                    continue;
                }
                let hits = explains.entry(id).or_default();
                if hits.last() == Some(&problem) {
                    continue;
                }
                if hits.is_empty() {
                    stack.push((id, true));
                }
                hits.push(problem);
                stack.extend(self.explanations(id).map(|l| (l.from, false)));
            }
        }

        // Downstream first. Upstream can only gain explanations, so equal
        // counts mean equal sets. A cycle keeps its first entry, parallel
        // causes keep one each.
        let mut covered = HashSet::new();
        let mut nearest = Vec::new();
        for id in finished.into_iter().rev() {
            if covered.insert(id) {
                nearest.push(id);
                let mut stack = vec![id];
                while let Some(cur) = stack.pop() {
                    for link in self.explanations(cur) {
                        if explains[link.from].len() == explains[id].len()
                            && covered.insert(link.from)
                        {
                            stack.push(link.from);
                        }
                    }
                }
            }
        }
        (explains, nearest)
    }
}

/// Open complaints and workarounds, located where they show, traced from
/// the author's suggested cause when there is one.
pub(crate) fn problems_slice<'a>(
    snap: &'a Snapshot,
    telling: &Telling<'a>,
    target: &str,
    limit: usize,
) -> SliceResult {
    let layout = &telling.layout;
    let root = snap.get(target);
    let scope = root.map(|r| layout.family(&r.id));
    let mut enclosing = BTreeSet::new();
    if let Some(r) = root {
        enclosing.extend(layout.ancestors(&r.id));
    }
    let at = |page: i64| layout.innermost_at(page).first().copied();
    let mut starts = BTreeMap::new();
    let mut locations = BTreeMap::new();
    let mut repeated = BTreeSet::new();
    let mut open = 0;
    let mut include = |r: &'a Record, parts: &[Option<&'a str>], roots: &'a [String]| {
        let own = r.valid_from_page.and_then(at);
        let mut sites = parts.iter().copied().flatten().chain(own);
        if let Some(family) = &scope {
            if !sites.clone().any(|p| family.contains(p)) {
                return;
            }
        }
        for part in sites.clone() {
            enclosing.extend(layout.ancestors(part));
        }
        let id = r.id.as_str();
        let part = if let Body::Problem(p) = &r.body {
            open += 1;
            if p.tried.len() >= 2 {
                repeated.insert(id);
            }
            layout.common(parts.iter().copied()).or(own)
        } else {
            sites.next()
        };
        locations.insert(id, part);
        starts.insert(
            id,
            roots
                .iter()
                .map(String::as_str)
                .filter(|id| snap.get(id).is_some())
                .collect(),
        );
    };
    for (r, p) in snap
        .problems()
        .filter(|(_, p)| p.status == ProblemStatus::Open)
    {
        let (sites, roots) = match (p.on.as_slice(), p.because_of.as_slice()) {
            ([], ids) | (ids, []) => (ids, ids),
            pair => pair,
        };
        let parts: Vec<_> = sites.iter().map(|s| telling.location(s)).collect();
        include(r, &parts, roots);
    }
    for (r, e) in snap.edges().filter(|(_, e)| e.rel == Rel::Rationalizes) {
        let parts = [telling.location(&e.src), telling.location(&e.dst)];
        include(r, &parts, std::slice::from_ref(&e.dst));
    }
    if root.is_none() && enclosing.is_empty() {
        enclosing.extend(layout.parts.keys().copied());
    }
    let mut premises = BTreeMap::<_, BTreeSet<_>>::new();
    for part in enclosing {
        for link in telling.deps.incoming(part) {
            if link.word == "premise" {
                premises.entry(link.from).or_default().insert(part);
            }
        }
    }

    let (explains, mut causes) = telling.deps.causes(&starts);
    let lowest = |id: &str| layout.common(explains[id].iter().map(|p| locations[p]));
    causes.sort_by_cached_key(|&id| {
        let depth = lowest(id).map_or(0, |p| layout.depth(p));
        (Reverse(explains[id].len()), Reverse(depth), id)
    });
    let shared = causes.partition_point(|&id| explains[id].len() > 1);
    let ordered = causes[..shared]
        .iter()
        .chain(&repeated)
        .chain(premises.keys())
        .chain(starts.keys())
        .chain(&causes[shared..])
        .copied();
    let mut result = bounded(
        limit,
        root.into_iter().chain(ordered.map(|id| &snap.records[id])),
    );
    result.totals = Counts::from([
        ("open_problems", open),
        ("workarounds", starts.len() - open),
        ("repeated_fixes", repeated.len()),
        ("causes", causes.len()),
        ("shared_causes", shared),
        ("premises", premises.len()),
        (
            "untouched_premises",
            premises
                .keys()
                .filter(|p| !explains.contains_key(**p))
                .count(),
        ),
    ]);

    for id in &result.order {
        let id = id.as_str();
        let note = result.notes.entry(id.into()).or_default();
        if id == target && !telling.placed(id) {
            note.insert("unplaced".into(), json!(true));
        }
        if let Some(Some(part)) = locations.get(id) {
            note.insert("part".into(), json!(part));
        }
        if repeated.contains(id) {
            note.insert("repeated_fixes".into(), json!(true));
        }
        if let Some(parts) = premises.get(id) {
            note.insert("premise_of".into(), json!(parts));
            if !explains.contains_key(id) {
                note.insert("no_problem_leads_to".into(), json!(true));
            }
        }
        if premises.contains_key(id) || causes.contains(&id) {
            if let Some(hits) = explains.get(id) {
                note.insert("explains".into(), json!(hits));
                if let Some(part) = lowest(id) {
                    note.insert("lowest_part".into(), json!(part));
                }
            }
            note.insert(
                "without".into(),
                json!(telling.without(&snap.records[id].id).counts),
            );
        }
    }
    result.notes.retain(|_, note| !note.is_empty());
    result
}
