//! A person's moves and a unique object's places and keepers, in story order.
use super::*;
use crate::codes::{MISSING_MOVE, TWO_HOLDERS, TWO_LOCATIONS};
use schema::*;

/// Which place each place is inside.
#[derive(Default)]
struct Inside<'a>(HashMap<&'a str, Vec<(&'a str, Scope<'a>)>>);

impl Inside<'_> {
    /// Being in the kitchen and being in the house is being in one place.
    fn same_place(&self, world: Scope, a: &str, b: &str) -> bool {
        self.reaches(world, a, b) || self.reaches(world, b, a)
    }

    fn reaches(&self, world: Scope, from: &str, to: &str) -> bool {
        let (mut seen, mut queue) = (HashSet::from([from]), vec![from]);
        while let Some(place) = queue.pop() {
            if place == to {
                return true;
            }
            for &(parent, s) in self.0.get(place).into_iter().flatten() {
                if (s == world || s == (false, None)) && seen.insert(parent) {
                    queue.push(parent);
                }
            }
        }
        false
    }
}

#[derive(Clone, Copy)]
enum Moment<'a> {
    /// The visible records have already been cut on both clocks.
    View(&'a QueryContext),
    /// Only an earlier or simultaneous move on a shared clock can count.
    Scene(Floors),
}

#[derive(Clone, Copy)]
struct Position<'a> {
    record: &'a Record,
    at: &'a str,
    held: bool,
}

impl Position<'_> {
    fn start(&self, story: bool) -> Option<i64> {
        let d = self.record.own_dates();
        if story {
            d.story
        } else {
            d.page
        }
    }
    fn until(&self, story: bool) -> Option<i64> {
        if story {
            self.record.valid_until_story
        } else {
            self.record.valid_until_page
        }
    }
    fn dated_other_only(&self, story: bool) -> bool {
        self.start(story).is_none() && self.start(!story).is_some()
    }
}

type Scope<'a> = (bool, Option<&'a str>);

fn scope(r: &Record) -> Scope<'_> {
    (
        r.canon_status == Status::Hypothetical,
        r.frame_id.as_deref(),
    )
}

#[derive(Default)]
pub(crate) struct Moves<'a> {
    tracks: BTreeMap<(Scope<'a>, &'a str), Vec<Position<'a>>>,
    inside: Inside<'a>,
}

/// Prefer the story clock whenever any move has a story time (so flashbacks
/// never overwrite later scenes); fall back to page order for page-only plans.
fn story_clock(steps: &[Position]) -> bool {
    steps.iter().any(|p| p.start(true).is_some())
}

impl<'a> Moves<'a> {
    pub(crate) fn new(
        records: impl Iterator<Item = &'a Record>,
        get: impl Fn(&str) -> Option<&'a Record>,
    ) -> Self {
        let mut out = Self::default();
        for r in records {
            let mut add = |who: &'a str, at: &'a str, held| {
                if matches!(
                    get(who).map(|r| &r.body),
                    Some(Body::Char(_) | Body::Object(Object { unique: true, .. }))
                ) {
                    out.tracks
                        .entry((scope(r), who))
                        .or_default()
                        .push(Position {
                            record: r,
                            at,
                            held,
                        });
                }
            };
            match &r.body {
                Body::Event(e) => {
                    if let Some(place) = &e.location_id {
                        for c in e.present_chars() {
                            if !e.posthumous_actors.iter().any(|id| id == c) {
                                add(c, place, false);
                            }
                        }
                    }
                }
                Body::Place(Place {
                    parent_place_id: Some(parent),
                    ..
                }) => out
                    .inside
                    .0
                    .entry(&r.id)
                    .or_default()
                    .push((parent, scope(r))),
                Body::Edge(e) if e.rel == Rel::Contains => {
                    out.inside
                        .0
                        .entry(e.dst.first())
                        .or_default()
                        .push((&e.src, scope(r)));
                }
                Body::Edge(e) if e.rel == Rel::LocatedAt => add(&e.src, e.dst.first(), false),
                Body::Edge(e) if e.rel == Rel::Holds => add(e.dst.first(), &e.src, true),
                _ => {}
            }
        }
        for steps in out.tracks.values_mut() {
            let story = story_clock(steps);
            steps.sort_unstable_by_key(|p| (p.start(story), p.held, &p.record.id));
        }
        out
    }

    /// Prefer custody and the most specific room over the containing building.
    fn best(&self, positions: impl Iterator<Item = Position<'a>>) -> Option<Position<'a>> {
        positions.reduce(|a, b| {
            if b.held || !a.held && self.inside.reaches(scope(b.record), b.at, a.at) {
                b
            } else {
                a
            }
        })
    }

    /// Take the last start before testing expiry. Ending a visit leaves a gap,
    /// never a return to an earlier room. Unseen moves are absent from the index.
    fn at(&self, world: Scope, who: &str, moment: Moment) -> Option<Position<'a>> {
        let steps = self.tracks.get(&(world, who))?;
        let story =
            story_clock(steps) && !matches!(moment, Moment::Scene(Floors { story: None, .. }));
        let eligible = |p: &&Position| match moment {
            Moment::View(_) => !p.dated_other_only(story),
            Moment::Scene(dates) => match p.start(story) {
                Some(start) => Some(start) <= if story { dates.story } else { dates.page },
                None => p.start(!story).is_none(),
            },
        };
        let expired = |p: &Position| match moment {
            Moment::View(q) => q.expired(p.record),
            Moment::Scene(dates) => p
                .until(story)
                .zip(if story { dates.story } else { dates.page })
                .is_some_and(|(end, t)| t >= end),
        };
        let latest = steps
            .iter()
            .filter(eligible)
            .map(|p| p.start(story))
            .max()?;
        let at_latest: Vec<_> = steps
            .iter()
            .filter(eligible)
            .filter(|p| p.start(story) == latest)
            .copied()
            .collect();
        if at_latest.iter().any(expired) {
            return None;
        }
        self.best(at_latest.into_iter())
    }

    /// A unique object moves with its keeper. Only a character can hold it.
    fn place(&self, world: Scope, p: Position<'a>, when: Moment) -> Option<Position<'a>> {
        if p.held {
            self.at(world, p.at, when)
        } else {
            Some(p)
        }
    }

    pub(crate) fn at_scene(&self, r: &Record, who: &str, ev: &Event) -> Option<&'a str> {
        let when = Moment::Scene(Floors {
            page: ev.t_page,
            story: ev.t_story,
        });
        self.at(scope(r), who, when).map(|p| p.at)
    }

    /// Inferred `(valid_until_story, valid_until_page)` for every real-world
    /// `located_at` and `holds` edge, closed by the next move on its track.
    pub(crate) fn ends(&self) -> HashMap<&'a str, (Option<i64>, Option<i64>)> {
        let mut out = HashMap::new();
        for (&(world, _), steps) in &self.tracks {
            if world != (false, None) {
                continue;
            }
            let story = story_clock(steps);
            let mut next = None;
            for group in steps
                .chunk_by(|a, b| a.start(story) == b.start(story))
                .rev()
            {
                for p in group {
                    if !matches!(p.record.body, Body::Edge(_)) || p.dated_other_only(story) {
                        continue;
                    }
                    let (mut us, mut up) = (p.record.valid_until_story, p.record.valid_until_page);
                    if let Some(end) = next {
                        let until = if story { &mut us } else { &mut up };
                        *until = Some(until.unwrap_or(end).min(end));
                    }
                    out.insert(p.record.id.as_str(), (us, up));
                }
                if !group[0].dated_other_only(story) {
                    next = group[0].start(story);
                }
            }
        }
        out
    }

    /// A pickup, handoff or move needs its own evidence. An earlier pickup
    /// explains that change only, even when the item was mentioned many times.
    pub(crate) fn check(&self, live: &HashMap<&str, &Record>, report: &mut Report) {
        let mut mentions: HashMap<_, Vec<_>> = HashMap::new();
        for r in live.values() {
            if let Body::Event(e) = &r.body {
                for item in &e.mentions {
                    mentions
                        .entry((scope(r), item.as_str()))
                        .or_default()
                        .push((r.own_dates(), e));
                }
            }
        }
        for (&(world, who), steps) in &self.tracks {
            let object = matches!(live[who].body, Body::Object(_));
            let story = story_clock(steps);
            let on_clock: Vec<_> = steps
                .iter()
                .copied()
                .filter(|p| !p.dated_other_only(story))
                .collect();
            let mut previous: Option<Position> = None;
            for now in on_clock.chunk_by(|a, b| a.start(story) == b.start(story)) {
                let current = self.best(now.iter().copied()).unwrap();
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
                            let Some(p) =
                                self.place(world, *b, Moment::Scene(b.record.own_dates()))
                            else {
                                continue;
                            };
                            if b.held {
                                evidence.push(&p.record.id);
                            }
                            if self.inside.same_place(world, a.at, p.at) {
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
                            !self.inside.same_place(world, old.at, current.at)
                        };
                    let explained =
                        mentions
                            .get(&(world, who))
                            .into_iter()
                            .flatten()
                            .any(|(d, event)| {
                                let at = if story { d.story } else { d.page };
                                old.start(story) < at
                                    && at <= time
                                    && if current.held {
                                        event.witnesses_char(current.at)
                                    } else {
                                        event.location_id.as_deref().is_some_and(|place| {
                                            self.inside.same_place(world, place, current.at)
                                        })
                                    }
                            });
                    if object && changed && !explained {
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
                            format!(
                                "Name {who} in an Event's mentions after {a} and by {b}, {} {}",
                                if current.held { "with" } else { "at" },
                                current.at
                            ),
                        );
                    }
                }
                previous = Some(current);
            }
        }
    }
}

impl QueryContext {
    pub(crate) fn expired(&self, r: &Record) -> bool {
        self.as_of_page
            .zip(r.valid_until_page)
            .is_some_and(|(t, end)| t >= end)
            || r.frame_id.is_none()
                && self
                    .as_of_story
                    .zip(r.valid_until_story)
                    .is_some_and(|(t, end)| t >= end)
    }
}

impl Snapshot {
    /// Resolve moves only after the audience has been chosen. An unseen move
    /// must never close the last position this audience knows.
    pub(crate) fn positions<'a>(
        &'a self,
        edges: impl Iterator<Item = (&'a Record, &'a Edge)>,
        q: &QueryContext,
        current: bool,
    ) -> (BTreeMap<String, String>, HashSet<String>, HashSet<String>) {
        let (mut places, mut past, mut tentative) =
            (BTreeMap::new(), HashSet::new(), HashSet::new());
        let edges = edges.map(|(r, e)| {
            if matches!(e.rel, Rel::LocatedAt | Rel::Holds) && q.expired(r) {
                past.insert(r.id.clone());
            }
            r
        });
        let moves = Moves::new(self.nodes().chain(edges), |id| self.get(id));
        let when = Moment::View(q);
        for (&(world, who), steps) in &moves.tracks {
            if world != (false, None) {
                continue;
            }
            let story = story_clock(steps);
            let latest = steps.last().unwrap().start(story);
            if current {
                for step in steps {
                    if matches!(step.record.body, Body::Edge(_)) && step.start(story) < latest {
                        past.insert(step.record.id.clone());
                    }
                }
            }
            if let Some(pos) = moves.at(world, who, when) {
                if let Some(p) = moves.place(world, pos, when) {
                    if self.node(p.at).is_some() {
                        if pos.record.canon_status != Status::Committed
                            || p.record.canon_status != Status::Committed
                        {
                            tentative.insert(who.to_owned());
                        }
                        places.insert(who.to_owned(), p.at.to_owned());
                    }
                }
            }
        }
        (places, past, tentative)
    }
}
