//! What a change costs, and where the author's complaints meet.
use super::*;
use crate::parts::Telling;
use crate::schema::*;
use crate::slices::{bounded, SliceResult};
use serde_json::json;
use std::cmp::Reverse;
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
enum Strength {
    Must,
    /// Deleting an effect also removes the line giving its cause. Editing it does not change its cause.
    Endpoint,
    /// A comparison needs its sides. Each side merely answers the others.
    Side,
    Reason,
    End,
    /// Cast, place, mentions and reader context call for revision, not collapse.
    Context,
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
pub(crate) fn visit_dependencies<'a>(snap: &'a Snapshot, emit: impl FnMut(Link<'a>)) {
    visit(snap.records.values(), |id| snap.get(id), |_| false, emit)
}

fn visit<'a>(
    records: impl Iterator<Item = &'a Record>,
    get: impl Fn(&str) -> Option<&'a Record>,
    retired: impl Fn(&str) -> bool,
    mut emit: impl FnMut(Link<'a>),
) {
    use Strength::*;
    let mut reveals = BTreeMap::new();
    let present = |id: &str| get(id).is_some() || retired(id);
    let mut add = |from: &'a str, to: &'a str, strength, word, edge| {
        // Retired endpoints get their own dangling-reference or reopening
        // diagnostic. Only live links can supply the two ends of a story arc.
        if get(to).is_some() && (get(from).is_some() || strength != End && retired(from)) {
            emit(Link {
                from,
                to,
                strength,
                word,
                edge,
            });
        }
    };
    for r in records {
        let id = r.id.as_str();
        let mut needs = |from: Option<&'a String>, strength, word| {
            if let Some(from) = from {
                add(from, id, strength, word, None);
            }
        };
        needs(r.frame_id.as_ref(), Must, "telling");
        match &r.body {
            Body::Parallel(p) => {
                for piece in p.sides.distinct_pieces() {
                    add(piece, id, Side, "side", None);
                }
                for (field, target) in p.refs() {
                    add(target, id, Must, field, None);
                }
            }
            Body::Edge(e) => {
                let (a, b) = (e.src.as_str(), e.dst.first());
                let mut effect = None;
                let mut link = |from, to, strength, word| {
                    effect = Some(to);
                    add(from, to, strength, word, Some(r));
                };
                match e.rel {
                    Rel::DependsOn
                        if !e.dst.is_joint()
                            && get(a).is_some_and(|r| matches!(r.body, Body::Part(_)))
                            && get(b).is_some_and(|r| matches!(r.body, Body::Fact(_))) =>
                    {
                        link(b, a, End, "premise");
                    }
                    Rel::DependsOn | Rel::CausedBy => {
                        let word = if e.rel == Rel::DependsOn {
                            "depends_on"
                        } else {
                            "cause"
                        };
                        // Trace every premise. The sweep takes them out together at
                        // the edge, which itself falls on the first missing endpoint.
                        if e.dst.iter().all(present) {
                            for dst in e.dst.iter() {
                                link(dst, a, Reason, word);
                            }
                        }
                    }
                    Rel::Needs => link(b, a, Context, "needs"),
                    Rel::Rationalizes => link(b, a, Reason, "rationalizes"),
                    Rel::Enables => link(a, b, Reason, "enabler"),
                    Rel::PayoffFor | Rel::Foreshadows => {
                        let (plant, payoff) = if e.rel == Rel::PayoffFor {
                            (b, a)
                        } else {
                            (a, b)
                        };
                        link(plant, payoff, End, "plant");
                        add(payoff, plant, End, "payoff", Some(r));
                    }
                    _ => {}
                }
                let mut endpoint = |from, field| {
                    let strength = if effect == Some(from) { Endpoint } else { Must };
                    add(from, id, strength, field, None);
                };
                endpoint(a, "source");
                for dst in e.dst.iter() {
                    endpoint(dst, "destination");
                }
            }
            Body::Event(e) => {
                needs(e.location_id.as_ref(), Context, "place");
                for item in &e.mentions {
                    needs(Some(item), Context, "mentions");
                }
                for who in e.present_chars().collect::<BTreeSet<_>>() {
                    if Some(who) == e.teller.as_deref() {
                        add(who, id, Must, "teller", None);
                    } else {
                        add(who, id, Context, "character", None);
                    }
                }
            }
            Body::Belief(b) => {
                needs(Some(&b.target), Must, "target");
                needs(Some(&b.holder), Must, "holder");
                needs(b.source_event.as_ref(), Reason, "source");
                needs(b.delivery_id.as_ref(), Reason, "delivery");
            }
            Body::Delivery(d) => {
                needs(d.event_id.as_ref(), Must, "event");
                needs(d.fact_id.as_ref(), Must, "fact");
                needs(Some(&d.recipient_id), Must, "recipient");
            }
            Body::Play(p) => {
                needs(Some(&p.what), Must, "player");
                needs(Some(&p.scheme), Must, "scheme");
                needs(p.storyline.as_ref(), Must, "storyline");
            }
            Body::Saying(s) => {
                needs(Some(&s.speaker), Must, "speaker");
                needs(s.event_id.as_ref(), Must, "event");
                needs(s.target.as_ref(), Must, "target");
                needs(s.liken_as.as_ref(), Must, "image");
            }
            Body::Want(w) => {
                needs(Some(&w.owner), Must, "owner");
                needs(w.for_who.as_ref(), Must, "for");
                needs(w.from.as_ref(), Reason, "from");
            }
            Body::Expectation(x) => {
                needs(Some(&x.target), Must, "target");
                for cause in &x.because_of {
                    needs(Some(cause), Reason, "cue");
                }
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
        if let (Some(from), Some(Body::Fact(_))) = (only, get(to).map(|r| &r.body)) {
            add(from, to, End, "reveal", None);
        }
    }
}

/// Tracing and revision warnings follow the same directed links. A sole reveal
/// or a payoff can leave something hanging on deletion, but cannot cause it.
pub(crate) type Dependencies<'a> = HashMap<&'a str, Vec<(&'a str, Option<&'a Record>)>>;

pub(crate) fn dependency_links<'a>(
    records: impl Iterator<Item = &'a Record>,
    get: impl Fn(&str) -> Option<&'a Record>,
    retired: impl Fn(&str) -> bool,
    forward: bool,
) -> Dependencies<'a> {
    let mut links = Dependencies::new();
    visit(records, get, retired, |link| {
        if !link.explains() && !matches!(link.word, "needs" | "mentions") {
            return;
        }
        if !forward {
            links
                .entry(link.to)
                .or_default()
                .push((link.from, link.edge));
        } else if link.strength != Strength::Endpoint && !matches!(link.word, "payoff" | "reveal") {
            links.entry(link.from).or_default().push((link.to, None));
            if let Some(edge) = link.edge {
                links
                    .entry(&edge.id)
                    .or_default()
                    .push((link.to, Some(edge)));
            }
        }
    });
    links
}

#[derive(Default)]
pub(crate) struct DepIndex<'a> {
    detached: Vec<Link<'a>>,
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
    context: bool,
    fell_at: Option<usize>,
}

impl Link<'_> {
    pub(crate) fn explains(&self) -> bool {
        !matches!(self.strength, Strength::Context | Strength::Side)
    }

    pub(crate) fn side(&self) -> bool {
        self.strength == Strength::Side
    }
}

impl<'a> DepIndex<'a> {
    pub(crate) fn new(snap: &'a Snapshot) -> Self {
        Self::build(snap, |_, _, _| false)
    }

    fn build(snap: &'a Snapshot, detached: impl Fn(&str, &str, &str) -> bool) -> Self {
        let mut index = Self::default();
        visit_dependencies(snap, |link| {
            let inputs = index.back.entry(link.to).or_default();
            inputs.links.push(link);
            inputs.reasons += usize::from(link.strength == Strength::Reason);
            inputs.ends += usize::from(link.strength == Strength::End);
            // Removing the edge itself also removes the reason. Losing either endpoint
            // already takes the edge with it, so count the loss just once, at the edge.
            let trigger = link.edge.map_or(link.from, |r| r.id.as_str());
            if detached(link.to, link.from, link.word) {
                index.detached.push(link);
            } else {
                index.forward.entry(trigger).or_default().push(link);
            }
        });
        index
    }

    /// An edited record can drop an input even when both IDs survive.
    /// Count that loss once, even if the old source itself later falls.
    pub(crate) fn before_edit(snap: &'a Snapshot, now: &Snapshot, edited: &HashSet<&str>) -> Self {
        if edited.is_empty() {
            return Self::new(snap);
        }
        let mut retained = HashSet::new();
        visit_dependencies(now, |link| {
            if edited.contains(link.to) {
                retained.insert((link.to, link.from, link.word));
            }
        });
        Self::build(snap, |to, from, word| {
            word != "reveal" && edited.contains(to) && !retained.contains(&(to, from, word))
        })
    }

    fn incoming(&self, id: &str) -> &[Link<'a>] {
        self.back.get(id).map_or(&[], |i| &i.links)
    }

    fn explanations(&self, id: &str) -> impl Iterator<Item = &Link<'a>> {
        self.incoming(id).iter().filter(|l| l.explains())
    }

    /// Each fallen record joins the work list once. A partial loss never propagates.
    pub(crate) fn sweep(&self, removed: &HashSet<&'a str>) -> HashMap<&'a str, Loss> {
        // Work in waves so a consequence never gets listed as its own cause.
        let mut pending = VecDeque::from([(&self.detached, 1)]);
        pending.extend(
            removed
                .iter()
                .filter_map(|id| Some((self.forward.get(id)?, 1))),
        );
        let mut losses = HashMap::<_, Loss>::new();
        while let Some((links, wave)) = pending.pop_front() {
            for link in links {
                let to = link.to;
                if removed.contains(to) {
                    continue;
                }
                let inputs = &self.back[to];
                let loss = losses.entry(to).or_default();
                if loss.fell_at.is_some() {
                    continue;
                }
                let falls = match link.strength {
                    Strength::Must | Strength::Endpoint | Strength::Side => true,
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
                    Strength::Context => {
                        loss.context = true;
                        false
                    }
                };
                if falls {
                    loss.fell_at = Some(wave);
                    if let Some(next) = self.forward.get(to) {
                        pending.push_back((next, wave + 1));
                    }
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
    assertions: Vec<&'a Record>,
}

impl Loss {
    pub(crate) fn breaks_keep(&self) -> bool {
        self.fell_at.is_some() || self.ends > 0 || self.context
    }

    fn status(&self) -> &'static str {
        if self.fell_at.is_some() {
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
            ("keeps", keeps),
        ]);
        let mut assertions = Vec::new();
        for (&id, loss) in &losses {
            let r = &self.snap.records[id];
            if (r.is_node() && !matches!(r.body, Body::Parallel(_))) || r.keep {
                *counts.get_mut(loss.status()).unwrap() += 1;
            } else if loss.fell_at.is_some() {
                assertions.push(r);
            }
        }
        counts.insert("assertions", assertions.len());
        Impact {
            assertions,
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
        .filter(|r| {
            r.keep
                || (r.is_node()
                    && !matches!(r.body, Body::Parallel(_))
                    && !removed.contains(r.id.as_str()))
        })
        .collect();
    items.sort_by_cached_key(|r| {
        let loss = losses.get(r.id.as_str());
        let page = r.own_dates().page;
        (
            !r.keep,
            loss.map(|l| (l.fell_at.is_none(), l.fell_at.is_none() && l.reasons == 0)),
            page.is_none(),
            page,
            &r.id,
        )
    });
    let mut result = bounded(limit, std::iter::once(root).chain(items));
    let gone =
        |id: &str| removed.contains(id) || losses.get(id).is_some_and(|l| l.fell_at.is_some());
    // A cut may take several sides, a whole Part, or a record whose dependent falls. Cross each row once.
    let rows: BTreeSet<_> = removed
        .iter()
        .copied()
        .chain(losses.iter().filter_map(|(&id, l)| l.fell_at.map(|_| id)))
        .flat_map(|id| telling.deps.forward.get(id).into_iter().flatten())
        .filter(|l| l.side())
        .map(|l| l.to)
        .collect();
    let answers: BTreeSet<_> = rows
        .into_iter()
        .flat_map(|id| telling.deps.incoming(id))
        .filter(|l| l.side() && !gone(l.from))
        .map(|l| l.from)
        .collect();
    if !answers.is_empty() {
        result
            .notes
            .entry(target.into())
            .or_default()
            .insert("counterparts".into(), json!(answers));
        result.extend(limit, answers.into_iter().filter_map(|id| snap.get(id)));
    }
    // A step has no record that can fall. Describe the gap on the cut itself,
    // without changing the totals or making the Scheme depend on its examples.
    let mut empty = BTreeMap::new();
    for (r, p) in snap.plays() {
        if !gone(&p.scheme)
            && !p.storyline.as_deref().is_some_and(gone)
            && matches!(
                snap.get(&p.what).map(|r| &r.body),
                Some(Body::Part(_) | Body::Event(_))
            )
        {
            *empty
                .entry((&p.scheme, &p.storyline, &p.name))
                .or_insert(true) &= gone(&r.id);
        }
    }
    let lost: Vec<_> = empty
        .into_iter()
        .filter(|(_, lost)| *lost)
        .map(|((scheme, line, name), _)| json!({"scheme":scheme,"in":line,"name":name}))
        .collect();
    if !lost.is_empty() {
        result
            .notes
            .entry(target.into())
            .or_default()
            .insert("lost_steps".into(), json!(lost));
    }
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
            if removed.contains(id.as_str()) {
                note.insert("status".into(), json!("removed"));
            }
            continue;
        };
        let mut lost = BTreeMap::<_, BTreeSet<_>>::new();
        let mut remaining = BTreeSet::new();
        let gone = |id: &str| {
            removed.contains(id)
                || losses
                    .get(id)
                    .and_then(|l| l.fell_at)
                    .is_some_and(|wave| loss.fell_at.is_none_or(|here| wave < here))
        };
        let inputs = telling.deps.incoming(id);
        let broken: HashSet<_> = inputs
            .iter()
            .filter(|l| gone(l.from))
            .filter_map(|l| l.edge.map(|r| &r.id))
            .collect();
        for link in inputs {
            if gone(link.from) {
                lost.entry(link.word).or_default().insert(link.from);
            } else if let Some(edge) = link.edge.filter(|e| gone(&e.id)) {
                if !broken.contains(&edge.id) {
                    lost.entry(link.word).or_default().insert(&edge.id);
                }
            } else if link.strength == Strength::Reason {
                remaining.insert(link.from);
            }
        }
        note.insert("status".into(), json!(loss.status()));
        note.insert("lost".into(), json!(lost));
        if loss.fell_at.is_none() && loss.reasons > 0 {
            note.insert("remaining".into(), json!(remaining));
        }
    }
    result.notes.retain(|_, note| !note.is_empty());
    let mut result = with_reasons(snap, result, limit, Some(&telling.deps), Some(removed));
    let mut assertions = impact.assertions;
    assertions.sort_by_key(|r| &r.id);
    result.extend(limit, assertions);
    Ok(result)
}

fn live<'a>(snap: &'a Snapshot, id: &'a str, seen: &mut HashSet<&'a str>) -> bool {
    let Some(r) = snap.get(id) else { return false };
    !seen.insert(id)
        || match &r.body {
            Body::Edge(e) => live(snap, &e.src, seen) && e.dst.iter().all(|d| live(snap, d, seen)),
            Body::Saying(s) => {
                live(snap, &s.speaker, seen)
                    && s.target.as_deref().is_none_or(|t| live(snap, t, seen))
            }
            _ => true,
        }
}

/// Show the author's actual lines beside the answer: support edges that carry a
/// joint reason, ground, objection or dissent, plus nested objections and stances
/// on everything shown. None of these enter the dependency walk.
pub(crate) fn with_reasons<'a>(
    snap: &'a Snapshot,
    mut result: SliceResult,
    limit: usize,
    deps: Option<&DepIndex<'a>>,
    cut: Option<&HashSet<&'a str>>,
) -> SliceResult {
    if result.truncated {
        return result;
    }
    let mut comments: HashMap<&'a str, Vec<(&'a Record, Option<&'a Record>)>> = HashMap::new();
    let mut queue: VecDeque<&'a str> = result
        .order
        .iter()
        .filter_map(|id| snap.get(id).map(|r| r.id.as_str()))
        .collect();
    let mut seen: HashSet<&'a str> = queue.iter().copied().collect();
    let (mut extra, mut checked) = (Vec::new(), HashSet::new());
    let mut add = |r: &'a Record, queue: &mut VecDeque<&'a str>, expand: bool| {
        if seen.insert(&r.id) {
            extra.push(r);
            if expand {
                queue.push_back(&r.id);
            }
        }
    };
    for r in snap.records.values() {
        let (target, source) = match &r.body {
            Body::Edge(e) if e.rel == Rel::CountsAgainst => (e.dst.first(), Some(e.src.as_str())),
            Body::Saying(s) => match s.target.as_deref() {
                Some(t) if t.starts_with('^') => (t, None),
                _ => continue,
            },
            _ => continue,
        };
        checked.clear();
        if !live(snap, &r.id, &mut checked) {
            continue;
        }
        comments
            .entry(target)
            .or_default()
            .push((r, source.and_then(|s| snap.get(s))));
        // Even when only an objection or its source was cut, show what it questioned.
        if cut.is_some_and(|cut| {
            !cut.contains(target)
                && (cut.contains(r.id.as_str()) || source.is_some_and(|s| cut.contains(s)))
        }) {
            add(r, &mut queue, true);
            add(&snap.records[target], &mut queue, true);
        }
    }
    if let Some(deps) = deps {
        for id in queue.iter().copied().collect::<Vec<_>>() {
            let mut edges: Vec<_> = deps.incoming(id).iter().filter_map(|l| l.edge).collect();
            edges.sort_by_key(|r| &r.id);
            edges.dedup_by_key(|r| &r.id);
            if comments.contains_key(id)
                || edges.iter().any(|r| {
                    comments.contains_key(r.id.as_str())
                        || matches!(&r.body, Body::Edge(e) if e.annotated())
                })
            {
                edges.into_iter().for_each(|e| add(e, &mut queue, true));
            }
        }
    }
    while let Some(id) = queue.pop_front() {
        for &(comment, source) in comments.get(id).into_iter().flatten() {
            add(comment, &mut queue, true);
            if let Some(src) = source {
                add(src, &mut queue, false);
            }
        }
    }
    result.extend(limit, extra);
    result
}

type Starts<'a> = BTreeMap<&'a str, Vec<&'a str>>;

#[derive(Default)]
struct Causes<'a> {
    downstream: HashMap<&'a str, Vec<&'a str>>,
    summary: HashMap<&'a str, (usize, Option<&'a str>)>,
    nearest: Vec<&'a str>,
}

impl<'a> Causes<'a> {
    /// Recover the actual complaint IDs only for the bounded rows we show.
    fn explains(&self, id: &'a str, starts: &Starts<'a>) -> Vec<&'a str> {
        let mut seen = HashSet::from([id]);
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            stack.extend(self.downstream[cur].iter().filter(|&&d| seen.insert(d)));
        }
        starts
            .iter()
            .filter_map(|(&p, roots)| roots.iter().any(|r| seen.contains(r)).then_some(p))
            .collect()
    }
}

/// A chain passes one growing set upstream. Parallel branches share the
/// same set until one of them gains another complaint.
type Hits<'a> = Rc<HashSet<&'a str>>;

fn unite<'a>(into: &mut Hits<'a>, mut other: Hits<'a>) {
    if other.len() > into.len() {
        std::mem::swap(into, &mut other);
    }
    if !other.is_empty() && !Rc::ptr_eq(into, &other) {
        Rc::make_mut(into).extend(other.iter().copied());
    }
}

impl<'a> DepIndex<'a> {
    fn causes(
        &self,
        starts: &Starts<'a>,
        locations: &BTreeMap<&'a str, Option<&'a str>>,
        layout: &crate::parts::Layout<'a>,
    ) -> Causes<'a> {
        // Kosaraju's two walks, limited to records a complaint reaches. The
        // first records the reverse links and a depth-first finishing order.
        let mut result = Causes::default();
        let mut local = HashMap::<_, Vec<_>>::new();
        let mut seen = HashSet::new();
        let mut finished = Vec::new();
        for (&problem, roots) in starts {
            for &id in roots {
                local.entry(id).or_default().push(problem);
            }
            let mut stack: Vec<_> = roots.iter().map(|&id| (id, false)).collect();
            while let Some((id, done)) = stack.pop() {
                if done {
                    finished.push(id);
                } else if seen.insert(id) {
                    stack.push((id, true));
                    result.downstream.entry(id).or_default();
                    for link in self.explanations(id) {
                        result.downstream.entry(link.from).or_default().push(id);
                        stack.push((link.from, false));
                    }
                }
            }
        }

        // Each cycle is one cause. Its downstream neighbours have already
        // been counted. Each explains a subset of its complaints, so equal
        // counts on one link prove equal sets, even with several roots.
        let mut pending = HashMap::<_, Vec<Hits>>::new();
        for id in finished.into_iter().rev() {
            if !seen.remove(id) {
                continue;
            }
            let mut members = Vec::new();
            let mut stack = vec![id];
            let mut hits = Hits::default();
            let mut sites = Vec::new();
            let mut most = 0;
            while let Some(cur) = stack.pop() {
                members.push(cur);
                for set in pending.remove(cur).into_iter().flatten() {
                    unite(&mut hits, set);
                }
                for &problem in local.get(cur).into_iter().flatten() {
                    Rc::make_mut(&mut hits).insert(problem);
                    sites.push(locations[problem]);
                }
                for &child in &result.downstream[cur] {
                    if seen.remove(child) {
                        stack.push(child);
                    } else if let Some(&(count, part)) = result.summary.get(child) {
                        most = most.max(count);
                        sites.push(part);
                    }
                }
            }
            if hits.len() > most {
                result.nearest.push(id);
            }
            let summary = (hits.len(), layout.common(sites));
            for &cur in &members {
                result.summary.insert(cur, summary);
            }
            for link in members.iter().flat_map(|cur| self.explanations(cur)) {
                if seen.contains(link.from) {
                    pending.entry(link.from).or_default().push(Rc::clone(&hits));
                }
            }
        }
        result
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
    let mut starts = BTreeMap::new();
    let mut locations = BTreeMap::new();
    let mut repeated = BTreeSet::new();
    let mut open = 0;
    let mut include = |r: &'a Record, parts: &[Option<&'a str>], roots: &'a [String]| {
        let own = r.valid_from_page.and_then(|page| layout.innermost_at(page));
        let mut sites = parts.iter().copied().flatten().chain(own);
        if let Some(family) = &scope {
            if !sites.clone().any(|p| family.contains(p)) {
                return;
            }
        }
        for part in sites.clone() {
            for ancestor in layout.ancestors(part) {
                if !enclosing.insert(ancestor) {
                    break;
                }
            }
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
        let parts = [telling.location(&e.src), telling.location(e.dst.first())];
        include(r, &parts, e.dst.as_slice());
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

    let mut found = telling.deps.causes(&starts, &locations, layout);
    let causes = &mut found.nearest;
    causes.sort_by_cached_key(|&id| {
        let (count, part) = found.summary[id];
        let depth = part.map_or(0, |p| layout.ancestors(p).count());
        (Reverse(count), Reverse(depth), id)
    });
    let shared = causes.partition_point(|&id| found.summary[id].0 > 1);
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
                .filter(|p| !found.summary.contains_key(**p))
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
            if !found.summary.contains_key(id) {
                note.insert("no_problem_leads_to".into(), json!(true));
            }
        }
        if premises.contains_key(id) || found.nearest.contains(&id) {
            if let Some(&(_, part)) = found.summary.get(id) {
                note.insert(
                    "explains".into(),
                    json!(found.explains(&snap.records[id].id, &starts)),
                );
                if let Some(part) = part {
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
    with_reasons(snap, result, limit, Some(&telling.deps), None)
}
