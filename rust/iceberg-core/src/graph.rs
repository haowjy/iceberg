use super::*;
use crate::parts::Layout;
use crate::positions::*;
use schema::*;
use std::{cmp::Reverse, collections::BinaryHeap};
type Interval = (Option<i64>, Option<i64>);
const WAIVERS: &[&str] = &["Fact", "Constraint"];

/// Which place each place is inside.
#[derive(Default)]
struct Inside<'a>(HashMap<&'a str, Vec<&'a str>>);

impl Inside<'_> {
    /// Being in the kitchen and being in the house is being in one place.
    fn same_place(&self, a: &str, b: &str) -> bool {
        self.reaches(a, b) || self.reaches(b, a)
    }

    fn reaches(&self, from: &str, to: &str) -> bool {
        let (mut seen, mut queue) = (HashSet::from([from]), vec![from]);
        while let Some(place) = queue.pop() {
            if place == to {
                return true;
            }
            let outer = self.0.get(place).into_iter().flatten().copied();
            queue.extend(outer.filter(|&p| seen.insert(p)));
        }
        false
    }
}

/// Only a position on the same clock (or an undated starting position)
/// can witness a scene. An explicit end never revives a prior visit.
fn at_time<'a>(
    steps: &'a [Position<'a>],
    story: bool,
    when: Option<i64>,
) -> impl Iterator<Item = &'a Position<'a>> {
    let latest = steps
        .iter()
        .filter_map(|p| p.start(story))
        .filter(|&at| Some(at) <= when)
        .max();
    steps.iter().filter(move |p| {
        p.start(story) == latest
            && (latest.is_some() || p.start(!story).is_none())
            && current((latest, p.until(story)), when)
    })
}

/// A pickup, handoff or move needs its own evidence. An earlier pickup
/// explains that change only, even when the item was mentioned many times.
fn check_moves(live: &HashMap<&str, &Record>, moves: &Moves, inside: &Inside, report: &mut Report) {
    let mut mentions: HashMap<_, Vec<_>> = HashMap::new();
    for r in live.values() {
        if let Body::Event(e) = &r.body {
            for item in &e.mentions {
                mentions
                    .entry((scope(r), item.as_str()))
                    .or_default()
                    .push(r.own_dates());
            }
        }
    }
    for (&(world, who), steps) in moves {
        let object = matches!(live[who].body, Body::Object(_));
        let story = story_clock(steps);
        let mut previous: Option<Position> = None;
        for now in steps.chunk_by(|a, b| a.start(story) == b.start(story)) {
            let current = *now.last().unwrap();
            let time = current.start(story);
            for (i, a) in now.iter().enumerate() {
                for b in &now[i + 1..] {
                    let mut evidence = vec![a.record.id.as_str(), b.record.id.as_str()];
                    let (code, field) = if a.held && b.held {
                        if a.at == b.at {
                            continue;
                        }
                        (TWO_HOLDERS, "holds")
                    } else {
                        // A room and its building are compatible. A concurrent
                        // location for a held object must agree with its keeper.
                        let place = if b.held {
                            let Some(p) = moves
                                .get(&(world, b.at))
                                .and_then(|steps| at_time(steps, story, time).next())
                            else {
                                continue;
                            };
                            evidence.push(&p.record.id);
                            p.at
                        } else {
                            b.at
                        };
                        if inside.same_place(a.at, place) {
                            continue;
                        }
                        (TWO_LOCATIONS, "located_at")
                    };
                    report.emit(
                        code,
                        who,
                        field,
                        &evidence,
                        format!("Conflicting positions for {who} at the same time"),
                        format!(
                            "Give {} and {} different starts, or correct one",
                            a.record.id, b.record.id
                        ),
                    );
                }
            }
            if let Some(old) = previous {
                let changed = old.held != current.held
                    || if old.held {
                        old.at != current.at
                    } else {
                        !inside.same_place(old.at, current.at)
                    };
                let explained = || {
                    mentions.get(&(world, who)).into_iter().flatten().any(|d| {
                        let at = if story { d.story } else { d.page };
                        old.start(story) < at && at <= time
                    })
                };
                if object && changed && !explained() {
                    let (a, b) = (&old.record.id, &current.record.id);
                    report.emit(
                        MISSING_MOVE,
                        who,
                        "position",
                        &[a, b],
                        format!(
                            "{who} changes from {} to {} without a scene",
                            old.at, current.at
                        ),
                        format!("Name {who} in an Event's mentions after {a} and by {b}"),
                    );
                }
            }
            previous = Some(current);
        }
    }
}

type Claim<'a> = (&'a str, Option<&'a str>, &'a str, &'a str, Interval);

fn conflicts(mut claims: Vec<Claim<'_>>, report: &mut Report) {
    claims.sort_unstable_by_key(|&(x, frame, id, _, (start, _))| (x, frame, start, id));
    for group in claims.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let mut ends = BinaryHeap::new();
        let mut open: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
        for (i, &(x, _, id, owner, (start, end))) in group.iter().enumerate() {
            if !overlaps((start, end), (start, end)) {
                continue;
            }
            while let Some(&Reverse((until, other, old))) = ends.peek() {
                if start.is_none_or(|t| t < until) {
                    break;
                }
                ends.pop();
                let ids = open.get_mut(other).unwrap();
                ids.remove(&old);
                if ids.is_empty() {
                    open.remove(other);
                }
            }
            let rivals = open.iter().filter(|&(&other, _)| owner != other);
            if let Some(&first) = rivals.filter_map(|(_, ids)| ids.first()).min() {
                let prior = group[first].2;
                report.emit(TWO_CONTROLLERS, x, "controls", &[prior, id],
                    "Exclusive control overlaps",
                    format!("End {prior} or {id} with valid_until_story, or drop props.exclusive from one"));
            }
            open.entry(owner).or_default().insert(i);
            if let Some(t) = end {
                ends.push(Reverse((t, owner, i)));
            }
        }
    }
}

fn current((a, b): Interval, time: Option<i64>) -> bool {
    time.is_none_or(|t| a.is_none_or(|start| start <= t) && b.is_none_or(|end| t < end))
}

type Rank<'a> = Option<(i64, Reverse<&'a str>)>;

#[derive(Default)]
struct Vertex<'a> {
    children: Vec<&'a str>,
    incoming: usize,
    // Reverse makes the smallest id win equal-rank ties at every merge.
    ancestor: Rank<'a>,
}

#[derive(Default)]
pub(crate) struct Dag<'a>(HashMap<&'a str, Vertex<'a>>);

impl<'a> Dag<'a> {
    pub(crate) fn add(&mut self, parent: &'a str, child: &'a str) {
        self.0.entry(parent).or_default().children.push(child);
        self.0.entry(child).or_default().incoming += 1;
    }

    pub(crate) fn consistent(mut self) -> bool {
        self.drain(|_, rank| rank);
        self.0.is_empty()
    }

    fn drain(&mut self, mut visit: impl FnMut(&'a str, Rank<'a>) -> Rank<'a>) {
        let mut ready: Vec<_> = self
            .0
            .iter()
            .filter_map(|(&id, v)| (v.incoming == 0).then_some(id))
            .collect();
        while let Some(id) = ready.pop() {
            let v = self.0.remove(id).unwrap();
            let rank = visit(id, v.ancestor);
            for child in v.children {
                let next = self.0.get_mut(child).unwrap();
                next.ancestor = next.ancestor.max(rank);
                next.incoming -= 1;
                if next.incoming == 0 {
                    ready.push(child);
                }
            }
        }
    }

    fn check(
        mut self,
        cycle: Code,
        field: &str,
        nodes: &HashMap<&str, &Record>,
        report: &mut Report,
    ) {
        self.drain(|id, mut rank| {
            if cycle == CAUSAL_CYCLE {
                if let Some(time) = nodes.get(id).and_then(|n| n.event_time()) {
                    if let Some((t, Reverse(ancestor))) = rank {
                        if t >= time {
                            report.emit(
                                CAUSE_AFTER_EFFECT,
                                id,
                                "t_story",
                                &[ancestor],
                                "Cause must precede effect",
                                format!("Set t_story on {id} later than {t}, when its cause {ancestor} happens"),
                            );
                        }
                    }
                    rank = rank.max(Some((time, Reverse(id))));
                }
            }
            rank
        });
        for id in self.0.keys() {
            let link = match field {
                "rel" => "a causal edge touching",
                "dst" => "dst on",
                _ => "the parent of",
            };
            report.emit(
                cycle,
                id,
                field,
                &[],
                "Cycle blocks topological ordering",
                format!("Remove or redirect {link} {id} to break the cycle"),
            );
        }
    }
}

#[derive(Default)]
struct Perception<'a> {
    about_event: HashSet<(&'a str, &'a str)>,
    paths: HashMap<(&'a str, &'a str), Vec<Interval>>,
}

impl<'a> Perception<'a> {
    fn authorized(
        &self,
        live: &HashMap<&str, &Record>,
        r: &Record,
        b: &Belief,
        secret: bool,
        event: bool,
        moves: &Moves,
    ) -> bool {
        // Hearing about a tale does not put a witness inside it.
        let foreign = |id: &str| live.get(id).is_some_and(|x| x.frame_id != r.frame_id);
        if b.source_event.as_deref().is_some_and(foreign) {
            return false;
        }
        if let Some(did) = &b.delivery_id {
            if foreign(did) {
                return false;
            }
            return live.get(did.as_str()).is_some_and(|d| match &d.body {
                Body::Delivery(d) => {
                    !foreign(&b.target)
                        && !d.event_id.as_deref().is_some_and(foreign)
                        && d.authorizes(b, secret, event, r.valid_from_story)
                }
                Body::Saying(s) => s.authorizes(d, r, b, |id| live.get(id).copied()),
                _ => false,
            });
        }
        if foreign(&b.target) {
            return false;
        }
        let Some((source, Body::Event(ev))) = b
            .source_event
            .as_deref()
            .and_then(|s| Some((s, &live.get(s)?.body)))
        else {
            return false;
        };
        if secret && b.epistemic_state == Epistemic::KnowsTrue {
            return b.acquisition == Acquisition::Observed
                && !matches!((ev.t_story, r.valid_from_story), (Some(et), Some(bt)) if et > bt)
                && self.about_event.contains(&(b.target.as_str(), source))
                && ev.witnesses_char(&b.holder);
        }
        if secret || (event && source != b.target) {
            return false;
        }
        if ev.witnesses_char(&b.holder) {
            return true;
        }
        let Some(loc) = ev.location_id.as_deref() else {
            return false;
        };
        let Some(steps) = moves.get(&(scope(r), b.holder.as_str())) else {
            return false;
        };
        let story = ev.t_story.is_some() && story_clock(steps);
        let when = if story { ev.t_story } else { ev.t_page };
        for p in at_time(steps, story, when) {
            let h = p.at;
            if h == loc {
                return true;
            }
            if self
                .paths
                .get(&(h, loc))
                .into_iter()
                .flatten()
                .any(|&pp| current(pp, ev.t_story))
            {
                return true;
            }
        }
        false
    }
}

fn intersect(a: Interval, b: Interval) -> Interval {
    (a.0.max(b.0), [a.1, b.1].into_iter().flatten().min())
}

fn overlaps(a: Interval, b: Interval) -> bool {
    !matches!(intersect(a, b), (Some(s), Some(e)) if s >= e)
}

impl Record {
    fn event_time(&self) -> Option<i64> {
        if let Body::Event(Event { t_story, .. }) = self.body {
            t_story
        } else {
            None
        }
    }
    pub(crate) fn secret_fact_or_rule(&self) -> bool {
        matches!(self.body, Body::Fact(_) | Body::Constraint(_))
            && self.visibility() == Some(Visibility::Secret)
    }
    pub(crate) fn overlaps(&self, other: &Record) -> bool {
        let has_story = |r: &Record| r.valid_from_story.is_some() || r.valid_until_story.is_some();
        if has_story(self) && has_story(other) {
            overlaps(self.span(), other.span())
        } else {
            overlaps(self.span(), other.span())
                && overlaps(
                    (self.valid_from_page, self.valid_until_page),
                    (other.valid_from_page, other.valid_until_page),
                )
        }
    }

    fn span(&self) -> Interval {
        (self.valid_from_story, self.valid_until_story)
    }
}

fn endpoints(rel: Rel) -> (&'static [&'static str], &'static [&'static str]) {
    use Rel::*;
    const PLACE: &[&str] = &["Place"];
    const ENTITY: &[&str] = &["Char", "Group"];
    match rel {
        LocatedAt => (&[], PLACE),
        Holds => (&["Char"], &["Object"]),
        ConnectedTo | SightlineTo | SoundBleedsTo => (PLACE, PLACE),
        RelatesTo => (ENTITY, ENTITY),
        About => (
            &["Fact", "Constraint"],
            &["Char", "Group", "Constraint", "Place", "Object", "Event"],
        ),
        Hinders => (
            &[
                "Event",
                "Part",
                "Fact",
                "Constraint",
                "Char",
                "Group",
                "Object",
            ],
            &["Event", "Part", "Thread", "Want"],
        ),
        Advances | Grants | Costs | Ends => (&["Event", "Part"], &["Want"]),
        Opposes => (&["Want"], &["Want"]),
        Needs => (&["Event", "Part", "Saying"], NODE_KINDS),
        Implies => (
            &["Constraint", "Fact"],
            &["Fact", "Constraint", "Group", "Event", "Edge"],
        ),
        Refutes => (&["Fact", "Event", "Object"], &["Fact", "Event"]),
        BoundBy => (
            &["Char", "Group", "Place", "Object", "Event", "Voice", "Part"],
            &["Constraint"],
        ),
        Violates => (
            &["Event", "Char", "Group", "Voice", "Part"],
            &["Constraint"],
        ),
        MemberOf => (&["Char"], &["Group"]),
        Controls => (ENTITY, &["Place", "Object"]),
        Evokes => (&[], &["Image"]),
        Contains | CausedBy | Foreshadows | PayoffFor | DependsOn | Enables | Rationalizes
        | CountsAgainst => (&[], &[]),
    }
}

struct Graph<'a> {
    records: &'a Records,
    live: HashMap<&'a str, &'a Record>,
    history: HashMap<&'a str, Historical>,
}

impl<'a> Graph<'a> {
    fn new(records: &'a Records, history: &'a History, pass: Pass) -> Self {
        let included = |r: &Record| {
            r.canon_status == Status::Committed
                || (pass == Pass::Full && r.canon_status.retired().is_none())
        };
        let mut history: HashMap<_, _> = history.iter().map(|(id, h)| (id.as_str(), *h)).collect();
        for r in records.values() {
            if let Some(why) = r.canon_status.retired() {
                history.insert(&r.id, why);
            } else if included(r) {
                if let Some(old) = r.supersedes.as_deref() {
                    if records.get(old).is_some_and(included) {
                        history.entry(old).or_insert(Historical::Superseded);
                    }
                }
            }
        }
        let live = records
            .values()
            .filter(|r| included(r) && !history.contains_key(r.id.as_str()))
            .map(|r| (r.id.as_str(), r))
            .collect();
        Self {
            records,
            live,
            history,
        }
    }
    fn reference(
        &self,
        report: &mut Report,
        id: &str,
        field: &str,
        target: &str,
        expected: &[&str],
        remember: bool,
    ) {
        let kind = self.records.get(target).map(Record::kind);
        let known = self.live.contains_key(target)
            || (remember && self.history.get(target) == Some(&Historical::Superseded));
        if known && (expected.is_empty() || kind.is_none_or(|k| expected.contains(&k))) {
            return;
        }
        let (code, actual, advice) = if known {
            (
                REF_WRONG_KIND,
                kind.unwrap_or("missing"),
                format!("Point {field} on {id} at a {}", expected.join(" or ")),
            )
        } else if let Some(why) = self.history.get(target) {
            (
                REF_INACTIVE,
                "inactive",
                format!(
                    "Point {field} on {id} at a live record, or restore {target}, which is {}",
                    why.name()
                ),
            )
        } else if kind.is_some() {
            (
                REF_INACTIVE,
                "inactive",
                format!("Commit {target}, or point {field} on {id} at a committed record"),
            )
        } else {
            (
                REF_MISSING,
                "missing",
                format!("Create {target}, or correct {field} on {id}"),
            )
        };
        report
            .emit(
                code,
                id,
                field,
                &[target],
                format!("{field} references {target} ({actual})"),
                advice,
            )
            .kinds(actual, expected);
    }
}

impl Delivery {
    pub(crate) fn authorizes(
        &self,
        b: &Belief,
        secret: bool,
        event: bool,
        known: Option<i64>,
    ) -> bool {
        use Channel::*;
        if self.recipient_id != b.holder {
            return false;
        }
        let same_event =
            self.event_id.is_none() || b.source_event.is_none() || self.event_id == b.source_event;
        if secret && b.epistemic_state == Epistemic::KnowsTrue {
            return self.fact_id.as_ref() == Some(&b.target)
                && self.channel == InitialFact
                && !matches!((self.t_story, known), (Some(t), Some(k)) if t > k)
                && (b.acquisition != Acquisition::Observed || same_event);
        }
        if !same_event
            || (event && self.event_id.as_ref() != Some(&b.target))
            || (!event && self.fact_id.is_some() && self.fact_id.as_ref() != Some(&b.target))
        {
            return false;
        }
        match self.channel {
            InitialFact => self.fact_id.as_ref() == Some(&b.target),
            SensoryClue => !secret && b.epistemic_state != Epistemic::KnowsTrue,
            VisualAction => !secret,
        }
    }
}

impl<'a> Perception<'a> {
    fn spatial(&mut self, r: &'a Record, e: &'a Edge) {
        use Rel::*;
        let (src, dst) = (e.src.as_str(), e.dst.first());
        let span = r.span();
        match e.rel {
            SightlineTo => self.paths.entry((src, dst)).or_default().push(span),
            SoundBleedsTo => self.paths.entry((dst, src)).or_default().push(span),
            _ => {}
        }
    }
}

pub(super) fn validate(
    records: &Records,
    pack: Pack,
    history: &History,
    seeds: &[String],
    report: &mut Report,
) {
    use Rel::*;
    let graph = Graph::new(records, history, report.pass);
    let live = &graph.live;
    let mut perceptions: HashMap<_, Perception> = HashMap::new();
    let mut frames = Dag::default();
    let moves = moves(live.values().copied(), |id| live.get(id).copied());
    let mut inside = Inside::default();
    let mut acting = Vec::new();
    let mut causal = Dag::default();
    let mut warrants = Dag::default();
    let mut parents = Dag::default();
    let mut parts = Dag::default();
    let mut names = HashSet::new();
    for (&id, r) in live {
        if let Body::Scheme(s) = &r.body {
            names.extend(s.steps.iter().map(|step| (id, step.name.as_str(), true)));
            names.extend(s.roles.iter().map(|role| (id, role.as_str(), false)));
        }
    }
    let mut images = Dag::default();
    let mut wants = Dag::default();
    let mut parallels_dag = Dag::default();
    let mut places: HashMap<_, Dag> = HashMap::new();

    let mut canon_deaths: HashMap<(&str, Option<&str>), i64> = HashMap::new();
    let mut all_deaths: HashMap<(&str, Option<&str>), i64> = HashMap::new();
    let mut death = |id, frame, t: i64, status: Status| {
        let min_in = |map: &mut HashMap<_, i64>| {
            map.entry((id, frame))
                .and_modify(|d| *d = (*d).min(t))
                .or_insert(t);
        };
        if status == Status::Committed {
            min_in(&mut canon_deaths);
        }
        min_in(&mut all_deaths);
    };
    for (&id, &r) in live {
        let frame = r.frame_id.as_deref();
        let mut check = |field: &str, target: &str, expected: &[&str]| {
            graph.reference(report, id, field, target, expected, false)
        };
        if let Some(parent) = frame {
            check("frame_id", parent, &["Event"]);
            frames.add(parent, id);
        }
        match &r.body {
            Body::Place(Place {
                parent_place_id: Some(parent),
                ..
            }) => {
                check("parent_place_id", parent, &["Place"]);
                places.entry(frame).or_default().add(parent, id);
                inside.0.entry(id).or_default().push(parent);
            }
            Body::Want(w) => {
                check("owner", &w.owner, &["Char", "Group"]);
                if let Some(beneficiary) = &w.for_who {
                    check("for", beneficiary, &["Char", "Group"]);
                }
                if let Some(prev) = &w.from {
                    check("from", prev, &["Want"]);
                    wants.add(prev, id);
                }
            }
            Body::Parallel(p) => {
                let mut self_side = false;
                for piece in p.pieces() {
                    if piece == id {
                        self_side = true;
                    } else {
                        check("sides", piece, &[]);
                    }
                }
                for (field, target) in p.refs() {
                    let expected = if field == "in" {
                        &["Parallel"][..]
                    } else {
                        &[]
                    };
                    check(field, target, expected);
                }
                if self_side {
                    report.emit(
                        RECORD_INVALID,
                        id,
                        "sides",
                        &[],
                        "A parallel cannot list itself as a side",
                        format!("Remove {id} from sides on {id}"),
                    );
                }
                if let Some(parent) = &p.parent {
                    parallels_dag.add(parent, id);
                    if let Some(Body::Parallel(pp)) = live.get(parent.as_str()).map(|r| &r.body) {
                        if pp.sides.distinct_pieces().len() < 2 {
                            report.emit(
                                RECORD_INVALID,
                                id,
                                "in",
                                &[parent],
                                "A parent parallel needs at least two distinct sides",
                                format!("Point 'in' on {id} at a parallel with two or more distinct sides"),
                            );
                        } else if let Some(map) = p.sides.by_side() {
                            for side in map.keys() {
                                if !pp.pieces().any(|valid| valid == side) {
                                    report.emit(
                                        RECORD_INVALID,
                                        id,
                                        "sides",
                                        &[parent],
                                        format!("Side key {side} is not a side of {parent}"),
                                        format!(
                                            "Use only sides of {parent} as keys in sides on {id}"
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            Body::Expectation(x) => {
                check("target", &x.target, NODE_KINDS);
                for cause in &x.because_of {
                    check("because_of", cause, &[]);
                }
                if x.text.as_deref().is_some_and(|t| t.trim().is_empty()) {
                    report.emit(
                        RECORD_INVALID,
                        id,
                        "text",
                        &[&x.target],
                        "Expectation text cannot be blank",
                        format!("Write what the reader expects in text on {id}, or omit text when target is a Fact, Event or Want"),
                    );
                } else if x.text.is_none()
                    && live.get(x.target.as_str()).is_some_and(|t| {
                        !matches!(t.body, Body::Fact(_) | Body::Event(_) | Body::Want(_))
                    })
                {
                    report.emit(
                        RECORD_INVALID,
                        id,
                        "text",
                        &[&x.target],
                        "Expectation needs text unless its target is a Fact, Event or Want",
                        format!(
                            "Add text to {id} saying what the reader expects about {}",
                            x.target
                        ),
                    );
                }
            }
            Body::Thread(Thread {
                setup_event_id,
                payoff_event_id,
                parent_id,
                stakes,
                closed_by,
                status,
                target_payoff_page,
                ..
            }) => {
                for (field, target) in [
                    ("setup_event_id", setup_event_id),
                    ("payoff_event_id", payoff_event_id),
                ] {
                    if let Some(t) = target {
                        check(field, t, &["Event"]);
                    }
                }
                if let Some(p) = parent_id {
                    check("parent_id", p, &["Thread"]);
                    parents.add(p, id);
                }
                if let Some(s) = stakes {
                    for t in &s.at_risk {
                        check("stakes.at_risk", t, &[]);
                    }
                    for t in &s.for_char {
                        check("stakes.for_char", t, &["Char"]);
                    }
                }
                let mut gone = Vec::new();
                for t in closed_by {
                    if graph.history.contains_key(t.as_str()) {
                        gone.push(t.as_str())
                    } else {
                        check("closed_by", t, &[]);
                    }
                }
                let setup = setup_event_id.as_deref().and_then(|t| live.get(t));
                if let (Some(target), Some((setup, page))) = (
                    *target_payoff_page,
                    setup.and_then(|s| Some((s.id.as_str(), s.event_page()?))),
                ) {
                    if page >= target {
                        report.emit(
                            PAYOFF_TARGET_EARLY,
                            id,
                            "target_payoff_page",
                            &[setup],
                            "Setup must precede the planned payoff",
                            format!("Set target_payoff_page on {id} later than page {page}, where {setup} plants it"),
                        );
                    }
                }
                if !gone.is_empty()
                    && matches!(status, ThreadStatus::Blocked | ThreadStatus::Refuted)
                {
                    report.emit(
                        REOPENABLE,
                        id,
                        "closed_by",
                        &gone,
                        "Thread was closed by lost canon",
                        format!(
                            "Set status on {id} to open, or replace {} in closed_by",
                            gone.join(", ")
                        ),
                    );
                }
            }
            Body::Play(p) => {
                check("scheme", &p.scheme, &["Scheme"]);
                check(
                    "what",
                    &p.what,
                    &["Part", "Event", "Char", "Group", "Fact", "Object"],
                );
                if let Some(storyline) = &p.storyline {
                    check("in", storyline, &["Thread", "Part"]);
                }
                if let Some(step) = live
                    .get(p.what.as_str())
                    .and_then(|player| match player.body {
                        Body::Part(_) | Body::Event(_) => Some(true),
                        Body::Char(_) | Body::Group(_) | Body::Fact(_) | Body::Object(_) => {
                            Some(false)
                        }
                        _ => None,
                    })
                {
                    if matches!(
                        live.get(p.scheme.as_str()).map(|r| &r.body),
                        Some(Body::Scheme(_))
                    ) && !names.contains(&(p.scheme.as_str(), p.name.as_str(), step))
                    {
                        let kind = if step { "step" } else { "role" };
                        report.emit(
                            REF_MISSING,
                            id,
                            "name",
                            &[&p.scheme, &p.what],
                            format!("{} has no {kind} named {}", p.scheme, p.name),
                            format!("Choose a {kind} from {} for {id}", p.scheme),
                        );
                    }
                    if !step && p.reversed {
                        report.emit(
                            RECORD_INVALID,
                            id,
                            "reversed",
                            &[&p.what],
                            "Only a step can be reversed",
                            format!("Remove reversed from {id} or name a Part or Event"),
                        );
                    }
                }
            }
            Body::Part(Part {
                parent_id,
                voice,
                seen_by,
                dominant,
                ..
            }) => {
                if let Some(p) = parent_id {
                    check("parent_id", p, &["Part"]);
                    parts.add(p, id);
                }
                if let Some(v) = voice {
                    check("voice", v, &["Voice", "Char"]);
                }
                if let Some(c) = seen_by {
                    check("seen_by", c, &["Char"]);
                }
                if let Some(d) = dominant {
                    check("dominant", d, &[]);
                }
            }
            Body::Voice(Voice { char_id, to, .. }) => {
                if let Some(c) = char_id {
                    check("char_id", c, &["Char"]);
                }
                if let Some(t) = to {
                    check("to", t, &["Char", "Group"]);
                }
            }
            Body::Image(Image {
                parent_id: Some(p), ..
            }) => {
                check("parent_id", p, &["Image"]);
                images.add(p, id);
            }
            Body::Problem(Problem {
                on,
                because_of,
                status,
                ..
            }) => {
                for (field, ids) in [("on", on), ("because_of", because_of)] {
                    for t in ids {
                        if *status == ProblemStatus::Fixed && graph.history.contains_key(t.as_str())
                        {
                            continue;
                        }
                        check(field, t, &[]);
                    }
                }
            }
            Body::Group(Group {
                leader_id,
                home_place_id,
                ..
            }) => {
                if let Some(t) = leader_id {
                    check("leader_id", t, &["Char"]);
                }
                if let Some(t) = home_place_id {
                    check("home_place_id", t, &["Place"]);
                }
            }
            Body::Constraint(Constraint {
                enforced_by: Some(t),
                ..
            }) => check("enforced_by", t, &["Char", "Group"]),
            Body::Char(Char {
                lifecycle: Lifecycle::Dead,
                ..
            }) => {
                if let Some(t) = r.valid_from_story {
                    death(id, frame, t, r.canon_status);
                }
            }
            Body::Event(Event {
                teller,
                actors,
                participants,
                observers,
                kills,
                posthumous_actors,
                mentions,
                location_id,
                t_story,
                ..
            }) => {
                if let Some(teller) = teller {
                    check("teller", teller, &["Char", "Voice"]);
                }
                for (field, chars) in [
                    ("actors", actors),
                    ("participants", participants),
                    ("observers", observers),
                    ("kills", kills),
                    ("posthumous_actors", posthumous_actors),
                ] {
                    for c in chars {
                        check(field, c, &["Char"]);
                    }
                }
                for m in mentions {
                    check("mentions", m, NODE_KINDS);
                }
                if let Some(loc) = location_id {
                    check("location_id", loc, &["Place"]);
                }
                if let Some(t) = *t_story {
                    for c in kills {
                        death(c, frame, t, r.canon_status);
                    }
                    for c in actors {
                        if !posthumous_actors.contains(c) {
                            acting.push((id, c.as_str(), "actors", frame, t));
                        }
                    }
                    if let Some(t_id) = teller {
                        if !posthumous_actors.contains(t_id)
                            && matches!(
                                live.get(t_id.as_str()).map(|r| &r.body),
                                Some(Body::Char(_))
                            )
                        {
                            acting.push((id, t_id.as_str(), "teller", frame, t));
                        }
                    }
                }
            }
            Body::Delivery(d) => {
                check("recipient_id", &d.recipient_id, &["Char"]);
                if let Some(t) = &d.event_id {
                    graph.reference(report, id, "event_id", t, &["Event"], true);
                }
                if let Some(t) = &d.fact_id {
                    graph.reference(report, id, "fact_id", t, &["Fact", "Constraint"], true);
                }
            }
            Body::Belief(b) => {
                check("holder", &b.holder, &["Char"]);
                let remembered =
                    matches!(b.acquisition, Acquisition::Observed | Acquisition::Initial);
                graph.reference(report, id, "target", &b.target, &[], remembered);
                for (field, target, kinds) in [
                    ("source_event", &b.source_event, &["Event"][..]),
                    ("delivery_id", &b.delivery_id, &["Delivery", "Saying"][..]),
                ] {
                    if let Some(t) = target {
                        graph.reference(report, id, field, t, kinds, remembered);
                    }
                }
            }
            Body::Reader(Reader { target, .. }) => {
                graph.reference(report, id, "target", target, &[], true);
            }
            Body::Saying(s) => {
                check("speaker", &s.speaker, &["Voice", "Char"]);
                for c in &s.to {
                    check("to", c, &["Char"]);
                }
                if let Some(a) = &s.liken_as {
                    check("as", a, NODE_KINDS);
                }
                if let Some(cb) = &s.colored_by {
                    check("colored_by", cb, &["Voice", "Char"]);
                }
                if let Some(t) = &s.target {
                    let kinds = if t.starts_with('^') {
                        &["Edge"][..]
                    } else {
                        NODE_KINDS
                    };
                    graph.reference(report, id, "target", t, kinds, true);
                }
                if let Some(ev) = &s.event_id {
                    graph.reference(report, id, "event_id", ev, &["Event"], true);
                }
            }
            Body::Signal(Signal {
                target: Some(t), ..
            }) => {
                check("target", t, &[]);
            }
            Body::Edge(e) => {
                let (a, b) = (e.src.as_str(), e.dst.first());
                let (from, to) = endpoints(e.rel);
                check("src", a, from);
                let exempt = e.flag("anachrony");
                if exempt {
                    let witnesses: Vec<_> = std::iter::once(a).chain(e.dst.iter()).collect();
                    report.emit(
                        ANACHRONY_CONFIRMED,
                        id,
                        "props.anachrony",
                        &witnesses,
                        "Author-confirmed anachrony",
                        format!(
                            "Remove props.anachrony from {id} if {a} and {} should follow story order",
                            e.dst.join(" + ")
                        ),
                    );
                }
                if let Some(w) = e.waiver() {
                    graph.reference(report, id, "props.waiver_ref", w, WAIVERS, false);
                }
                if e.rel == Implies && b.starts_with('^') {
                    if graph.history.get(b) == Some(&Historical::Superseded) {
                        report.emit(
                            STALE_WARRANT,
                            id,
                            "dst",
                            &[b],
                            "Warrant targets a superseded edge",
                            format!("Point dst on {id} at the edge that superseded {b}"),
                        );
                    } else if let Some(target) = live.get(b) {
                        if matches!(&target.body,Body::Edge(edge) if matches!(edge.rel,Implies|Refutes))
                        {
                            warrants.add(b, id);
                        } else {
                            report
                                .emit(
                                    REF_WRONG_KIND,
                                    id,
                                    "dst",
                                    &[b],
                                    "Warrant target must be an implies or refutes edge",
                                    format!("Point dst on {id} at an implies or refutes edge instead of {b}"),
                                )
                                .kinds(target.kind(), &["Edge"]);
                        }
                    } else {
                        graph.reference(report, id, "dst", b, to, false);
                    }
                    continue;
                }
                for dst in e.dst.iter() {
                    graph.reference(report, id, "dst", dst, to, e.rel == DependsOn);
                }
                if e.rel == DependsOn {
                    continue;
                }
                if e.rel == CausedBy {
                    if !exempt {
                        for dst in e.dst.iter() {
                            if live.contains_key(a) && live.contains_key(dst) {
                                causal.add(dst, a);
                            }
                        }
                    }
                    continue;
                }
                let perception = perceptions.entry(frame).or_default();
                perception.spatial(r, e);
                let (Some(src), Some(dst)) = (live.get(a), live.get(b)) else {
                    continue;
                };
                match e.rel {
                    Enables if !exempt => causal.add(a, b),
                    Contains => {
                        places.entry(frame).or_default().add(a, b);
                        inside.0.entry(b).or_default().push(a);
                    }
                    Foreshadows | PayoffFor
                        if matches!(src.body, Body::Event(_))
                            && matches!(dst.body, Body::Thread(_)) =>
                    {
                        let field = if e.rel == Foreshadows {
                            "setup_event_id"
                        } else {
                            "payoff_event_id"
                        };
                        report.emit(
                            REF_WRONG_KIND,
                            id,
                            "dst",
                            &[a, b],
                            "Record the setup or answer on the Thread itself",
                            format!("Remove {id} and set {field} on {b} to {a}"),
                        );
                    }
                    Foreshadows | PayoffFor if !exempt => {
                        let (setup, payoff) = if e.rel == Foreshadows {
                            (src, dst)
                        } else {
                            (dst, src)
                        };
                        if let (Some(s), Some(p)) = (setup.event_page(), payoff.event_page()) {
                            if s >= p {
                                report.emit(
                                    SETUP_AFTER_PAYOFF,
                                    id,
                                    "dst",
                                    &[a, b],
                                    "Setup must precede payoff",
                                    format!(
                                        "Set t_page on {} earlier than page {p}, where {} pays it off",
                                        setup.id, payoff.id
                                    ),
                                );
                            }
                        }
                    }
                    About
                        if matches!(src.body, Body::Fact(_) | Body::Constraint(_))
                            && matches!(dst.body, Body::Event(_)) =>
                    {
                        perception.about_event.insert((a, b));
                    }
                    Refutes => {
                        if let (Body::Fact(left), Body::Fact(right)) = (&src.body, &dst.body) {
                            if r.canon_status == Status::Committed
                                && src.canon_status == Status::Committed
                                && dst.canon_status == Status::Committed
                                && left.is_canon()
                                && right.is_canon()
                                && overlaps(src.span(), dst.span())
                                && src.frame_id == dst.frame_id
                            {
                                report.emit(
                                    UNRESOLVED_REFUTATION,
                                    id,
                                    "rel",
                                    &[a, b],
                                    "Live committed canon facts refute each other",
                                    format!(
                                        "Supersede or demote {a} or {b}, separate their valid_from_story/valid_until_story spans, or mark one as a claim or alibi"
                                    ),
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    causal.check(CAUSAL_CYCLE, "rel", live, report);
    frames.check(FRAME_CYCLE, "frame_id", live, report);
    parents.check(THREAD_CYCLE, "parent_id", live, report);
    parts.check(PART_CYCLE, "parent_id", live, report);
    images.check(IMAGE_CYCLE, "parent_id", live, report);
    wants.check(WANT_CYCLE, "from", live, report);
    parallels_dag.check(PARALLEL_CYCLE, "in", live, report);
    let outline = live.iter().filter_map(|(&id, r)| match &r.body {
        Body::Part(p) => Some((id, p)),
        _ => None,
    });
    let layout = Layout::new(outline);
    for (id, other) in &layout.clashes {
        report.emit(
            PART_PAGES,
            id,
            "from_page",
            &[other],
            "Its start disagrees with another Part's pages, so it cannot be counted",
            format!(
                "Start {id} on a page of its own, inside the Part around it and apart from {other}"
            ),
        );
    }
    check_part_perspective(live, &layout, report);
    check_voice_knowledge(live, report);
    warrants.check(WARRANT_CYCLE, "dst", live, report);
    if pack == Pack::Fiction {
        for dag in places.into_values() {
            dag.check(PLACE_CYCLE, "parent_place_id", live, report);
        }
        fiction(live, &canon_deaths, report);
        check_moves(live, &moves, &inside, report);
        for (e, c, field, frame, t) in acting {
            if all_deaths.get(&(c, frame)).is_some_and(|&d| t > d) {
                report.emit(
                    DEAD_ACTOR,
                    e,
                    field,
                    &[c],
                    "Actor acts after death",
                    format!(
                        "Move {c} from {field} to mentions on {e}, or add {c} to posthumous_actors"
                    ),
                );
            }
        }
        for (&id, &r) in live {
            let Body::Belief(b) = &r.body else { continue };
            let target = records.get(&b.target);
            let secret = target.is_some_and(Record::secret_fact_or_rule);
            let event = target.is_some_and(|t| matches!(t.body, Body::Event(_)));
            if b.modality == Modality::Lens
                || !(b.acquisition == Acquisition::Observed
                    || (secret && b.epistemic_state == Epistemic::KnowsTrue))
                || perceptions
                    .entry(r.frame_id.as_deref())
                    .or_default()
                    .authorized(live, r, b, secret, event, &moves)
            {
                continue;
            }
            let (holder, target_id) = (&b.holder, &b.target);
            let (code, message, advice) = if b.epistemic_state == Epistemic::KnowsTrue
                && live
                    .get(target_id.as_str())
                    .is_some_and(|r| r.secret_fact_or_rule())
            {
                (
                    LEAK_SECRET,
                    "Secret fact or rule requires an initial_fact Delivery (fact_id), a hearable Saying with non-empty words, or direct observation of an event it is about",
                    format!("Record a Saying about {target_id} with words that {holder} can hear (or an initial_fact delivery to {holder}), and set delivery_id on {id}; or for direct observation (including visual_action) remove delivery_id, set acquisition='observed', and cite a source_event where {holder} is present and {target_id} is about it"),
                )
            } else {
                (
                    LEAK_UNOBSERVED,
                    "Observation lacks authorized delivery, saying or perception",
                    format!("Set delivery_id on {id} to a delivery or saying that tells {holder} about {target_id}, or place {holder} where source_event can be seen"),
                )
            };
            report.emit(
                code,
                id,
                "delivery_id",
                &[holder, target_id],
                message,
                advice,
            );
        }
        hidden_secrets(live, report);
    }
    if seeds.is_empty() && graph.history.is_empty() {
        return;
    }
    let dependents = refactor::dependency_links(
        live.values().copied(),
        |id| live.get(id).copied(),
        |id| graph.history.contains_key(id),
        true,
    );
    // The bool marks a change that started in scaffolding, which only warns built (committed, non-scaffolding) records.
    let mut reached: HashSet<(&str, bool)> = HashSet::new();
    let mut causes: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    let mut queue: Vec<(&str, bool)> = seeds
        .iter()
        .map(String::as_str)
        .chain(graph.history.keys().copied())
        .map(|id| (id, records.get(id).is_some_and(|r| r.scaffolding)))
        .collect();
    let changed: HashSet<_> = seeds.iter().map(String::as_str).collect();
    while let Some((x, scaffolding)) = queue.pop() {
        for &(y, edge) in dependents.get(x).into_iter().flatten() {
            // An edited reason directly affects the conclusion. From a premise,
            // the direct link already names that conclusion and its witness.
            if (edge.is_some() || changed.contains(y)) && !changed.contains(x) {
                continue;
            }
            causes.entry(y).or_default().insert(x);
            if reached.insert((y, scaffolding)) {
                queue.push((y, scaffolding));
            }
        }
    }
    for (&id, &r) in live {
        // A bare link has no wording to revise. Its conclusion gets the warning.
        if matches!(&r.body, Body::Edge(e) if e.props.is_empty()) {
            continue;
        }
        let built = r.canon_status == Status::Committed && !r.scaffolding;
        if !(reached.contains(&(id, false)) || (built && reached.contains(&(id, true)))) {
            continue;
        }
        let witnesses: Vec<_> = causes[id].iter().copied().collect();
        let cause = witnesses.join(", ");
        let (code, message, advice) = if let Body::Belief(b) = &r.body {
            (
                STALE_BELIEF,
                "REMEMBERED_SUPERSEDED_FACT: check belief",
                format!(
                    "Revise {id} if {} no longer believes it now that {cause} changed",
                    b.holder
                ),
            )
        } else {
            (
                STALE_DEPENDENT,
                "STALE_WORLD_DEPENDENCY: check dependent",
                format!("Revise {id} if it no longer holds now that {cause} changed"),
            )
        };
        report.emit(code, id, "target", &witnesses, message, advice);
    }
}

/// A Part's `seen_by` character (own or inherited) is absent from an event shown on its pages.
fn check_part_perspective(live: &HashMap<&str, &Record>, layout: &Layout<'_>, report: &mut Report) {
    let remote: HashSet<_> = live
        .values()
        .filter_map(|r| match &r.body {
            Body::Delivery(d) if d.channel == Channel::VisualAction && r.frame_id.is_none() => {
                Some((d.event_id.as_deref()?, d.recipient_id.as_str()))
            }
            _ => None,
        })
        .collect();
    for (&ev_id, &r) in live {
        let Body::Event(ev) = &r.body else { continue };
        if r.frame_id.is_some() {
            continue;
        }
        let Some(page) = ev.t_page else { continue };
        if let Some(part_id) = layout.innermost_at(page) {
            let Some((seen_by, owner)) = layout.effective_seen_by(part_id) else {
                continue;
            };
            if ev.present_chars().any(|c| c == seen_by) || remote.contains(&(ev_id, seen_by)) {
                continue;
            }
            let mut witnesses = vec![part_id, seen_by];
            if owner != part_id {
                witnesses.push(owner);
            }
            report.emit(
                PART_SEEN_BY_ABSENT,
                ev_id,
                "actors",
                &witnesses,
                format!("Part {part_id} is seen_by {seen_by}, who is not present in {ev_id}"),
                format!(
                    "List {seen_by} on {ev_id} if present, give them a visual_action delivery if watching remotely, or change seen_by on {owner}"
                ),
            );
        }
    }
}

/// A Voice with `knows: own` speaks about something its character is recorded as unaware of,
/// a secret/concealed record with no knowledge recorded, or an event its character neither attended
/// nor holds a belief about — using the same speaker-holding judgment as `slice voice`.
fn check_voice_knowledge(live: &HashMap<&str, &Record>, report: &mut Report) {
    use crate::knowledge::{HoldingKind, TellingIndex};
    let index = TellingIndex::new(live.values().copied());

    for (&id, &r) in live {
        let Body::Saying(s) = &r.body else { continue };
        let Some(Body::Voice(v)) = live.get(s.speaker.as_str()).map(|vr| &vr.body) else {
            continue;
        };
        if v.effective_knows() != VoiceKnows::Own || s.how == Some(SayingHow::Hides) {
            continue;
        }
        for (field, target_id) in [
            ("target", s.target.as_deref()),
            ("as", s.liken_as.as_deref()),
        ] {
            let Some(target_id) = target_id else { continue };
            let Some(&target_rec) = live.get(target_id) else {
                continue;
            };
            let is_secret = target_rec.visibility() == Some(Visibility::Secret)
                || matches!(&target_rec.body, Body::Object(o) if o.concealed);
            let absent = matches!(&target_rec.body, Body::Event(_))
                && !v.char_id.as_deref().is_some_and(|who| {
                    let (mut rec, mut seen) = (target_rec, HashSet::new());
                    while let Some(parent) = rec.frame_id.as_deref() {
                        if !seen.insert(rec.id.as_str()) {
                            return false;
                        }
                        let Some(&next) = live.get(parent) else {
                            return false;
                        };
                        rec = next;
                    }
                    matches!(&rec.body, Body::Event(ev) if ev.witnesses_char(who))
                });
            let holding = index.speaker_holding(r, &s.speaker, target_id);
            let reason = match holding.kind {
                HoldingKind::Unaware => "is unaware of it",
                HoldingKind::NotRecorded if is_secret => "has no recorded belief about this secret",
                HoldingKind::NotRecorded if absent => {
                    "neither witnessed it nor has a recorded belief about it"
                }
                _ => continue,
            };
            let mut witnesses = vec![s.speaker.as_str(), target_id];
            witnesses.extend(v.char_id.as_deref());
            witnesses.extend(holding.rests_on);
            witnesses.extend(holding.later_belief);
            witnesses.extend(s.event_id.as_deref());
            let later = holding
                .later_belief
                .map_or(String::new(), |b| format!(" (later belief in {b})"));
            report.emit(
                VOICE_OUT_OF_KNOWLEDGE,
                id, field, &witnesses,
                format!("Voice {} (knows=own) speaks of {target_id}, but its character {reason}{later}", s.speaker),
                format!("Record how the character learns {target_id}, set knows='everything' on {}, or remove {id}", s.speaker),
            );
        }
    }
}

/// Beliefs their holder's own view leaves out, because it would have to show them the secret.
fn hidden_secrets(live: &HashMap<&str, &Record>, report: &mut Report) {
    let mut knows = HashSet::new();
    let mut guesses = Vec::new();
    for (&id, r) in live {
        let Body::Belief(b) = &r.body else { continue };
        let pair = (b.holder.as_str(), b.target.as_str());
        match b.epistemic_state {
            Epistemic::KnowsTrue if b.modality == Modality::Factual => {
                knows.insert(pair);
            }
            Epistemic::Suspects
            | Epistemic::Uncertain
            | Epistemic::BelievesFalse
            | Epistemic::Misremembers
                if live.get(pair.1).is_some_and(|t| t.secret_fact_or_rule()) =>
            {
                guesses.push((id, pair));
            }
            _ => {}
        }
    }
    for (id, pair) in guesses {
        if !knows.contains(&pair) {
            let (holder, target) = pair;
            report.emit(
                BELIEF_ON_HIDDEN_SECRET,
                id,
                "target",
                &[holder, target],
                format!("{holder} never sees this belief, because {target} is secret and they do not know it"),
                format!("Record what {holder} thinks as a separate Fact with visibility 'local', in their own words, and point target on {id} at it instead of {target}"),
            );
        }
    }
}

type Frame<'a> = Option<&'a str>;

/// What a later rule needs to know about the committed graph as a whole.
#[derive(Default)]
struct Canon<'a> {
    bound: HashSet<(&'a str, &'a str)>,
    /// The `bound_by` edge that exempts each pair, and whether the author stated it.
    exempt: HashMap<(&'a str, &'a str), (bool, &'a str)>,
    tagged: HashMap<&'a str, Vec<&'a str>>,
    /// The first page on which the reader is openly told of each record.
    shown: HashMap<&'a str, i64>,
    about: Vec<(&'a str, &'a str)>,
    /// When a diegetic Event last involved each record, by frame.
    involved: HashMap<(&'a str, Frame<'a>), Vec<(i64, &'a str)>>,
}

impl<'a> Canon<'a> {
    /// Whether `src` is excused from `rule`. Only the author can excuse anything from a contract.
    fn exempts(&self, src: &str, rule: &str, contract: bool) -> bool {
        self.exempt
            .get(&(src, rule))
            .is_some_and(|&(authored, _)| authored || !contract)
    }

    /// Advice for a contract breach, naming the exemption that failed to excuse it if there is one.
    fn contract_advice(&self, src: &str, rule: &str, advice: String) -> String {
        match self.exempt.get(&(src, rule)) {
            Some((false, id)) => format!(
                "{advice}; {id} exempts {src} from {rule} only once the author restates it as author_stated"
            ),
            _ => advice,
        }
    }

    fn new(canon: &[&'a Record]) -> Self {
        let mut c = Self::default();
        for &r in canon {
            let tags = match &r.body {
                Body::Edge(e) => {
                    let pair = (e.src.as_str(), e.dst.first());
                    match e.rel {
                        Rel::BoundBy if e.flag("exempt") => {
                            let new = (r.provenance == Provenance::AuthorStated, r.id.as_str());
                            let kept = c.exempt.entry(pair).or_insert(new);
                            *kept = (*kept).max(new);
                        }
                        Rel::BoundBy => {
                            c.bound.insert(pair);
                        }
                        Rel::About => c.about.push(pair),
                        _ => {}
                    }
                    continue;
                }
                Body::Reader(Reader {
                    target,
                    revealed_at_page: Some(page),
                    exposure,
                    ..
                }) if *exposure != Exposure::Withheld => {
                    let first = c.shown.entry(target).or_insert(*page);
                    *first = (*first).min(*page);
                    continue;
                }
                Body::Fact(Fact {
                    truth_mode: Truth::UnknowableByDesign,
                    ..
                })
                | Body::Thread(Thread {
                    truth_mode: Truth::UnknowableByDesign,
                    ..
                })
                | Body::Constraint(_) => continue,
                _ if !r.is_story() => continue,
                _ => r.tags(),
            };
            for tag in tags {
                c.tagged.entry(tag).or_default().push(&r.id);
            }
            if let Body::Event(e) = &r.body {
                if let Some(t) = e.t_story {
                    let refs = e.present_chars().chain(e.location_id.as_deref());
                    for x in refs {
                        c.involved
                            .entry((x, r.frame_id.as_deref()))
                            .or_default()
                            .push((t, &r.id));
                    }
                }
            }
        }
        c
    }

    /// An evolving fact that a later scene relies on past its shelf life.
    fn decayed(&self, live: &HashMap<&str, &Record>, report: &mut Report) {
        for &(id, target) in &self.about {
            let Some(fact) = live.get(id).filter(|r| r.canon_status == Status::Committed) else {
                continue;
            };
            let (
                Body::Fact(Fact {
                    mutability: Mutability::Evolving,
                    decay_after_story: Some(decay),
                    ..
                }),
                (Some(from), None),
            ) = (&fact.body, fact.span())
            else {
                continue;
            };
            let limit = from.saturating_add_unsigned(*decay);
            let uses = self.involved.get(&(target, fact.frame_id.as_deref()));
            if let Some((t, event)) = uses.into_iter().flatten().filter(|(t, _)| *t > limit).min() {
                report.emit(
                    FACT_DECAYED,
                    id,
                    "valid_until_story",
                    &[target, event],
                    format!("Fact was good until {limit} but {target} appears again at {t}"),
                    format!("Set valid_until_story on {id}, or supersede it with what is true of {target} by {event}"),
                );
            }
        }
    }
}

fn fiction(
    live: &HashMap<&str, &Record>,
    deaths: &HashMap<(&str, Option<&str>), i64>,
    report: &mut Report,
) {
    use Rel::*;
    let mut claims = Vec::new();
    let committed = |r: &&Record| r.canon_status == Status::Committed;
    let canon: Vec<_> = live.values().copied().filter(committed).collect();
    let index = Canon::new(&canon);
    index.decayed(live, report);
    for r in canon {
        let id = r.id.as_str();
        match &r.body {
            Body::Constraint(Constraint {
                rigor: Rigor::Hard,
                forbids_tags,
                layer,
                ..
            }) if *layer != Layer::Style => {
                let contract = *layer == Layer::Contract;
                for &carrier in forbids_tags
                    .iter()
                    .filter_map(|tag| index.tagged.get(tag.as_str()))
                    .flatten()
                {
                    if !index.exempts(carrier, id, contract)
                        && (contract || index.bound.contains(&(carrier, id)))
                    {
                        report.emit(
                            FORBIDDEN_TAG,
                            carrier,
                            "tags",
                            &[id],
                            "Node carries a forbidden tag",
                            index.contract_advice(
                                carrier,
                                id,
                                format!(
                                    "Remove from {carrier} the tags that forbids_tags on {id} lists"
                                ),
                            ),
                        );
                    }
                }
            }
            Body::Group(Group {
                leader_id: Some(leader),
                dissolved: false,
                ..
            }) => {
                if deaths
                    .get(&(leader, r.frame_id.as_deref()))
                    .is_some_and(|&t| {
                        r.valid_until_story
                            .is_none_or(|until| until > t.saturating_add(1))
                    })
                {
                    report.emit(
                        LEADER_DEAD,
                        id,
                        "leader_id",
                        &[leader],
                        "Group outlives its leader",
                        format!("Set leader_id on {id} to someone other than {leader}, or end it with valid_until_story"),
                    );
                }
            }
            Body::Edge(e) => {
                let (a, b) = (e.src.as_str(), e.dst.first());
                let (Some(src), Some(dst)) = (
                    live.get(a).filter(|r| committed(r)),
                    live.get(b).filter(|r| committed(r)),
                ) else {
                    continue;
                };
                let time = r.span();
                if e.rel == Violates {
                    breach(live, &index, r, e, src, dst, report);
                }
                if e.rel == Controls && e.flag("exclusive") {
                    claims.push((b, r.frame_id.as_deref(), id, a, time));
                }
                let group = match e.rel {
                    Controls => src,
                    MemberOf => dst,
                    _ => continue,
                };
                if matches!(
                    group.body,
                    Body::Group(Group {
                        dissolved: true,
                        ..
                    })
                ) && group.frame_id == r.frame_id
                    && overlaps(time, group.span())
                {
                    report.emit(
                        GROUP_DISSOLVED,
                        id,
                        if e.rel == Controls { "src" } else { "dst" },
                        &[&group.id],
                        "Relation overlaps group dissolution",
                        format!(
                            "Set valid_until_story on {id} to before {} dissolves",
                            group.id
                        ),
                    );
                }
            }
            _ => {}
        }
    }
    conflicts(claims, report);
}

/// F1 and F4 for one committed `violates` edge on a hard constraint.
fn breach(
    live: &HashMap<&str, &Record>,
    index: &Canon,
    edge: &Record,
    e: &Edge,
    src: &Record,
    dst: &Record,
    report: &mut Report,
) {
    let Body::Constraint(Constraint {
        rigor: Rigor::Hard,
        layer,
        cost_or_consequence,
        ..
    }) = &dst.body
    else {
        return;
    };
    let contract = match layer {
        Layer::Contract => true,
        Layer::Diegetic => false,
        Layer::Norm | Layer::Style => return,
    };
    let (rule, id) = (dst.id.as_str(), edge.id.as_str());
    if index.exempts(&src.id, rule, contract) {
        return;
    }
    let waiver = e
        .waiver()
        .and_then(|w| live.get(w))
        .filter(|w| w.canon_status == Status::Committed && WAIVERS.contains(&w.kind()));
    // Citing some authored record is not the author's consent: the edge that cites it
    // must be authored as well.
    let authored = waiver.is_some_and(|w| {
        w.provenance == Provenance::AuthorStated && edge.provenance == Provenance::AuthorStated
    });
    let mut f1 = |code, message, advice| {
        report.emit(code, &src.id, "violates", &[rule, id], message, advice);
    };
    match waiver {
        None if contract => {
            return f1(
                CONTRACT_BREACH,
                "Hard contract violation: remove violation or document an exemption",
                index.contract_advice(
                    &src.id,
                    rule,
                    format!("Remove {id}, or have the author set props.waiver_ref on it to an author_stated exception to {rule}"),
                ),
            );
        }
        Some(w) if contract && !authored => {
            return f1(
                WAIVER_UNAUTHORED,
                "Hard contract violation: only the author can waive a contract",
                format!(
                    "Remove {id}, or have the author restate both {id} and {} as author_stated",
                    w.id
                ),
            );
        }
        _ => {}
    }
    if !cost_or_consequence.is_empty() && !e.flag("cost_paid") {
        f1(
            COST_UNPAID,
            "Hard constraint violation: record cost_paid=true when paid",
            format!("Set props.cost_paid to true on {id} once the story shows the cost of breaking {rule}"),
        );
    }
    let (Some(w), Some(page)) = (waiver, src.event_page()) else {
        return;
    };
    if index.shown.get(w.id.as_str()).is_none_or(|&p| p >= page) {
        let d = report.emit(
            WAIVER_UNFORESHADOWED,
            id,
            "props.waiver_ref",
            &[&src.id, rule, &w.id],
            "The reader has not been shown this exception before it is used",
            format!(
                "Assert reader knowledge of {} revealed before page {page}, where {} uses it",
                w.id, src.id
            ),
        );
        if contract {
            d.severity = "error".into();
        }
    }
}
