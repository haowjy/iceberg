//! A person's moves and a unique object's places and keepers, in story order.
use super::*;
use schema::*;

#[derive(Clone, Copy)]
pub(crate) struct Position<'a> {
    pub record: &'a Record,
    pub at: &'a str,
    pub held: bool,
}

impl Position<'_> {
    pub fn start(&self, story: bool) -> Option<i64> {
        let dates = self.record.own_dates();
        if story {
            dates.story
        } else {
            dates.page
        }
    }
    pub fn until(&self, story: bool) -> Option<i64> {
        if story {
            self.record.valid_until_story
        } else {
            self.record.valid_until_page
        }
    }
}

pub(crate) type Scope<'a> = (bool, Option<&'a str>);

pub(crate) fn scope(r: &Record) -> Scope<'_> {
    (
        r.canon_status == Status::Hypothetical,
        r.frame_id.as_deref(),
    )
}

pub(crate) type Moves<'a> = BTreeMap<(Scope<'a>, &'a str), Vec<Position<'a>>>;

/// Never compare a story number with a page number. Prefer the story clock
/// (a later chapter can be a flashback), falling back to page-only plans.
pub(crate) fn story_clock(steps: &[Position]) -> bool {
    !steps
        .iter()
        .any(|p| p.start(true).is_none() && p.start(false).is_some())
        || steps
            .iter()
            .any(|p| p.start(false).is_none() && p.start(true).is_some())
}

pub(crate) fn moves<'a>(
    records: impl Iterator<Item = &'a Record>,
    get: impl Fn(&str) -> Option<&'a Record>,
) -> Moves<'a> {
    let mut out = Moves::new();
    for r in records {
        let mut add = |who: &'a str, at: &'a str, held| {
            if matches!(
                get(who).map(|r| &r.body),
                Some(Body::Char(_) | Body::Object(Object { unique: true, .. }))
            ) {
                out.entry((scope(r), who)).or_default().push(Position {
                    record: r,
                    at,
                    held,
                });
            }
        };
        match &r.body {
            Body::Event(e) => {
                if let Some(place) = &e.location_id {
                    for c in e
                        .actors
                        .iter()
                        .chain(&e.participants)
                        .filter(|c| !e.posthumous_actors.contains(c))
                    {
                        add(c, place, false);
                    }
                }
            }
            Body::Edge(e) if e.rel == Rel::LocatedAt => add(&e.src, e.dst.first(), false),
            Body::Edge(e) if e.rel == Rel::Holds => add(e.dst.first(), &e.src, true),
            _ => {}
        }
    }
    for steps in out.values_mut() {
        let story = story_clock(steps);
        steps.sort_unstable_by_key(|p| (p.start(story), p.held, &p.record.id));
    }
    out
}

/// Temporary bounds for witnessing. Inferred ends never go on a record we return.
pub(crate) fn visits<'a>(
    own: impl Iterator<Item = &'a Record>,
    pov: &str,
    snap: &'a Snapshot,
) -> Vec<(&'a str, Record)> {
    let mut moves = moves(own, |id| (id == pov).then(|| snap.get(id)).flatten());
    let steps = moves.remove(&((false, None), pov)).unwrap_or_default();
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
        let mut held = Vec::new();
        let mut past = HashSet::new();
        let edges = edges.map(|(r, e)| {
            if matches!(e.rel, Rel::LocatedAt | Rel::Holds) && q.expired(r) {
                past.insert(r.id.clone());
            }
            r
        });
        for ((world, who), steps) in moves(self.nodes().chain(edges), |id| self.get(id)) {
            let story = story_clock(&steps);
            let p = steps.last().unwrap();
            if current {
                for step in &steps {
                    if matches!(step.record.body, Body::Edge(_))
                        && step.start(story) < p.start(story)
                    {
                        past.insert(step.record.id.clone());
                    }
                }
            }
            if world != (false, None) || q.expired(p.record) {
                continue;
            }
            if p.held {
                held.push((who, p.at));
            } else if self.node(p.at).is_some() {
                places.insert(who.to_owned(), p.at.to_owned());
            }
        }
        for (item, keeper) in held {
            if let Some(place) = places.get(keeper) {
                places.insert(item.to_owned(), place.clone());
            }
        }
        (places, past)
    }
}
