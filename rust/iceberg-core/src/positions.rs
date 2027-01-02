//! A person's moves and a unique object's places and keepers, in story order.
use super::*;
use crate::codes::{MISSING_MOVE, TWO_HOLDERS, TWO_LOCATIONS};
use schema::*;

/// Which place each place is inside.
#[derive(Default)]
struct Inside<'a>(HashMap<&'a str, Vec<(&'a str, &'a Record)>>);

impl Inside<'_> {
    /// Being in the kitchen and being in the house is being in one place.
    fn same_place(&self, world: Scope, a: &str, b: &str) -> bool {
        self.reaches(world, a, b) || self.reaches(world, b, a)
    }

    fn reaches(&self, world: Scope, from: &str, to: &str) -> bool {
        if from == to {
            return true;
        }
        let (mut seen, mut queue) = (HashSet::from([from]), vec![from]);
        while let Some(place) = queue.pop() {
            if place == to {
                return true;
            }
            let outer = self
                .0
                .get(place)
                .into_iter()
                .flatten()
                .filter_map(|&(parent, r)| {
                    (scope(r) == world || scope(r) == (false, None)).then_some(parent)
                });
            queue.extend(outer.filter(|&p| seen.insert(p)));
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
        let dates = self.record.own_dates();
        if story {
            dates.story
        } else {
            dates.page
        }
    }
    fn until(&self, story: bool) -> Option<i64> {
        if story {
            self.record.valid_until_story
        } else {
            self.record.valid_until_page
        }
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

/// Never compare a story number with a page number. Prefer the story clock
/// (a later chapter can be a flashback), falling back to page-only plans.
fn story_clock(steps: &[Position]) -> bool {
    !steps
        .iter()
        .any(|p| p.start(true).is_none() && p.start(false).is_some())
        || steps
            .iter()
            .any(|p| p.start(false).is_none() && p.start(true).is_some())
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
                }) => {
                    out.inside.0.entry(&r.id).or_default().push((parent, r));
                }
                Body::Edge(e) if e.rel == Rel::Contains => {
                    out.inside
                        .0
                        .entry(e.dst.first())
                        .or_default()
                        .push((&e.src, r));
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
            Moment::View(_) => true,
            Moment::Scene(dates) => match p.start(story) {
                Some(start) => Some(start) <= if story { dates.story } else { dates.page },
                None => p.start(!story).is_none(),
            },
        };
        let latest = steps
            .iter()
            .filter(eligible)
            .map(|p| p.start(story))
            .max()?;
        self.best(steps.iter().filter(eligible).copied().filter(|p| {
            p.start(story) == latest
                && match moment {
                    Moment::View(q) => !q.expired(p.record),
                    Moment::Scene(dates) => p
                        .until(story)
                        .zip(if story { dates.story } else { dates.page })
                        .is_none_or(|(end, t)| t < end),
                }
        }))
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
        self.at(
            scope(r),
            who,
            Moment::Scene(Floors {
                page: ev.t_page,
                story: ev.t_story,
            }),
        )
        .map(|p| p.at)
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
                        .push(r.own_dates());
                }
            }
        }
        for (&(world, who), steps) in &self.tracks {
            let object = matches!(live[who].body, Body::Object(_));
            let story = story_clock(steps);
            let mut previous: Option<Position> = None;
            for now in steps.chunk_by(|a, b| a.start(story) == b.start(story)) {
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
                            // A room and its building are compatible. A concurrent
                            // location for a held object must agree with its keeper.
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
}

/// Temporary bounds for witnessing. Inferred ends never go on a record we return.
pub(crate) fn visits<'a>(
    own: impl Iterator<Item = &'a Record>,
    pov: &'a str,
    snap: &'a Snapshot,
) -> Vec<(&'a str, Record)> {
    let mut moves = Moves::new(own, |id| (id == pov).then(|| snap.get(id)).flatten());
    let steps = moves
        .tracks
        .remove(&((false, None), pov))
        .unwrap_or_default();
    let story = story_clock(&steps);
    let mut visits = Vec::new();
    let mut next = None;
    for group in steps
        .chunk_by(|a, b| a.start(story) == b.start(story))
        .rev()
    {
        for p in group {
            // An Event proves a meeting then, not that the character
            // watched the room afterward. It still ends a prior visit.
            if !matches!(p.record.body, Body::Edge(_)) {
                continue;
            }
            let mut r = p.record.clone();
            if let Some(end) = next {
                let until = if story {
                    &mut r.valid_until_story
                } else {
                    &mut r.valid_until_page
                };
                *until = Some(until.unwrap_or(end).min(end));
            }
            visits.push((p.at, r));
        }
        next = group[0].start(story);
    }
    visits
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
    ) -> (BTreeMap<String, String>, HashSet<String>) {
        let mut places = BTreeMap::new();
        let mut past = HashSet::new();
        let edges = edges.map(|(r, e)| {
            if matches!(e.rel, Rel::LocatedAt | Rel::Holds) && q.expired(r) {
                past.insert(r.id.clone());
            }
            r
        });
        let moves = Moves::new(self.nodes().chain(edges), |id| self.get(id));
        for (&(world, who), steps) in &moves.tracks {
            let story = story_clock(steps);
            let p = steps.last().unwrap();
            if current {
                for step in steps {
                    if matches!(step.record.body, Body::Edge(_))
                        && step.start(story) < p.start(story)
                    {
                        past.insert(step.record.id.clone());
                    }
                }
            }
            if world == (false, None) {
                let when = Moment::View(q);
                if let Some(p) = moves
                    .at(world, who, when)
                    .and_then(|p| moves.place(world, p, when))
                {
                    if self.node(p.at).is_some() {
                        places.insert(who.to_owned(), p.at.to_owned());
                    }
                }
            }
        }
        (places, past)
    }
}
