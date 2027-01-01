use super::*;
use crate::parts::Layout;
use ascent::ascent;
use schema::*;
use std::{cmp::Reverse, collections::BinaryHeap};
type Interval = (Option<i64>, Option<i64>);
const WAIVERS: &[&str] = &["Fact", "Constraint"];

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
                    let (code, field, message) = if custody {
                        (TWO_HOLDERS, "holds", "Overlapping custody")
                    } else {
                        (TWO_LOCATIONS, "located_at", "Overlapping locations")
                    };
                    report.emit(
                        code,
                        x,
                        field,
                        &[prior, id],
                        message,
                        format!("Set valid_until_story on {prior} no later than {id} begins, or reject one of them"),
                    );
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
        cycle: Code,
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
    relation present(&'a str,&'a str);
    relation secret_obs(&'a str,&'a str,&'a str,&'a str);
    relation about_event(&'a str,&'a str);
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
    authorized(b) <-- observation(b,c,e), present(e,c);
    authorized(b) <-- secret_obs(b,c,f,e), present(e,c), about_event(f,e);
    authorized(b) <-- candidate(b,h,l,_), if h==l;
    blocked(h,l,a,t) <-- candidate(_,h,l,t), door(h,l,a,p), if current(*p,*t);
    authorized(b) <-- candidate(b,h,l,t), path(h,l,a,p), if current(*p,*t), !blocked(h,l,a,t);
    leak(b) <-- observed(b), !authorized(b);

    // The flag marks a change that started in scaffolding.
    relation changed(&'a str,bool);
    relation built(&'a str);
    relation dependent(&'a str,&'a str);
    relation reached(&'a str,bool);
    relation stale(&'a str);
    reached(y,s) <-- changed(x,s), dependent(x,y);
    reached(y,s) <-- reached(x,s), dependent(x,y);
    stale(y) <-- reached(y,false), live(y);
    stale(y) <-- reached(y,true), built(y);
}

fn overlaps(a: Interval, b: Interval) -> bool {
    let start = a.0.max(b.0);
    let end = [a.1, b.1].into_iter().flatten().min();
    !matches!((start, end), (Some(s), Some(e)) if s >= e)
}

impl Record {
    fn event_time(&self) -> Option<i64> {
        if let Body::Event(Event { t_story, .. }) = self.body {
            t_story
        } else {
            None
        }
    }
    fn page(&self) -> Option<i64> {
        if let Body::Event(Event { t_page, .. }) = self.body {
            t_page
        } else {
            None
        }
    }
    fn secret_fact(&self) -> bool {
        matches!(
            self.body,
            Body::Fact(Fact {
                visibility: Visibility::Secret,
                ..
            })
        )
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
        let target = g.records.get(&b.target);
        let secret = target.is_some_and(Record::secret_fact);
        let event = target.is_some_and(|t| matches!(t.body, Body::Event(Event { .. })));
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
        } else if secret && b.epistemic_state == Epistemic::KnowsTrue {
            if b.acquisition == Acquisition::Observed {
                if let Some(source) = &b.source_event {
                    if let Some(ev) = g.live.get(source.as_str()) {
                        if !matches!((ev.event_time(), r.valid_from_story), (Some(et), Some(bt)) if et > bt)
                        {
                            self.secret_obs.push((id, &b.holder, &b.target, source));
                        }
                    }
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
    use Rel::*;
    let graph = Graph::new(records, history, report.pass);
    let live = &graph.live;
    let mut rules = Rules::default();
    let mut causal = Dag::default();
    let mut warrants = Dag::default();
    let mut parents = Dag::default();
    let mut parts = Dag::default();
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
    for id in seeds
        .iter()
        .map(String::as_str)
        .chain(graph.history.keys().copied())
    {
        let scaffolding = records.get(id).is_some_and(|r| r.scaffolding);
        rules.changed.push((id, scaffolding));
    }
    for (&id, &r) in live {
        rules.live.push((id,));
        if r.canon_status == Status::Committed && !r.scaffolding {
            rules.built.push((id,));
        }
        let frame = r.frame_id.as_deref();
        let mut check = |field: &str, target: &str, expected: &[&str]| {
            graph.reference(report, id, field, target, expected, false)
        };
        match &r.body {
            Body::Place(Place {
                parent_place_id: Some(parent),
                ..
            }) => {
                check("parent_place_id", parent, &["Place"]);
                places.entry(frame).or_default().add(parent, id);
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
                let setup = setup_event_id.as_deref().and_then(|t| live.get(t));
                if let (Some(target), Some((setup, page))) = (
                    *target_payoff_page,
                    setup.and_then(|s| Some((s.id.as_str(), s.page()?))),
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
                let mut check = |field: &str, target: &str, expected: &[&str]| {
                    graph.reference(report, id, field, target, expected, false)
                };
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
                        format!(
                            "Set status on {id} to open, or replace {} in closed_by",
                            gone.join(", ")
                        ),
                    );
                }
            }
            Body::Part(Part {
                parent_id: Some(p), ..
            }) => {
                check("parent_id", p, &["Part"]);
                parts.add(p, id);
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
            Body::Char(Char { lifecycle, .. }) => {
                rules.exclusive.push((id, false));
                if let (Lifecycle::Dead, Some(t)) = (lifecycle, r.valid_from_story) {
                    death(id, frame, t, r.canon_status);
                }
            }
            Body::Object(Object { unique: true, .. }) => {
                rules.exclusive.extend([(id, false), (id, true)])
            }
            Body::Event(Event {
                actors,
                participants,
                observers,
                kills,
                posthumous_actors,
                mentions,
                location_id,
                t_story,
                staging_mode,
                ..
            }) => {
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
                if *staging_mode != StagingMode::Dream {
                    for c in actors.iter().chain(participants).chain(observers) {
                        rules.present.push((id, c));
                    }
                }
                if let Some(loc) = location_id {
                    check("location_id", loc, &["Place"]);
                    // Nobody is really there to see a dream.
                    if *staging_mode != StagingMode::Dream {
                        rules.scene.push((id, loc, *t_story));
                    }
                }
                let staged = matches!(staging_mode, StagingMode::Dream | StagingMode::Frame);
                if let (Some(t), false) = (*t_story, staged) {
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
            Body::Delivery(d) => {
                check("recipient_id", &d.recipient_id, &["Char"]);
                if let Some(t) = &d.event_id {
                    graph.reference(report, id, "event_id", t, &["Event"], true);
                }
                if let Some(t) = &d.fact_id {
                    graph.reference(report, id, "fact_id", t, &["Fact"], true);
                }
            }
            Body::Belief(b) => {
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
            Body::Reader(Reader {
                target,
                narrator_id,
                ..
            }) => {
                if let Some(n) = narrator_id {
                    check("narrator_id", n, &["Char"]);
                }
                graph.reference(report, id, "target", target, &[], true);
                rules.dependent.push((target, id));
            }
            Body::Signal(Signal {
                target: Some(t), ..
            }) => {
                check("target", t, &[]);
                rules.dependent.push((t, id));
            }
            Body::Edge(e) => {
                let (a, b) = (e.src.as_str(), e.dst.as_str());
                let (from, to) = endpoints(e.rel);
                check("src", a, from);
                let exempt = e.flag("anachrony");
                if exempt {
                    report.emit(
                        ANACHRONY_CONFIRMED,
                        id,
                        "props.anachrony",
                        &[a, b],
                        "Author-confirmed anachrony",
                        format!("Remove props.anachrony from {id} if {a} and {b} should follow story order"),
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
                        if let (Some(s), Some(p)) = (setup.page(), payoff.page()) {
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
                        if matches!(src.body, Body::Fact(Fact { .. }))
                            && matches!(dst.body, Body::Event(Event { .. })) =>
                    {
                        rules.about_event.push((a, b));
                    }
                    Refutes => {
                        if let (
                            Body::Fact(Fact { role: src_role, .. }),
                            Body::Fact(Fact { role: dst_role, .. }),
                        ) = (&src.body, &dst.body)
                        {
                            let non_canon = |role: &Option<FactRole>| {
                                matches!(
                                    role,
                                    Some(
                                        FactRole::Claim
                                            | FactRole::Alibi
                                            | FactRole::RedHerring
                                            | FactRole::Evidence
                                            | FactRole::HotNote
                                            | FactRole::Tombstone
                                    )
                                )
                            };
                            if r.canon_status == Status::Committed
                                && src.canon_status == Status::Committed
                                && dst.canon_status == Status::Committed
                                && !non_canon(src_role)
                                && !non_canon(dst_role)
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
    parents.check(THREAD_CYCLE, "parent_id", live, report);
    parts.check(PART_CYCLE, "parent_id", live, report);
    let outline = live.iter().filter_map(|(&id, r)| match &r.body {
        Body::Part(p) => Some((id, p)),
        _ => None,
    });
    for (id, other) in Layout::new(outline).clashes {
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
    warrants.check(WARRANT_CYCLE, "dst", live, report);
    if pack == Pack::Fiction {
        for dag in places.into_values() {
            dag.check(PLACE_CYCLE, "parent_place_id", live, report);
        }
        fiction(live, &canon_deaths, report);
    }
    rules.death = deaths;
    rules.run();
    if pack == Pack::Fiction {
        conflicts(rules.constrained, report);
        for (e, c) in rules.dead_actor {
            report.emit(
                DEAD_ACTOR,
                e,
                "actors",
                &[c],
                "Actor acts after death",
                format!("Move {c} from actors to mentions on {e}, or add {c} to posthumous_actors"),
            );
        }
        for (id,) in rules.leak {
            if let Body::Belief(b) = &live[id].body {
                let (holder, target) = (&b.holder, &b.target);
                let (code, message, advice) = if b.epistemic_state == Epistemic::KnowsTrue
                    && live.get(b.target.as_str()).is_some_and(|r| r.secret_fact())
                {
                    (
                        LEAK_SECRET,
                        "Secret fact requires a DeliveryRecord (fact_id) via channel 'initial_fact' or 'private_speech'/'audible_speech' with non-empty speech, or direct observation of an event the secret fact is about",
                        format!("Record a delivery to {holder} with fact_id {target} via 'initial_fact', or 'private_speech' with its speech, and set delivery_id on {id}; or set acquisition='observed' with a source_event where {holder} is present and {target} is about it"),
                    )
                } else {
                    (
                        LEAK_UNOBSERVED,
                        "Observation lacks authorized delivery or perception",
                        format!("Set delivery_id on {id} to a delivery that tells {holder} about {target}, or place {holder} where source_event can be seen"),
                    )
                };
                report.emit(code, id, "delivery_id", &[holder, target], message, advice);
            }
        }
        hidden_secrets(live, report);
    }
    let mut causes: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    if !rules.stale.is_empty() {
        let moved: HashSet<&str> = rules
            .changed
            .iter()
            .chain(&rules.reached)
            .map(|&(id, _)| id)
            .collect();
        for &(x, y) in rules.dependent.iter().filter(|(x, _)| moved.contains(x)) {
            causes.entry(y).or_default().insert(x);
        }
    }
    for (id,) in rules.stale {
        let witnesses: Vec<_> = causes[id].iter().copied().collect();
        let cause = witnesses.join(", ");
        let (code, message, advice) = if let Body::Belief(b) = &live[id].body {
            (
                STALE_BELIEF,
                "REMEMBERED_SUPERSEDED_FACT: check belief",
                format!(
                    "Supersede {id} if {} no longer believes it now that {cause} changed",
                    b.holder
                ),
            )
        } else {
            (
                STALE_DEPENDENT,
                "STALE_WORLD_DEPENDENCY: check dependent",
                format!("Supersede {id} if it no longer holds now that {cause} changed"),
            )
        };
        report.emit(code, id, "target", &witnesses, message, advice);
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
                if live.get(pair.1).is_some_and(|t| t.secret_fact()) =>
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
                    let pair = (e.src.as_str(), e.dst.as_str());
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
                    omitted_by_narrator: false,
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
                }) => continue,
                Body::Fact(Fact { tags, .. })
                | Body::Thread(Thread { tags, .. })
                | Body::Char(Char { tags, .. })
                | Body::Object(Object { tags, .. })
                | Body::Event(Event { tags, .. })
                | Body::Group(Group { tags, .. })
                | Body::Place(Place { tags, .. }) => tags,
                _ => continue,
            };
            for tag in tags {
                c.tagged.entry(tag).or_default().push(&r.id);
            }
            if let Body::Event(Event {
                t_story: Some(t),
                staging_mode: StagingMode::Diegetic,
                actors,
                participants,
                observers,
                kills,
                posthumous_actors,
                location_id,
                referenced_event_id,
                ..
            }) = &r.body
            {
                let refs = [actors, participants, observers, kills, posthumous_actors]
                    .into_iter()
                    .flatten()
                    .chain(location_id)
                    .chain(referenced_event_id);
                for x in refs {
                    c.involved
                        .entry((x, r.frame_id.as_deref()))
                        .or_default()
                        .push((*t, &r.id));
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
            }) => {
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
                let (a, b) = (e.src.as_str(), e.dst.as_str());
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
    // Each later claim conflicts with the earliest one still open.
    claims.sort_by_key(|&(asset, (start, _), id, _)| (asset, start, id));
    for group in claims.chunk_by(|a, b| a.0 == b.0) {
        let mut open: Vec<(Interval, &str, &str)> = Vec::new();
        for &((asset, _, _), time, id, owner) in group {
            open.retain(|&(prior, _, _)| overlaps(prior, time));
            if let Some((_, rival, _)) = open.iter().find(|(_, _, other)| *other != owner) {
                report.emit(
                    TWO_CONTROLLERS,
                    asset,
                    "controls",
                    &[rival, id],
                    "Exclusive control overlaps",
                    format!("End {rival} or {id} with valid_until_story, or drop props.exclusive from one"),
                );
            }
            open.push((time, id, owner));
        }
    }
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
        Layer::Norm => return,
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
    let (Some(w), Some(page)) = (waiver, src.page()) else {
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
