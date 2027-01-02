//! The records that hold at a point in the story, and when each can first be known.
use super::*;
use crate::schema::*;
use serde::ser::SerializeMap;

pub type Records = BTreeMap<String, Record>;

/// Which records a read takes, and from when.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct QueryContext {
    pub as_of_story: Option<i64>,
    pub as_of_page: Option<i64>,
    pub canon_only: bool,
    pub include_hypothetical: bool,
    pub include_superseded: bool,
    pub include_rejected: bool,
    pub include_shelved: bool,
    pub include_undated_reveals: bool,
    /// Records rated above this keep their structure and lose their prose.
    pub max_content_rating: Option<ContentRating>,
    /// Framed tale (an Event with a `teller`) to read from inside.
    pub inside: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionError {
    /// Hidden and missing records fail alike, so an error never says that something is hidden.
    NotFoundOrHidden,
    /// A record that cannot be read may be the one that hides another, so nothing is answered without it.
    Unreadable {
        id: String,
        problem: String,
    },
    Invalid(String),
}

impl std::fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFoundOrHidden => f.write_str("NOT_FOUND_OR_HIDDEN"),
            Self::Unreadable { id, problem } => write!(f, "cannot read record {id}: {problem}"),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ProjectionError {}

/// Records by ID. Serialized, they are grouped as in `RawKbMaps`, each with every field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub records: Records,
    /// Latest visible place by character or unique object, outside framed tales.
    pub locations: BTreeMap<String, String>,
    /// Characters or unique objects whose latest visible place comes from a non-committed record.
    pub(crate) tentative_locations: HashSet<String>,
}

impl Serialize for Snapshot {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_map(None)?;
        for (name, map) in [
            ("nodes", "nodes"),
            ("edges", "edges"),
            ("deliveries", "deliveries"),
            ("beliefs", "beliefs"),
            ("reader_assertions", "reader"),
            ("signals", "signals"),
            ("sayings", "sayings"),
            ("plays", "plays"),
        ] {
            let group: BTreeMap<_, _> = self
                .records
                .iter()
                .filter(|(_, r)| r.map() == map)
                .collect();
            if map != "plays" || !group.is_empty() {
                out.serialize_entry(name, &group)?;
            }
        }
        if !self.locations.is_empty() {
            out.serialize_entry("locations", &self.locations)?;
        }
        out.end()
    }
}

macro_rules! bodies {
    ($($name:ident: $kind:ident),*) => {
        $(pub fn $name(&self) -> impl Iterator<Item = (&Record, &$kind)> {
            self.records.values().filter_map(|r| match &r.body {
                Body::$kind(x) => Some((r, x)),
                _ => None,
            })
        })*
    };
}

/// Each iterator is in ID order.
impl Snapshot {
    bodies!(edges: Edge, deliveries: Delivery, beliefs: Belief, reader_assertions: Reader, signals: Signal,
        sayings: Saying, events: Event, threads: Thread, parts: Part, voices: Voice, images: Image,
        problems: Problem, plays: Play, schemes: Scheme, parallels: Parallel, wants: Want, expectations: Expectation);

    /// Reader disclosures with a known page, waiting for the target too.
    pub(crate) fn disclosures(&self) -> impl Iterator<Item = (&Record, &Reader, i64)> {
        self.reader_assertions().filter_map(|(r, x)| {
            let target = self.get(&x.target)?;
            if x.exposure == Exposure::Withheld
                || x.revealed_at_page.is_none()
                || (r.frame_id.is_some() && r.frame_id != target.frame_id)
            {
                return None;
            }
            let page = r.placed_page(|_| Floors::of(target, &self.records).page)?;
            Some((r, x, page))
        })
    }

    pub fn nodes(&self) -> impl Iterator<Item = &Record> {
        self.records.values().filter(|r| r.is_node())
    }
    pub fn get(&self, id: &str) -> Option<&Record> {
        self.records.get(id)
    }
    pub fn node(&self, id: &str) -> Option<&Record> {
        self.get(id).filter(|r| r.is_node())
    }
    pub fn event(&self, id: &str) -> Option<&Event> {
        match &self.get(id)?.body {
            Body::Event(e) => Some(e),
            _ => None,
        }
    }
    pub fn edge(&self, id: &str) -> Option<&Edge> {
        match &self.get(id)?.body {
            Body::Edge(e) => Some(e),
            _ => None,
        }
    }
}

impl Record {
    /// What must have happened before this record can hold.
    fn rests_on(&self) -> impl Iterator<Item = &str> {
        let refs = match &self.body {
            Body::Thread(t) => [t.setup_event_id.as_deref(), None, None],
            Body::Delivery(d) => [d.event_id.as_deref(), None, None],
            Body::Saying(s) => [
                s.event_id.as_deref(),
                s.target.as_deref().filter(|t| t.starts_with('^')),
                None,
            ],
            Body::Play(p) => [
                Some(p.what.as_str()),
                Some(p.scheme.as_str()),
                p.storyline.as_deref(),
            ],
            Body::Edge(e)
                if matches!(
                    e.rel,
                    Rel::Evokes | Rel::Needs | Rel::Advances | Rel::Grants | Rel::Costs | Rel::Ends
                ) =>
            {
                [Some(e.src.as_str()), None, None]
            }
            Body::Belief(b) => [
                b.source_event.as_deref(),
                b.delivery_id.as_deref(),
                (b.acquisition == Acquisition::Observed).then_some(b.target.as_str()),
            ],
            _ => [None; 3],
        };
        let causes: &[String] = match &self.body {
            Body::Expectation(x) => &x.because_of,
            _ => &[],
        };
        let step = match &self.body {
            Body::Edge(e) if e.annotated() => Some(e),
            _ => None,
        };
        let parallel = match &self.body {
            Body::Parallel(p) => Some(p),
            _ => None,
        };
        refs.into_iter()
            .flatten()
            .chain(causes.iter().map(String::as_str))
            .chain(
                step.into_iter()
                    .flat_map(|e| std::iter::once(e.src.as_str()).chain(e.dst.iter())),
            )
            .chain(
                parallel
                    .into_iter()
                    .flat_map(|p| p.pieces().chain(p.refs().map(|(_, id)| id))),
            )
    }

    /// Explicit page on the record body itself, ignoring `valid_from_page`.
    pub fn body_page(&self) -> Option<i64> {
        match &self.body {
            Body::Event(e) => e.t_page,
            Body::Part(p) => p.from_page,
            Body::Signal(s) => s.t_page,
            Body::Saying(s) => s.t_page,
            Body::Reader(r) => r.revealed_at_page,
            _ => None,
        }
    }

    /// Explicit page and story time on this record itself (without walking what it rests on).
    pub fn own_dates(&self) -> Floors {
        let story = match &self.body {
            Body::Event(e) => e.t_story,
            Body::Signal(s) => s.t_story,
            Body::Saying(s) => s.t_story,
            Body::Delivery(d) => d.t_story,
            _ => None,
        };
        Floors {
            page: self.valid_from_page.max(self.body_page()),
            story: self.valid_from_story.max(story),
        }
    }

    /// Explicit page on this record, waiting for its target when it is a Reader assertion.
    pub(crate) fn placed_page(&self, target_page: impl FnOnce(&str) -> Option<i64>) -> Option<i64> {
        let page = self.own_dates().page?;
        match &self.body {
            Body::Reader(x) => Some(page).max(target_page(&x.target)),
            _ => Some(page),
        }
    }
}

/// The first page and story time a record can be known at: the latest of its own dates and of those of
/// everything it rests on. `None` where nothing is dated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Floors {
    pub page: Option<i64>,
    pub story: Option<i64>,
}

impl Floors {
    /// `records` must hold superseded ones too, since evidence for a memory may have been replaced.
    pub fn of(rec: &Record, records: &Records) -> Self {
        Self::from_lookup(rec, |id| records.get(id))
    }

    pub(crate) fn from_lookup<'a>(
        rec: &'a Record,
        get: impl Fn(&str) -> Option<&'a Record>,
    ) -> Self {
        let mut floors = Floors::default();
        let mut seen = HashSet::from([rec.id.as_str()]);
        let mut queue = vec![rec];
        while let Some(r) = queue.pop() {
            let own = r.own_dates();
            floors.page = floors.page.max(own.page);
            // The enclosing telling gates entry in Cut, but supplies neither clock.
            if r.frame_id == rec.frame_id {
                floors.story = floors.story.max(own.story);
            }
            queue.extend(r.rests_on().filter_map(&get).filter(|r| seen.insert(&r.id)));
        }
        floors
    }
}

/// When each record of a snapshot can first be known. The dates may come from records it leaves out.
pub type Dates = BTreeMap<String, Floors>;

pub(crate) fn load(maps: &RawKbMaps) -> Result<Records, ProjectionError> {
    let mut records = Records::new();
    for (map, entries) in maps.maps() {
        for (id, json) in entries {
            let unreadable = |problem| ProjectionError::Unreadable {
                id: id.clone(),
                problem,
            };
            let record = Record::parse(map, id, json).map_err(unreadable)?;
            if records.insert(id.clone(), record).is_some() {
                return Err(unreadable("its ID is used in two maps".into()));
            }
        }
    }
    Ok(records)
}

struct Cut<'a> {
    records: &'a Records,
    q: &'a QueryContext,
    statuses: Vec<Status>,
    replaced: HashSet<&'a str>,
    history: bool,
}

impl<'a> Cut<'a> {
    fn new(records: &'a Records, q: &'a QueryContext, history: bool) -> Self {
        Self::build(records, q, history, false)
    }

    fn build(records: &'a Records, q: &'a QueryContext, history: bool, story_only: bool) -> Self {
        let mut statuses = vec![Status::Committed];
        statuses.extend(q.include_hypothetical.then_some(Status::Hypothetical));
        statuses.extend((!q.canon_only).then_some(Status::Tentative));
        let mut cut = Self {
            records,
            q,
            statuses,
            replaced: HashSet::new(),
            history,
        };
        if !q.include_superseded {
            cut.replaced = records
                .values()
                .filter_map(|r| {
                    let old = r.supersedes.as_deref()?;
                    if !cut.statuses.contains(&r.canon_status)
                        // Inside a tale a hidden outer claim cannot close the door.
                        || (story_only && !matches!(&r.body, Body::Event(e) if e.teller.is_some()))
                    {
                        return None;
                    }
                    // A line on a later page cannot remove something from this page.
                    if story_only || matches!(r.body, Body::Saying(_)) {
                        let at = cut.visible(r)?;
                        if q.as_of_story.is_some()
                            && at.story.is_none()
                            && !q.include_undated_reveals
                        {
                            return None;
                        }
                    }
                    Some(old)
                })
                .collect();
        }
        // A replacement that was set aside hides nothing.
        cut.statuses
            .extend(q.include_shelved.then_some(Status::Shelved));
        cut.statuses
            .extend(q.include_rejected.then_some(Status::Rejected));
        cut
    }

    /// A page cutoff cannot tell whether something with no page has happened yet.
    fn unplaced(&self, r: &Record) -> bool {
        matches!(
            r.body,
            Body::Event(_) | Body::Reader(_) | Body::Signal(_) | Body::Saying(_)
        ) && self.q.as_of_page.is_some()
            && !self.q.include_undated_reveals
            && Floors::of(r, self.records).page.is_none()
    }

    /// When the record can first be known, or `None` if this cut leaves it out.
    fn visible(&self, r: &'a Record) -> Option<Floors> {
        self.visible_in(r, &mut HashSet::new())
    }

    fn visible_in(&self, r: &'a Record, seen: &mut HashSet<&'a str>) -> Option<Floors> {
        let q = self.q;
        if self.replaced.contains(r.id.as_str()) || !self.statuses.contains(&r.canon_status) {
            return None;
        }
        // A framed record belongs to its telling's story time, never its own inner clock.
        if let Some(frame) = r.frame_id.as_deref() {
            if !seen.insert(r.id.as_str()) {
                return None;
            }
            if let Some(parent) = self.records.get(frame) {
                self.visible_in(parent, seen)?;
            }
        }
        let floors = Floors::of(r, self.records);
        // A voice is judged when the line was spoken, even if the evidence
        // has since expired. The cutoff still excludes future information.
        let historical = self.history
            && matches!(r.body, Body::Belief(_) | Body::Fact(_) | Body::Edge(_))
            || matches!(&r.body,Body::Edge(e) if matches!(e.rel,Rel::LocatedAt|Rel::Holds));
        let outside = |at: Option<i64>, from: Option<i64>, until: Option<i64>| {
            at.is_some_and(|at| {
                from.is_some_and(|t| t > at) || (!historical && until.is_some_and(|t| at >= t))
            })
        };
        if outside(q.as_of_page, floors.page, r.valid_until_page)
            || (r.frame_id.is_none() && outside(q.as_of_story, floors.story, r.valid_until_story))
            || self.unplaced(r)
        {
            return None;
        }
        if q.as_of_page.is_some()
            && matches!(&r.body, Body::Reader(x) if x.exposure == Exposure::Withheld)
        {
            return None;
        }
        // A planned Thread may still wait for its setup to be placed; evidence may not.
        if !matches!(r.body, Body::Thread(_))
            && r.rests_on()
                .filter_map(|id| self.records.get(id))
                .any(|x| self.unplaced(x))
        {
            return None;
        }
        if let Body::Belief(Belief {
            delivery_id: Some(id),
            ..
        }) = &r.body
        {
            if q.as_of_story.is_some() || q.as_of_page.is_some() {
                self.records
                    .get(id)
                    .filter(|d| matches!(d.body, Body::Delivery(_) | Body::Saying(_)))
                    .and_then(|d| self.visible(d))?;
            }
        }
        Some(floors)
    }
}

/// The telling a record belongs to. A line belongs where its event does.
pub(crate) fn frame_of<'a>(r: &'a Record, records: &'a Records) -> Option<&'a str> {
    r.frame_id.as_deref().or_else(|| match &r.body {
        Body::Saying(s) => records.get(s.event_id.as_deref()?)?.frame_id.as_deref(),
        _ => None,
    })
}

/// The tellings around a record, innermost first, or `None` if they are broken.
fn frames<'a>(r: &'a Record, records: &'a Records) -> Option<Vec<&'a str>> {
    let mut chain = Vec::new();
    let mut at = frame_of(r, records);
    while let Some(id) = at {
        if chain.contains(&id) {
            return None;
        }
        chain.push(id);
        at = records.get(id)?.frame_id.as_deref();
    }
    Some(chain)
}

/// Make a tale the whole story, before anything else reads the records.
/// From outside it, names and the outline come along, never what happened there.
pub(crate) fn enter_tale(
    records: Records,
    q: &QueryContext,
    author: bool,
) -> Result<Records, ProjectionError> {
    let Some(tale) = q.inside.as_deref().map(crate::dsl::nfc) else {
        return Ok(records);
    };
    let hidden = ProjectionError::NotFoundOrHidden;
    let Some((telling, around)) = records
        .get(&tale)
        .and_then(|r| Some((r, frames(r, &records)?)))
    else {
        return Err(hidden);
    };
    let told = QueryContext {
        as_of_story: None,
        ..q.clone()
    };
    if Cut::build(&records, &told, false, !author)
        .visible(telling)
        .is_none()
    {
        return Err(hidden);
    }
    if !matches!(&telling.body, Body::Event(e) if e.teller.is_some()) {
        return Err(if author {
            ProjectionError::Invalid(format!("inside needs an Event with a teller, not {tale}"))
        } else {
            hidden
        });
    }
    let enter = |r: &Record| {
        let chain = frames(r, &records)?;
        let mut r = r.clone();
        let depth = chain.iter().position(|id| *id == tale);
        if depth.is_none() {
            let named = matches!(
                r.body,
                Body::Char(_)
                    | Body::Place(_)
                    | Body::Object(_)
                    | Body::Group(_)
                    | Body::Voice(_)
                    | Body::Image(_)
                    | Body::Part(_)
            );
            if !named || chain.first().is_some_and(|id| !around.contains(id)) {
                return None;
            }
            r.valid_from_story = None;
            r.valid_until_story = None;
        }
        if depth.is_none_or(|n| n == 0) {
            r.frame_id = None;
            r.true_in_story = None;
        }
        Some((r.id.clone(), r))
    };
    Ok(records.values().filter_map(enter).collect())
}

pub(crate) fn cut(records: &Records, q: &QueryContext) -> (Snapshot, Dates) {
    cut_records(records, q, false)
}

pub(crate) fn cut_records(records: &Records, q: &QueryContext, latest: bool) -> (Snapshot, Dates) {
    let (mut snap, mut dates) = raw_cut(records, q, false);
    let current = latest || q.as_of_story.is_some() || q.as_of_page.is_some();
    let (places, past, tentative) = snap.positions(snap.edges(), q, current);
    snap.locations = places;
    snap.tentative_locations = tentative;
    for id in past {
        snap.records.remove(&id);
        dates.remove(&id);
    }
    (snap, dates)
}

/// Retain all positions until the viewer's evidence has been selected.
pub(crate) fn raw_cut(records: &Records, q: &QueryContext, history: bool) -> (Snapshot, Dates) {
    let cut = Cut::new(records, q, history);
    let mut snap = Snapshot::default();
    let mut dates = Dates::new();
    for (id, r) in records {
        if let Some(floors) = cut.visible(r) {
            let shown = match q.max_content_rating {
                Some(ceiling) => redact_for_rating(r, ceiling),
                None => r.clone(),
            };
            snap.records.insert(id.clone(), shown);
            dates.insert(id.clone(), floors);
        }
    }
    (snap, dates)
}

/// The records that hold at `q`.
pub fn snapshot(maps: &RawKbMaps, q: &QueryContext) -> Result<Snapshot, ProjectionError> {
    Ok(dated_snapshot(maps, q)?.0)
}

pub fn dated_snapshot(
    maps: &RawKbMaps,
    q: &QueryContext,
) -> Result<(Snapshot, Dates), ProjectionError> {
    let records = enter_tale(load(maps)?, q, true)?;
    Ok(cut(&records, q))
}
