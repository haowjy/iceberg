use super::*;
use ascent::ascent;
use schema::*;
use std::{cmp::Reverse, collections::BinaryHeap};
type Interval = (Option<i64>, Option<i64>);

type Scope<'a> = (&'a str, Option<&'a str>);
type Claim<'a> = (&'a str, bool, Scope<'a>, &'a str, &'a str, Interval);

fn conflicts(mut claims: Vec<Claim<'_>>, report: &mut Report) {
    claims
        .sort_unstable_by_key(|&(x, custody, scope, _, _, (start, _))| (x, custody, scope, start));
    for group in claims.chunk_by(|a, b| (a.0, a.1, a.2) == (b.0, b.1, b.2)) {
        let mut ends = BinaryHeap::new();
        let mut open: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
        for &(x, custody, _, id, owner, (start, end)) in group {
            if matches!((start,end),(Some(a),Some(b)) if a>=b) {
                continue;
            }
            while let Some(&Reverse((until, other, old))) = ends.peek() {
                if start.is_none_or(|t| t < until) {
                    break;
                }
                ends.pop();
                let ids = open.get_mut(other).unwrap();
                ids.remove(old);
                if ids.is_empty() {
                    open.remove(other);
                }
            }
            for (&other, ids) in &open {
                if owner == other {
                    continue;
                }
                for prior in ids {
                    if custody {
                        report.emit(R8, x, "holds", &[prior, id], "Overlapping custody");
                    } else {
                        report.emit(R4, x, "located_at", &[prior, id], "Overlapping locations");
                    }
                }
            }
            open.entry(owner).or_default().insert(id);
            if let Some(t) = end {
                ends.push(Reverse((t, owner, id)));
            }
        }
    }
}

fn current((a, b): Interval, time: Option<i64>) -> bool {
    time.is_none_or(|t| a.is_none_or(|start| start <= t) && b.is_none_or(|end| t < end))
}

#[derive(Default)]
struct Vertex<'a> {
    children: Vec<&'a str>,
    incoming: usize,
    // Reverse makes the smallest id win equal-rank ties at every merge.
    ancestor: Option<(i64, Reverse<&'a str>)>,
}

#[derive(Default)]
struct Dag<'a>(HashMap<&'a str, Vertex<'a>>);

impl<'a> Dag<'a> {
    fn add(&mut self, parent: &'a str, child: &'a str) {
        self.0.entry(parent).or_default().children.push(child);
        self.0.entry(child).or_default().incoming += 1;
    }

    fn check(
        mut self,
        rule: &'static str,
        field: &str,
        nodes: &HashMap<&str, &Record>,
        report: &mut Report,
    ) {
        let mut ready: Vec<_> = self
            .0
            .iter()
            .filter_map(|(&id, v)| (v.incoming == 0).then_some(id))
            .collect();
        while let Some(id) = ready.pop() {
            let v = self.0.remove(id).unwrap();
            let mut rank = v.ancestor;
            if rule == R2 {
                if let Some(time) = nodes.get(id).and_then(|n| n.event_time()) {
                    if let Some((t, Reverse(ancestor))) = rank {
                        if t >= time {
                            report.emit(
                                R3,
                                id,
                                "t_story",
                                &[ancestor],
                                "Cause must precede effect",
                            );
                        }
                    }
                    rank = rank.max(Some((time, Reverse(id))));
                }
            }
            for child in v.children {
                let next = self.0.get_mut(child).unwrap();
                next.ancestor = next.ancestor.max(rank);
                next.incoming -= 1;
                if next.incoming == 0 {
                    ready.push(child);
                }
            }
        }
        for id in self.0.keys() {
            report.emit(rule, id, field, &[], "Cycle blocks topological ordering");
        }
    }
}

ascent! {
    struct Rules<'a>;
    relation live(&'a str);
    relation exclusive(&'a str,bool);
    relation claim(&'a str,bool,Scope<'a>,&'a str,&'a str,Interval);
    relation constrained(&'a str,bool,Scope<'a>,&'a str,&'a str,Interval);
    constrained(x,c,v,i,a,p) <-- exclusive(x,c), claim(x,c,v,i,a,p);

    relation death(&'a str,Option<&'a str>,i64);
    relation acting(&'a str,&'a str,Option<&'a str>,i64);
    relation posthumous(&'a str,&'a str);
    relation dead_actor(&'a str,&'a str);
    dead_actor(e,c) <-- acting(e,c,f,t), death(c,f,d), if t>d, !posthumous(e,c);

    relation observation(&'a str,&'a str,&'a str);
    relation scene(&'a str,&'a str,Option<i64>);
    relation at(&'a str,&'a str,Interval);
    relation path(&'a str,&'a str,bool,Interval);
    relation door(&'a str,&'a str,bool,Interval);
    relation blocked(&'a str,&'a str,bool,Option<i64>);
    relation authorized(&'a str);
    relation observed(&'a str);
    relation leak(&'a str);
    relation candidate(&'a str,&'a str,&'a str,Option<i64>);
    candidate(b,h,l,t) <-- observation(b,c,e), scene(e,l,t), at(c,h,p), if current(*p,*t);
    authorized(b) <-- candidate(b,h,l,_), if h==l;
    blocked(h,l,a,t) <-- candidate(_,h,l,t), door(h,l,a,p), if current(*p,*t);
    authorized(b) <-- candidate(b,h,l,t), path(h,l,a,p), if current(*p,*t), !blocked(h,l,a,t);
    leak(b) <-- observed(b), !authorized(b);

    relation changed(&'a str);
    relation dependent(&'a str,&'a str);
    relation reached(&'a str);
    relation stale(&'a str);
    reached(y) <-- changed(x), dependent(x,y);
    reached(y) <-- reached(x), dependent(x,y);
    stale(y) <-- reached(y), live(y);
}

fn overlaps(a: Interval, b: Interval) -> bool {
    let start = a.0.max(b.0);
    let end = [a.1, b.1].into_iter().flatten().min();
    !matches!((start, end), (Some(s), Some(e)) if s >= e)
}

impl Record {
    fn event_time(&self) -> Option<i64> {
        if let Body::Event { t_story, .. } = self.body {
            t_story
        } else {
            None
        }
    }
    fn page(&self) -> Option<i64> {
        if let Body::Event { t_page, .. } = self.body {
            t_page
        } else {
            None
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
            &["Fact"],
            &["Char", "Group", "Constraint", "Place", "Object", "Event"],
        ),
        Hinders => (
            &["Event", "Fact", "Constraint", "Char", "Group", "Object"],
            &["Event", "Thread"],
        ),
        DisposedBy => (&["Thread"], &["Event", "Thread"]),
        Implies => (
            &["Constraint", "Fact"],
            &["Fact", "Constraint", "Group", "Event", "Edge"],
        ),
        Refutes => (&["Fact", "Event", "Object"], &["Fact"]),
        BoundBy => (
            &["Char", "Group", "Place", "Object", "Event"],
            &["Constraint"],
        ),
        Violates => (&["Event", "Char", "Group"], &["Constraint"]),
        MemberOf => (&["Char"], &["Group"]),
        Controls => (ENTITY, &["Place", "Object"]),
        ShapedBy => (ENTITY, &["Event"]),
        Rationalizes => (&["Event", "Fact"], &["Event", "Object", "Place"]),
        Contains | CausedBy | Foreshadows | PayoffFor | DependsOn | SimultaneousWith | Enables => {
            (&[], &[])
        }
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
                || (pass == Pass::Full && r.canon_status != Status::Rejected)
        };
        let mut history: HashMap<_, _> = history.iter().map(|(id, h)| (id.as_str(), *h)).collect();
        for r in records.values() {
            if r.canon_status == Status::Rejected {
                history.insert(&r.id, Historical::Rejected);
            } else if included(r) {
                if let Some(old) = r.supersedes.as_deref() {
                    if records.get(old).is_some_and(&included) {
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
        let actual = if !known && (kind.is_some() || self.history.contains_key(target)) {
            "inactive"
        } else {
            kind.unwrap_or("missing")
        };
        report
            .emit(
                R1,
                id,
                field,
                &[target],
                format!("{field} references {target} ({actual})"),
            )
            .kinds(actual, expected);
    }
}

impl Delivery {
    fn authorizes(&self, b: &Belief, secret: bool, event: bool, known: Option<i64>) -> bool {
        use Channel::*;
        if self.recipient_id != b.holder {
            return false;
        }
        let speech = self.speech.as_ref().is_some_and(|s| !s.trim().is_empty());
        let same_event =
            self.event_id.is_none() || b.source_event.is_none() || self.event_id == b.source_event;
        if secret && b.epistemic_state == Epistemic::KnowsTrue {
            return self.fact_id.as_ref() == Some(&b.target)
                && (self.channel == InitialFact
                    || (matches!(self.channel, PrivateSpeech | AudibleSpeech) && speech))
                && !matches!((self.t_story,known),(Some(t),Some(k)) if t>k)
                && (b.acquisition != Acquisition::Observed || same_event);
        }
        if !same_event
            || (event && self.event_id.as_ref() != Some(&b.target))
            || (!event && self.fact_id.is_some() && self.fact_id.as_ref() != Some(&b.target))
        {
            return false;
        }
        match self.channel {
            PrivateSpeech | AudibleSpeech => speech,
            InitialFact => self.fact_id.as_ref() == Some(&b.target),
            SensoryClue => !secret && b.epistemic_state != Epistemic::KnowsTrue,
            VisualAction => !secret,
            SystemNotice => false,
        }
    }
}

impl<'a> Rules<'a> {
    fn spatial(&mut self, r: &'a Record, e: &'a Edge) {
        use Rel::*;
        let (src, dst) = (e.src.as_str(), e.dst.as_str());
        let scope = (r.view(), r.frame_id.as_deref());
        let span = r.span();
        match e.rel {
            LocatedAt => {
                self.claim.push((src, false, scope, &r.id, dst, span));
                self.at.push((src, dst, span));
            }
            Holds => self.claim.push((dst, true, scope, &r.id, src, span)),
            SightlineTo => self.path.push((src, dst, false, span)),
            SoundBleedsTo => self.path.push((dst, src, true, span)),
            ConnectedTo => {
                if let Some(door @ ("closed" | "locked")) =
                    e.props.get("door").and_then(|v| v.as_str())
                {
                    for (a, b) in [(src, dst), (dst, src)] {
                        self.door.push((a, b, false, span));
                        if door == "locked" {
                            self.door.push((a, b, true, span));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn belief(&mut self, g: &Graph<'a>, r: &'a Record, b: &'a Belief) {
        let id = r.id.as_str();
        self.dependent.push((&b.target, id));
        if let Some(source) = &b.source_event {
            self.dependent.push((source, id));
        }
        let target = g.records.get(&b.target).map(|t| &t.body);
        let secret = matches!(target, Some(Body::Fact { secret: true, .. }));
        let event = matches!(target, Some(Body::Event { .. }));
        if b.modality == Modality::Lens
            || !(b.acquisition == Acquisition::Observed
                || (secret && b.epistemic_state == Epistemic::KnowsTrue))
        {
            return;
        }
        self.observed.push((id,));
        if let Some(did) = &b.delivery_id {
            if let Some(Body::Delivery(d)) = g.live.get(did.as_str()).map(|r| &r.body) {
                if d.authorizes(b, secret, event, r.valid_from_story) {
                    self.authorized.push((id,));
                }
            }
        } else if !secret && (!event || b.source_event.as_ref() == Some(&b.target)) {
            if let Some(source) = &b.source_event {
                self.observation.push((id, &b.holder, source));
            }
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
    use Body::*;
    use Rel::*;
    let graph = Graph::new(records, history, report.pass);
    let live = &graph.live;
    let mut rules = Rules::default();
    let mut causal = Dag::default();
    let mut warrants = Dag::default();
    let mut parents = Dag::default();
    let mut places: HashMap<_, Dag> = HashMap::new();

    let mut canon_deaths = HashMap::new();
    let mut deaths = Vec::new();
    let mut death = |id, frame, t: i64, status: Status| {
        if status == Status::Committed {
            canon_deaths
                .entry((id, frame))
                .and_modify(|d: &mut i64| *d = (*d).min(t))
                .or_insert(t);
        }
        deaths.push((id, frame, t));
    };
    rules.changed.extend(seeds.iter().map(|s| (s.as_str(),)));
    rules.changed.extend(graph.history.keys().map(|&k| (k,)));
    for (&id, &r) in live {
        rules.live.push((id,));
        let frame = r.frame_id.as_deref();
        let mut check = |field: &str, target: &str, expected: &[&str]| {
            graph.reference(report, id, field, target, expected, false)
        };
        match &r.body {
            Place {
                parent_place_id: Some(parent),
                ..
            } => {
                check("parent_place_id", parent, &["Place"]);
                places.entry(frame).or_default().add(parent, id);
            }
            Thread {
                setup_event_id,
                payoff_event_id,
                parent_id,
                stakes,
                closed_by,
                status,
                ..
            } => {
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
                if !gone.is_empty()
                    && matches!(status, ThreadStatus::Blocked | ThreadStatus::Refuted)
                {
                    report.emit(
                        REOPENABLE,
                        id,
                        "closed_by",
                        &gone,
                        "Thread was closed by lost canon",
                    );
                }
            }
            Group {
                leader_id,
                home_place_id,
                ..
            } => {
                if let Some(t) = leader_id {
                    check("leader_id", t, &["Char"]);
                }
                if let Some(t) = home_place_id {
                    check("home_place_id", t, &["Place"]);
                }
            }
            Constraint {
                enforced_by: Some(t),
                ..
            } => check("enforced_by", t, &["Char", "Group"]),
            Char { lifecycle, .. } => {
                rules.exclusive.push((id, false));
                if let (Lifecycle::Dead, Some(t)) = (lifecycle, r.valid_from_story) {
                    death(id, frame, t, r.canon_status);
                }
            }
            Object { unique: true, .. } => rules.exclusive.extend([(id, false), (id, true)]),
            Event {
                actors,
                participants,
                observers,
                kills,
                posthumous_actors,
                location_id,
                t_story,
                ..
            } => {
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
                if let Some(loc) = location_id {
                    check("location_id", loc, &["Place"]);
                    rules.scene.push((id, loc, *t_story));
                }
                if let Some(t) = *t_story {
                    for c in kills {
                        death(c, frame, t, r.canon_status);
                    }
                    for c in actors {
                        rules.acting.push((id, c, frame, t));
                    }
                    for c in posthumous_actors {
                        rules.posthumous.push((id, c));
                    }
                }
            }
            Delivery(d) => {
                check("recipient_id", &d.recipient_id, &["Char"]);
                if let Some(t) = &d.event_id {
                    graph.reference(report, id, "event_id", t, &["Event"], true);
                }
                if let Some(t) = &d.fact_id {
                    graph.reference(report, id, "fact_id", t, &["Fact"], true);
                }
            }
            Belief(b) => {
                check("holder", &b.holder, &["Char"]);
                let remembered =
                    matches!(b.acquisition, Acquisition::Observed | Acquisition::Initial);
                graph.reference(report, id, "target", &b.target, &[], remembered);
                for (field, target, kind) in [
                    ("origin_event_id", &b.origin_event_id, "Event"),
                    ("source_event", &b.source_event, "Event"),
                    ("delivery_id", &b.delivery_id, "Delivery"),
                ] {
                    if let Some(t) = target {
                        graph.reference(report, id, field, t, &[kind], remembered);
                    }
                }
                rules.belief(&graph, r, b);
            }
            Reader {
                target,
                narrator_id,
                ..
            } => {
                if let Some(n) = narrator_id {
                    check("narrator_id", n, &["Char"]);
                }
                graph.reference(report, id, "target", target, &[], true);
                rules.dependent.push((target, id));
            }
            Signal {
                target: Some(t), ..
            } => {
                check("target", t, &[]);
                rules.dependent.push((t, id));
            }
            Edge(e) => {
                let (a, b) = (e.src.as_str(), e.dst.as_str());
                let (from, to) = endpoints(e.rel);
                check("src", a, from);
                let exempt = e.flag("anachrony");
                if exempt {
                    report
                        .emit(
                            R3,
                            id,
                            "props.anachrony",
                            &[a, b],
                            "Author-confirmed anachrony",
                        )
                        .severity = "warning".into();
                }
                if e.rel == Implies && b.starts_with('^') {
                    if graph.history.get(b) == Some(&Historical::Superseded) {
                        report.emit(R7, id, "dst", &[b], "Warrant targets a superseded edge");
                    } else if let Some(target) = live.get(b) {
                        if matches!(&target.body,Body::Edge(edge) if matches!(edge.rel,Implies|Refutes))
                        {
                            warrants.add(b, id);
                        } else {
                            report
                                .emit(
                                    R1,
                                    id,
                                    "dst",
                                    &[b],
                                    "Warrant target must be an implies or refutes edge",
                                )
                                .kinds(target.kind(), &["Edge"]);
                        }
                    } else {
                        graph.reference(report, id, "dst", b, to, false);
                    }
                    continue;
                }
                graph.reference(report, id, "dst", b, to, e.rel == DependsOn);
                if e.rel == DependsOn {
                    rules.dependent.push((b, a));
                    continue;
                }
                rules.spatial(r, e);
                let (Some(src), Some(dst)) = (live.get(a), live.get(b)) else {
                    continue;
                };
                match e.rel {
                    CausedBy if !exempt => causal.add(b, a),
                    Enables if !exempt => causal.add(a, b),
                    Contains => places.entry(frame).or_default().add(a, b),
                    Foreshadows | PayoffFor if !exempt => {
                        let (setup, payoff) = if e.rel == Foreshadows {
                            (src, dst)
                        } else {
                            (dst, src)
                        };
                        if matches!((setup.page(),payoff.page()),(Some(s),Some(p)) if s>=p) {
                            report.emit(R3, id, "dst", &[a, b], "Setup must precede payoff");
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    causal.check(R2, "rel", live, report);
    parents.check(R2, "parent_id", live, report);
    warrants.check(R2, "dst", live, report);
    if pack == Pack::Fiction {
        for dag in places.into_values() {
            dag.check(R4, "parent_place_id", live, report);
        }
        fiction(live, &canon_deaths, report);
    }
    rules.death = deaths;
    rules.run();
    if pack == Pack::Fiction {
        conflicts(rules.constrained, report);
        for (e, c) in rules.dead_actor {
            report.emit(R5, e, "actors", &[c], "Actor acts after death");
        }
        for (id,) in rules.leak {
            if let Belief(b) = &live[id].body {
                let message = if b.epistemic_state == Epistemic::KnowsTrue
                    && live
                        .get(b.target.as_str())
                        .is_some_and(|r| matches!(r.body, Body::Fact { secret: true, .. }))
                {
                    "Secret fact requires a DeliveryRecord (fact_id) via channel 'initial_fact' or 'private_speech'/'audible_speech' with non-empty speech"
                } else {
                    "Observation lacks authorized delivery or perception"
                };
                report.emit(R6, id, "delivery_id", &[&b.holder, &b.target], message);
            }
        }
    }
    for (id,) in rules.stale {
        let (field, message) = if matches!(live[id].body, Belief(_)) {
            ("target", "REMEMBERED_SUPERSEDED_FACT: check belief")
        } else {
            ("target", "STALE_WORLD_DEPENDENCY: check dependent")
        };
        report.emit(R7, id, field, &[], message);
    }
}

fn fiction(
    live: &HashMap<&str, &Record>,
    deaths: &HashMap<(&str, Option<&str>), i64>,
    report: &mut Report,
) {
    use Body::*;
    use Rel::*;
    let mut bound = HashSet::new();
    let mut exempt = HashSet::new();
    let mut claims = Vec::new();
    let mut tagged: HashMap<&str, Vec<&str>> = HashMap::new();
    let committed = |r: &&Record| r.canon_status == Status::Committed;
    let canon: Vec<_> = live.values().copied().filter(committed).collect();
    for r in &canon {
        let tags = match &r.body {
            Edge(e) if e.rel == BoundBy => {
                let set = if e.flag("exempt") {
                    &mut exempt
                } else {
                    &mut bound
                };
                set.insert((e.src.as_str(), e.dst.as_str()));
                continue;
            }
            Fact {
                truth_mode: Truth::UnknowableByDesign,
                ..
            }
            | Thread {
                truth_mode: Truth::UnknowableByDesign,
                ..
            } => continue,
            Fact { tags, .. }
            | Thread { tags, .. }
            | Char { tags, .. }
            | Object { tags, .. }
            | Event { tags, .. }
            | Group { tags, .. }
            | Place { tags, .. } => tags,
            _ => continue,
        };
        for tag in tags {
            tagged.entry(tag).or_default().push(&r.id);
        }
    }
    for r in canon {
        let id = r.id.as_str();
        match &r.body {
            Constraint {
                rigor: Rigor::Hard,
                forbids_tags,
                layer,
                ..
            } => {
                for &carrier in forbids_tags
                    .iter()
                    .filter_map(|tag| tagged.get(tag.as_str()))
                    .flatten()
                {
                    let pair = (carrier, id);
                    if !exempt.contains(&pair)
                        && (*layer == Layer::Contract || bound.contains(&pair))
                    {
                        report.emit(F1, carrier, "tags", &[id], "Node carries a forbidden tag");
                    }
                }
            }
            Group {
                leader_id: Some(leader),
                dissolved: false,
                ..
            } => {
                if deaths
                    .get(&(leader, r.frame_id.as_deref()))
                    .is_some_and(|&t| {
                        r.valid_until_story
                            .is_none_or(|until| until > t.saturating_add(1))
                    })
                {
                    report.emit(F3, id, "leader_id", &[leader], "Group outlives its leader");
                }
            }
            Edge(e) => {
                let (a, b) = (e.src.as_str(), e.dst.as_str());
                let (Some(src), Some(dst)) = (
                    live.get(a).filter(|r| committed(r)),
                    live.get(b).filter(|r| committed(r)),
                ) else {
                    continue;
                };
                let time = r.span();
                if e.rel == Violates && !exempt.contains(&(a, b)) {
                    if let Constraint {
                        rigor: Rigor::Hard,
                        layer,
                        cost_or_consequence,
                        ..
                    } = &dst.body
                    {
                        let hint = match layer {
                            Layer::Contract => {
                                "Hard contract violation: remove violation or document an exemption"
                            }
                            Layer::Diegetic
                                if !cost_or_consequence.is_empty() && !e.flag("cost_paid") =>
                            {
                                "Hard diegetic violation: record cost_paid=true when paid"
                            }
                            _ => continue,
                        };
                        report.emit(F1, a, "violates", &[b, id], hint);
                    }
                }
                if e.rel == Controls && e.flag("exclusive") && overlaps(time, time) {
                    claims.push(((b, r.view(), &r.frame_id), time, id, a));
                }
                let group = match e.rel {
                    Controls => src,
                    MemberOf => dst,
                    _ => continue,
                };
                if matches!(
                    group.body,
                    Group {
                        dissolved: true,
                        ..
                    }
                ) && group.frame_id == r.frame_id
                    && overlaps(time, group.span())
                {
                    report.emit(
                        F3,
                        id,
                        if e.rel == Controls { "src" } else { "dst" },
                        &[&group.id],
                        "Relation overlaps group dissolution",
                    );
                }
            }
            _ => {}
        }
    }
    // Each later claim conflicts with the earliest one still open.
    claims.sort_by_key(|&(asset, (start, _), id, _)| (asset, start, id));
    for group in claims.chunk_by(|a, b| a.0 == b.0) {
        let mut open: Vec<(Interval, &str, &str)> = Vec::new();
        for &((asset, _, _), time, id, owner) in group {
            open.retain(|&(prior, _, _)| overlaps(prior, time));
            if let Some((_, rival, _)) = open.iter().find(|(_, _, other)| *other != owner) {
                report.emit(
                    F2,
                    asset,
                    "controls",
                    &[rival, id],
                    "Exclusive control overlaps",
                );
            }
            open.push((time, id, owner));
        }
    }
}
