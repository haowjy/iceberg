//! What an author, a character or a reader may see.
//!
//! The permission filter runs before anything counts, ranks or truncates records, and no surviving record keeps a
//! reference to a hidden one.
use super::*;
use crate::dsl::nfc;
use crate::schema::*;
use crate::snapshot::{cut, load, raw_cut};
use serde_json::Value;
use std::collections::VecDeque;

/// Matches in one page of a search.
pub const PAGE_SIZE: usize = 15;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectionMode {
    #[default]
    Author,
    Pov,
    Reader,
}

impl ProjectionMode {
    /// Only advertise kinds that can occur in this view.
    pub fn record_kinds(self) -> Vec<&'static str> {
        let (nodes, assertions) = match self {
            Self::Author => (NODE_KINDS, ASSERTION_KINDS),
            Self::Pov => (
                PUBLIC_NODE_KINDS,
                &["Edge", "Delivery", "Belief", "Saying"][..],
            ),
            Self::Reader => (
                PUBLIC_NODE_KINDS,
                &["Edge", "Reader", "Signal", "Saying"][..],
            ),
        };
        [nodes, assertions].concat()
    }
}

/// Who is looking, and from where in the story.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionKey {
    pub mode: ProjectionMode,
    pub pov_char_id: Option<String>,
    pub as_of_story: Option<i64>,
    pub as_of_page: Option<i64>,
    #[serde(default)]
    pub canon_only: bool,
    #[serde(default)]
    pub include_undated_reveals: bool,
    /// Reader mode only: quote the records dated on or before the page.
    #[serde(default)]
    pub include_quotes: bool,
    pub max_content_rating: Option<ContentRating>,
    /// Framed tale (an Event with a `teller`) to read from inside.
    #[serde(default)]
    pub inside: Option<String>,
}

impl ProjectionKey {
    pub fn new(mode: ProjectionMode) -> Self {
        Self {
            mode,
            pov_char_id: None,
            as_of_story: None,
            as_of_page: None,
            canon_only: false,
            include_undated_reveals: false,
            include_quotes: false,
            max_content_rating: None,
            inside: None,
        }
    }
    pub fn author() -> Self {
        Self::new(ProjectionMode::Author)
    }
    pub fn pov(char_id: &str) -> Self {
        Self {
            pov_char_id: Some(char_id.into()),
            ..Self::new(ProjectionMode::Pov)
        }
    }
    pub fn reader(page: i64) -> Self {
        Self {
            as_of_page: Some(page),
            ..Self::new(ProjectionMode::Reader)
        }
    }

    /// Whether its fields go together. Every read through a key checks it first.
    pub fn check(&self) -> Result<(), ProjectionError> {
        let problem = if self.pov_char_id.is_some() != (self.mode == ProjectionMode::Pov) {
            "pov_char_id is required in pov mode and must be left out otherwise"
        } else if self.mode == ProjectionMode::Reader && self.as_of_page.is_none() {
            "PROJECTION_CURSOR_REQUIRED: reader mode requires as_of_page"
        } else if self.include_quotes && self.mode != ProjectionMode::Reader {
            "include_quotes is for reader mode only: author views always quote, pov views never do"
        } else {
            return Ok(());
        };
        Err(ProjectionError::Invalid(problem.into()))
    }

    pub(crate) fn query(&self) -> QueryContext {
        QueryContext {
            as_of_story: self.as_of_story,
            as_of_page: self.as_of_page,
            canon_only: self.canon_only,
            include_undated_reveals: self.include_undated_reveals,
            max_content_rating: self.max_content_rating,
            inside: self.inside.clone(),
            ..Default::default()
        }
    }
}

pub(crate) fn check_limit(limit: usize) -> Result<(), ProjectionError> {
    if limit > 0 {
        return Ok(());
    }
    Err(ProjectionError::Invalid("limit must be positive".into()))
}

/// Exactly what `key` may see.
pub fn project_snapshot(
    maps: &RawKbMaps,
    key: &ProjectionKey,
) -> Result<Snapshot, ProjectionError> {
    project(maps, key, &[])
}

/// Placeholder speaker in a reader view when a narrator Voice speaks, so no Voice ID leaks.
pub const NARRATOR_SPEAKER: &str = "narrator";

/// `scene` holds the entities that a caller places in front of a character.
fn project(
    maps: &RawKbMaps,
    key: &ProjectionKey,
    scene: &[&str],
) -> Result<Snapshot, ProjectionError> {
    key.check()?;
    let mut q = key.query();
    let records = load(maps).map_err(|error| {
        if key.mode == ProjectionMode::Author {
            error
        } else {
            ProjectionError::Invalid("The story cannot be read right now".into())
        }
    })?;
    let mut records = crate::snapshot::enter_tale(records, &q, key.mode == ProjectionMode::Author)?;
    if key.mode != ProjectionMode::Author {
        keep_story(&mut records, key);
    }
    // A hidden replacement must not erase a visible record. Establish
    // the audience first, then apply only replacements that stay visible.
    q.include_superseded = key.mode != ProjectionMode::Author;
    let mut view = project_cut(&records, key, scene, q.clone())?;
    if q.include_superseded && records.values().any(|r| r.supersedes.is_some()) {
        q.include_superseded = false;
        loop {
            for r in records.values_mut() {
                if r.supersedes.is_some() && view.get(&r.id).is_none() {
                    r.supersedes = None;
                }
            }
            view = project_cut(&records, key, scene, q.clone())?;
            if !records
                .values()
                .any(|r| r.supersedes.is_some() && view.get(&r.id).is_none())
            {
                break;
            }
        }
    }
    Ok(view)
}

fn project_cut(
    records: &Records,
    key: &ProjectionKey,
    scene: &[&str],
    mut q: QueryContext,
) -> Result<Snapshot, ProjectionError> {
    if key.mode == ProjectionMode::Author {
        return Ok(cut(records, &q).0);
    }
    let (mut snap, dates) = raw_cut(records, &q, false);
    match (key.mode, &key.pov_char_id, key.as_of_page) {
        (ProjectionMode::Pov, Some(pov), _) => project_pov(
            &snap,
            &nfc(pov),
            scene,
            &undated_ids(&snap, &dates, &q, true),
            &q,
        ),
        (ProjectionMode::Reader, _, Some(page)) => {
            // A reader follows the pages, so what has a page needs no story time.
            q.as_of_story = None;
            mask_unrecognized(&mut snap, page);
            Ok(project_reader(
                &snap,
                page,
                &undated_ids(&snap, &dates, &q, false),
                key,
            ))
        }
        _ => unreachable!(),
    }
}

type Ids<'a> = HashSet<&'a str>;
pub(crate) type Links<'a> = HashMap<&'a str, BTreeSet<&'a str>>;

/// What is only for the author, and every claim about it.
pub(crate) fn author_ids(records: &Records) -> HashSet<String> {
    let mut hidden = HashSet::new();
    exclude_claims(records, &mut hidden);
    hidden
}

fn exclude_claims(records: &Records, hidden: &mut HashSet<String>) {
    let mut claims: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut editorial_claims: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut ed: HashSet<&str> = HashSet::new();
    for r in records.values() {
        if r.is_editorial() {
            ed.insert(&r.id);
        }
        if r.is_author_only() {
            hidden.insert(r.id.clone());
        }
        let mut add = |id| claims.entry(id).or_default().push(r.id.as_str());
        match &r.body {
            Body::Edge(e) => {
                // Even an explicitly public cause or obstacle is part of the author's
                // plan when it connects a want to the story.
                for end in std::iter::once(e.src.as_str()).chain(e.dst.iter()) {
                    if matches!(records.get(end).map(|r| &r.body), Some(Body::Want(_))) {
                        ed.insert(&r.id);
                    }
                    add(end);
                }
            }
            Body::Reader(x) => add(&x.target),
            Body::Belief(b) => {
                add(&b.target);
                for id in [&b.delivery_id, &b.source_event].into_iter().flatten() {
                    add(id);
                }
            }
            Body::Delivery(d) => {
                for id in [&d.fact_id, &d.event_id].into_iter().flatten() {
                    add(id);
                }
            }
            Body::Thread(t) => t.setup_event_id.as_deref().into_iter().for_each(add),
            Body::Signal(s) => s.target.as_deref().into_iter().for_each(add),
            // A line about an editorial note (or a claim about one) is private too,
            // even its words. A line about an Image can be heard without the Image's name.
            Body::Saying(s) => {
                for id in [
                    Some(&s.speaker),
                    s.target.as_ref(),
                    s.liken_as.as_ref(),
                    s.event_id.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    editorial_claims.entry(id.as_str()).or_default().push(&r.id);
                }
            }
            _ => {}
        }
    }
    let mut pending: Vec<&str> = ed.iter().copied().collect();
    while let Some(id) = pending.pop() {
        for &claim in claims
            .get(id)
            .into_iter()
            .flatten()
            .chain(editorial_claims.get(id).into_iter().flatten())
        {
            if ed.insert(claim) {
                pending.push(claim);
            }
        }
    }
    hidden.extend(ed.into_iter().map(str::to_owned));
    let mut pending: Vec<_> = hidden.iter().cloned().collect();
    while let Some(id) = pending.pop() {
        for &claim in claims.get(id.as_str()).into_iter().flatten() {
            if hidden.insert(claim.into()) {
                pending.push(claim.into());
            }
        }
    }
}

/// Remove private material before replacements, dates and reachability can depend on it.
fn keep_story(records: &mut Records, key: &ProjectionKey) {
    let mut hidden = HashSet::new();
    let pov = key.pov_char_id.as_deref().map(nfc);
    let mut narration = Vec::new();
    let mut voice_tellings = Vec::new();
    for r in records.values() {
        match &r.body {
            Body::Saying(s) => {
                let speaker = records.get(&s.speaker).map(|r| &r.body);
                let in_frame = r.frame_id.is_some()
                    || s.event_id
                        .as_deref()
                        .and_then(|id| records.get(id))
                        .is_some_and(|e| e.frame_id.is_some());
                let audible = match &pov {
                    Some(_) if in_frame => !s.private && matches!(speaker, Some(Body::Char(_))),
                    Some(who) => s.speaker == *who || s.heard_by(who, |id| records.get(id)),
                    None => matches!(speaker, Some(Body::Char(_) | Body::Voice(_))),
                };
                if !audible {
                    hidden.insert(r.id.clone());
                } else if matches!(speaker, Some(Body::Voice(_))) {
                    narration.push(r.id.clone());
                }
            }
            Body::Event(e)
                if e.teller
                    .as_deref()
                    .and_then(|id| records.get(id))
                    .is_some_and(|r| matches!(r.body, Body::Voice(_))) =>
            {
                voice_tellings.push(r.id.clone());
            }
            _ => {}
        }
    }
    exclude_claims(records, &mut hidden);
    records.retain(|id, _| !hidden.contains(id));
    for id in narration {
        if let Some(Record {
            body: Body::Saying(s),
            ..
        }) = records.get_mut(&id)
        {
            s.speaker = NARRATOR_SPEAKER.into();
        }
    }
    for id in voice_tellings {
        if let Some(Record {
            body: Body::Event(e),
            ..
        }) = records.get_mut(&id)
        {
            e.teller = pov.is_none().then(|| NARRATOR_SPEAKER.into());
        }
    }
}

/// What may lie ahead of a cutoff for all anyone wrote down. Something dated must vouch for it.
fn undated_ids<'a>(snap: &'a Snapshot, dates: &Dates, q: &QueryContext, for_pov: bool) -> Ids<'a> {
    if q.include_undated_reveals {
        return Ids::new();
    }
    // Being somewhere or holding something is proof of what was seen, so it always needs a date.
    let lasting =
        |e: &Edge| geography(e) || for_pov && !matches!(e.rel, Rel::LocatedAt | Rel::Holds);
    let timeless = |r: &Record| match &r.body {
        // Inside a telling, undated names enter only through a dated
        // record that mentions them. Outer entities likewise need a link.
        Body::Char(_) | Body::Place(_) | Body::Object(_) | Body::Group(_) => r.frame_id.is_none(),
        Body::Fact(_) | Body::Constraint(_) => r.visibility() == Some(Visibility::Common),
        Body::Want(_) => {
            r.frame_id.is_none() && r.valid_from_story.is_none() && r.valid_from_page.is_none()
        }
        _ => false,
    };
    snap.records
        .values()
        .filter(|r| !timeless(r))
        .filter(|r| {
            let at = dates[&r.id];
            // What someone knew from the start has no date to give.
            if matches!(&r.body, Body::Belief(b) if b.acquisition == Acquisition::Initial)
                && at.page.is_none()
                && at.story.is_none()
            {
                return false;
            }
            let unjudged = (q.as_of_page.is_some() && at.page.is_none())
                || (r.frame_id.is_none() && q.as_of_story.is_some() && at.story.is_none());
            // No date means always, and either date is enough to judge one that has some.
            if matches!(&r.body, Body::Edge(e) if r.frame_id.is_none() && lasting(e)) {
                let judged = (q.as_of_page.is_some() && at.page.is_some())
                    || (q.as_of_story.is_some() && at.story.is_some());
                return unjudged && !judged && (at.page.is_some() || at.story.is_some());
            }
            unjudged
        })
        .map(|r| r.id.as_str())
        .collect()
}

fn is_private(e: &Edge) -> bool {
    (e.rel == Rel::MemberOf && e.flag("covert"))
        || e.props.get("public").is_some_and(|v| v == false)
}

fn is_entity(r: &Record) -> bool {
    match &r.body {
        Body::Char(_) | Body::Place(_) | Body::Group(_) => true,
        Body::Object(o) => !o.concealed,
        _ => false,
    }
}

fn event_names(e: &Event) -> impl Iterator<Item = &str> {
    e.present_chars()
        .filter(|&id| id != NARRATOR_SPEAKER)
        .chain(e.location_id.as_deref())
        .chain(e.mentions.iter().map(String::as_str))
}

/// A remembered meeting vouches for a position or a possession only
/// if it held then. Prefer story time when the two records share it.
fn during(r: &Record, ends: (Option<i64>, Option<i64>), event: &Event) -> bool {
    let active = |t, start: Option<i64>, end: Option<i64>| {
        start.is_none_or(|s| s <= t) && end.is_none_or(|e| t < e)
    };
    if let Some(t) = event
        .t_story
        .filter(|_| r.valid_from_story.is_some() || ends.0.is_some())
    {
        return active(t, r.valid_from_story, ends.0);
    }
    if let Some(p) = event
        .t_page
        .filter(|_| r.valid_from_page.is_some() || ends.1.is_some())
    {
        return active(p, r.valid_from_page, ends.1);
    }
    r.valid_from_story.is_none() && r.valid_from_page.is_none()
}

fn spans_overlap(
    a: &Record,
    a_end: (Option<i64>, Option<i64>),
    b: &Record,
    b_end: (Option<i64>, Option<i64>),
) -> bool {
    let hit = |x: (Option<i64>, Option<i64>), y: (Option<i64>, Option<i64>)| !matches!((x.0.max(y.0), [x.1, y.1].into_iter().flatten().min()), (Some(s), Some(e)) if s >= e);
    let a_s = (a.valid_from_story, a_end.0);
    let b_s = (b.valid_from_story, b_end.0);
    if (a_s.0.is_some() || a_s.1.is_some()) && (b_s.0.is_some() || b_s.1.is_some()) {
        hit(a_s, b_s)
    } else {
        hit(a_s, b_s) && hit((a.valid_from_page, a_end.1), (b.valid_from_page, b_end.1))
    }
}

fn geography(e: &Edge) -> bool {
    matches!(
        e.rel,
        Rel::ConnectedTo | Rel::SightlineTo | Rel::SoundBleedsTo
    )
}

fn common(e: &Edge) -> bool {
    !is_private(e) && (e.flag("public") || geography(e))
}

#[derive(Default)]
struct Framed<'a> {
    nodes: Ids<'a>,
    refs: Ids<'a>,
    edges: Vec<(&'a Record, &'a Edge)>,
    sayings: Vec<(&'a Record, &'a Saying)>,
    signals: Vec<(&'a Record, Option<&'a str>)>,
}

/// Records inside tellings already visible in `roots` (transitively for nested tales).
/// Referenced real-world entities are returned in `refs` as node-only context so no unreached real-world edges leak.
fn framed_contents<'a>(
    snap: &'a Snapshot,
    roots: &Ids<'a>,
    dated: impl Fn(&Record) -> bool,
    node_ok: impl Fn(&'a Record) -> bool,
    edge_ok: impl Fn(&'a Record, &'a Edge) -> bool,
) -> Framed<'a> {
    let mut by_frame: HashMap<&'a str, Vec<&'a Record>> = HashMap::new();
    for r in snap.records.values() {
        if let Some(frame) = frame_of(r, &snap.records) {
            by_frame.entry(frame).or_default().push(r);
        }
    }
    if by_frame.is_empty() {
        return Framed::default();
    }
    let mut open = Ids::new();
    let mut queue = VecDeque::new();
    for &id in roots {
        if matches!(snap.get(id).map(|r| &r.body), Some(Body::Event(_)))
            && by_frame.contains_key(id)
            && open.insert(id)
        {
            queue.push_back(id);
        }
    }
    let mut out = Framed::default();
    while let Some(frame) = queue.pop_front() {
        for &r in by_frame.get(frame).into_iter().flatten() {
            if !dated(r) {
                continue;
            }
            if r.is_node() {
                if node_ok(r) {
                    out.nodes.insert(&r.id);
                    if matches!(r.body, Body::Event(_))
                        && by_frame.contains_key(r.id.as_str())
                        && open.insert(&r.id)
                    {
                        queue.push_back(&r.id);
                    }
                }
            } else {
                match &r.body {
                    Body::Edge(e) if edge_ok(r, e) => out.edges.push((r, e)),
                    Body::Saying(s) => out.sayings.push((r, s)),
                    Body::Signal(s) if !s.secret => out.signals.push((r, s.target.as_deref())),
                    _ => {}
                }
            }
        }
    }
    let available = |id: &str| {
        snap.get(id).is_some_and(|r| {
            is_entity(r)
                && r.frame_id
                    .as_deref()
                    .is_none_or(|frame| open.contains(frame))
        })
    };
    let mut add_ref = |id: &str| {
        if id != NARRATOR_SPEAKER && !roots.contains(id) && !out.nodes.contains(id) && available(id)
        {
            out.refs.insert(&snap.records[id].id);
        }
    };
    for &id in &out.nodes {
        match &snap.records[id].body {
            Body::Event(e) => event_names(e).for_each(&mut add_ref),
            Body::Place(p) => {
                if let Some(parent) = p.parent_place_id.as_deref() {
                    add_ref(parent);
                }
            }
            _ => {}
        }
    }
    let ok_end = |id: &str| roots.contains(id) || out.nodes.contains(id) || available(id);
    for (_, e) in &out.edges {
        if ok_end(&e.src) && e.dst.iter().all(ok_end) {
            add_ref(&e.src);
            e.dst.iter().for_each(&mut add_ref);
        }
    }
    for (_, s) in &out.sayings {
        if s.speaker != NARRATOR_SPEAKER && !ok_end(&s.speaker) {
            continue;
        }
        if s.words.trim().is_empty()
            && !s
                .open_target()
                .is_some_and(|t| roots.contains(t.as_str()) || out.nodes.contains(t.as_str()))
        {
            continue;
        }
        add_ref(&s.speaker);
        for to in &s.to {
            add_ref(to);
        }
    }
    out
}

/// What character `pov` may see.
///
/// A Fact, Constraint or Thread needs a reason to be here: it is common, they know it, or it is theirs to guess at.
fn project_pov(
    snap: &Snapshot,
    pov: &str,
    scene: &[&str],
    undated: &Ids,
    q: &QueryContext,
) -> Result<Snapshot, ProjectionError> {
    use Epistemic::*;
    if !matches!(snap.get(pov), Some(r) if matches!(r.body, Body::Char(_))) {
        return Err(ProjectionError::NotFoundOrHidden);
    }
    let dated = |r: &Record| !undated.contains(r.id.as_str());
    // Being unaware or misremembering is the author's verdict, which the character cannot be told.
    let beliefs: Vec<_> = snap
        .beliefs()
        .filter(|(r, b)| {
            if r.frame_id.is_some()
                || b.holder != pov
                || !dated(r)
                || matches!(b.epistemic_state, Unaware | Misremembers)
            {
                return false;
            }
            // A file can be read before check has caught a bad citation. Never let a
            // missing, unheard or unrelated Saying unlock the target in the meantime.
            let Some(target) = snap.get(&b.target) else {
                return false;
            };
            let secret = target.secret_fact_or_rule();
            let Some(id) = &b.delivery_id else {
                return !secret
                    || (target.frame_id.is_none()
                        && !matches!(b.acquisition, Acquisition::ToldBy | Acquisition::LiedTo));
            };
            let Some(source) = snap.get(id) else {
                return false;
            };
            match &source.body {
                Body::Saying(s) => dated(source) && s.authorizes(source, r, b, |id| snap.get(id)),
                Body::Delivery(d) => {
                    source.frame_id.is_none()
                        && target.frame_id.is_none()
                        && d.authorizes(b, secret, matches!(target.body, Body::Event(_)))
                }
                _ => false,
            }
        })
        .collect();
    // Thinking something untrue gives no access to the record that says it is true.
    let factual = || {
        beliefs
            .iter()
            .map(|(_, b)| *b)
            .filter(|b| b.modality == Modality::Factual && b.epistemic_state != BelievesFalse)
    };
    let targets = |sure: bool| -> Ids {
        factual()
            .filter(|b| (b.epistemic_state == KnowsTrue) == sure)
            .map(|b| b.target.as_str())
            .collect()
    };
    let (known, guessed) = (targets(true), targets(false));
    let want_known =
        |r: &Record, w: &Want| known.contains(r.id.as_str()) || dated(r) && w.known_to(pov);
    let deliveries: Vec<_> = snap
        .deliveries()
        .filter(|(r, d)| r.frame_id.is_none() && d.recipient_id == pov && dated(r))
        .collect();
    let sayings: Vec<_> = snap
        .sayings()
        .filter(|(r, s)| {
            frame_of(r, &snap.records).is_none()
                && dated(r)
                && (s.speaker == pov || s.heard_by(pov, |id| snap.get(id)))
        })
        .collect();
    let heard: Ids = sayings
        .iter()
        .filter_map(|(_, s)| {
            let target = snap.get(s.target.as_deref()?)?;
            (s.speaker != pov
                && snap.get(&s.speaker).is_some_and(|r| r.frame_id.is_none())
                && matches!(target.body, Body::Fact(_) | Body::Constraint(_))
                && s.tells_from(target, |id| snap.get(id)))
            .then_some(target.id.as_str())
        })
        .collect();

    let grasped = |r: &Record| {
        let id = r.id.as_str();
        r.frame_id.is_none()
            && (known.contains(id)
                || match r.visibility() {
                    Some(Visibility::Common) => !matches!(r.body, Body::Thread(_)) || dated(r),
                    Some(Visibility::Local) => guessed.contains(id),
                    _ => false,
                })
    };
    let mut witnessed: Ids = deliveries
        .iter()
        .filter(|(_, d)| {
            d.channel == Channel::VisualAction
                && d.fact_id
                    .as_deref()
                    .is_none_or(|id| snap.get(id).is_some_and(grasped))
        })
        .filter_map(|(_, d)| d.event_id.as_deref())
        .collect();
    // Only direct observations add witnesses here. A delivery grants exactly
    // the access of its channel above, even when a belief cites it.
    for b in factual().filter(|b| b.acquisition == Acquisition::Observed && b.delivery_id.is_none())
    {
        if snap
            .get(&b.target)
            .is_some_and(|r| r.frame_id.is_some() || r.visibility().is_some() && !grasped(r))
        {
            continue;
        }
        witnessed.insert(&b.target);
        witnessed.extend(b.source_event.as_deref());
    }
    let dated_edges: Vec<_> = snap
        .edges()
        .filter(|(r, _)| r.frame_id.is_none() && (dated(r) || known.contains(r.id.as_str())))
        .collect();
    let held: Ids = dated_edges
        .iter()
        .filter(|(_, e)| e.rel == Rel::Holds && e.src == pov)
        .map(|(_, e)| e.dst.first())
        .collect();

    let permitted = |r: &Record| match &r.body {
        Body::Fact(_) | Body::Constraint(_) | Body::Thread(_) => grasped(r),
        Body::Want(w) => want_known(r, w),
        Body::Object(o) => {
            let id = r.id.as_str();
            !o.concealed || held.contains(id) || known.contains(id)
        }
        Body::Event(e) => {
            witnessed.contains(r.id.as_str()) || (dated(r) && e.present_chars().any(|c| c == pov))
        }
        _ => true,
    };
    let allowed: Ids = snap
        .nodes()
        .filter(|r| r.frame_id.is_none() && permitted(r))
        .map(|r| r.id.as_str())
        .collect();
    let meetings: Vec<_> = snap
        .events()
        .filter(|(r, e)| allowed.contains(r.id.as_str()) && e.witnesses_char(pov))
        .map(|(_, e)| e)
        .collect();
    // A road into the room does not put us there. Even without a
    // cutoff, two visits to it must overlap on the story clock.
    let locations: Vec<_> = dated_edges
        .iter()
        .copied()
        .filter(|(r, e)| {
            e.rel == Rel::LocatedAt
                && allowed.contains(e.dst.first())
                && allowed.contains(e.src.as_str())
                && (e.src == pov || known.contains(r.id.as_str()) || !is_private(e))
        })
        .collect();
    // Inferred ends for witnessing only: an unseen departure stops a visit
    // from overlapping later scenes, without ever marking the returned record.
    let world_moves = crate::positions::Moves::new(
        snap.events()
            .filter(|(r, _)| r.frame_id.is_none() && (allowed.contains(r.id.as_str()) || dated(r)))
            .map(|(r, _)| r)
            .chain(
                dated_edges
                    .iter()
                    .filter(|(_, e)| matches!(e.rel, Rel::LocatedAt | Rel::Holds))
                    .map(|(r, _)| *r),
            ),
        |id| snap.get(id),
    );
    let ends = world_moves.ends();
    let end_of = |r: &Record| {
        ends.get(r.id.as_str())
            .copied()
            .unwrap_or((r.valid_until_story, r.valid_until_page))
    };
    let overlaps = |a: &Record, b: &Record| spans_overlap(a, end_of(a), b, end_of(b));
    let visits: Vec<_> = locations
        .iter()
        .filter(|(_, e)| e.src == pov)
        .map(|(r, e)| (e.dst.first(), *r))
        .collect();
    let same_place = |position: &Record, place: &str, possession: &Record| {
        visits.iter().any(|(at, ours)| {
            *at == place
                && overlaps(ours, position)
                && overlaps(ours, possession)
                && overlaps(position, possession)
        }) || meetings.iter().any(|m| {
            m.location_id.as_deref() == Some(place)
                && during(position, end_of(position), m)
                && during(possession, end_of(possession), m)
        })
    };
    let permitted_edge = |r: &Record, e: &Edge| {
        use Rel::*;
        if known.contains(r.id.as_str()) || common(e) {
            return true;
        }
        if e.src == pov
            && matches!(
                e.rel,
                LocatedAt | Holds | Controls | RelatesTo | MemberOf | BoundBy | Violates
            )
        {
            return true;
        }
        if is_private(e) {
            return false;
        }
        match e.rel {
            LocatedAt => same_place(r, e.dst.first(), r),
            Holds => {
                meetings
                    .iter()
                    .any(|m| during(r, end_of(r), m) && m.present_chars().any(|c| c == e.src))
                    || locations
                        .iter()
                        .any(|(p, at)| at.src == e.src && same_place(p, at.dst.first(), r))
            }
            _ => false,
        }
    };

    // Admit links before walking them. Neither end of an ineligible link
    // can introduce an entity, even when the other end is already known.
    let mut links = Links::new();
    let mut roots: BTreeSet<&str> = scene.iter().copied().chain([pov]).collect();
    let mut edges = Vec::new();
    for (r, e) in dated_edges {
        if !allowed.contains(e.src.as_str()) || !permitted_edge(r, e) {
            continue;
        }
        if !q.expired(r) && e.dst.iter().all(|d| allowed.contains(d)) {
            let explicit = e.flag("public") || known.contains(r.id.as_str());
            if explicit {
                roots.insert(&e.src);
            }
            // A path between known rooms cannot introduce a hidden room.
            if explicit || !geography(e) {
                for d in e.dst.iter() {
                    link(&mut links, &e.src, d);
                }
            }
        }
        edges.push((r, e));
    }
    for &id in &allowed {
        match &snap.records[id].body {
            Body::Event(e) => {
                roots.insert(id);
                links.entry(id).or_default().extend(event_names(e));
            }
            Body::Fact(_) | Body::Constraint(_) | Body::Thread(_) | Body::Want(_) => {
                roots.insert(id);
            }
            _ if known.contains(id) => {
                roots.insert(id);
            }
            Body::Place(p) => links
                .entry(id)
                .or_default()
                .extend(p.parent_place_id.as_deref()),
            _ => {}
        }
    }
    for (_, s) in &sayings {
        if !s.words.trim().is_empty() && allowed.contains(s.speaker.as_str()) {
            link(&mut links, pov, &s.speaker);
        }
    }
    let reached = distances(roots.into_iter().filter(|id| allowed.contains(id)), &links);
    let real_visible: Ids = allowed
        .iter()
        .copied()
        .filter(|id| reached.contains_key(id))
        .collect();
    let framed = framed_contents(
        snap,
        &real_visible,
        |r| dated(r) || known.contains(r.id.as_str()),
        |r| match &r.body {
            Body::Want(w) => want_known(r, w),
            _ => !is_secret(r) || known.contains(r.id.as_str()),
        },
        // Hearing a tale is like having been there: it shows who was where with what,
        // not what anyone felt or why it happened.
        |r, e| {
            known.contains(r.id.as_str())
                || common(e)
                || matches!(e.rel, Rel::LocatedAt | Rel::Holds) && !is_private(e)
        },
    );
    edges.retain(|(r, e)| {
        let known = if q.expired(r) {
            &allowed
        } else {
            &real_visible
        };
        known.contains(e.src.as_str())
            && e.dst
                .iter()
                .all(|d| d.starts_with('^') || known.contains(d))
    });
    let mut visible = real_visible;
    // A named addressee may hear just this line, outside the room.
    visible.extend(heard);
    visible.extend(&framed.nodes);
    visible.extend(&framed.refs);
    edges.extend(framed.edges);
    let mut all_sayings = sayings;
    all_sayings.extend(framed.sayings);

    let mut view = View::new(Some(pov), None);
    view.add_nodes(snap, &visible);
    view.add_edges(&edges, q);
    view.add_deliveries(&deliveries);
    view.add_sayings(&all_sayings);
    view.add_beliefs(&beliefs);
    Ok(view.snap)
}

/// What a reader who has finished `page` has been shown.
///
/// `snap` is already cut at `page`, so its reader assertions are disclosed and dated
/// (or undated when `include_undated_reveals` is set).
/// Until the reader works out who someone is, leave them out of the event and its lines.
fn mask_unrecognized(snap: &mut Snapshot, page: i64) {
    let masked: Vec<_> = snap
        .sayings()
        .filter(|(_, s)| {
            s.how == Some(SayingHow::Names) && s.recognized_at.is_some_and(|at| at > page)
        })
        .filter_map(|(r, s)| Some((r.id.clone(), s.event_id.clone()?, s.target.clone()?)))
        .collect();
    for (line, event, who) in masked {
        snap.records.retain(|_, r| match &mut r.body {
            Body::Event(e) if r.id == event => {
                for list in [
                    &mut e.actors,
                    &mut e.participants,
                    &mut e.observers,
                    &mut e.kills,
                    &mut e.posthumous_actors,
                    &mut e.mentions,
                ] {
                    list.retain(|id| *id != who);
                }
                for one in [&mut e.location_id, &mut e.teller] {
                    one.take_if(|id| *id == who);
                }
                true
            }
            Body::Saying(s) if s.event_id.as_ref() == Some(&event) => {
                s.to.retain(|id| *id != who);
                if r.id == line {
                    s.target = None;
                    s.how = None;
                }
                s.speaker != who
            }
            _ => true,
        });
    }
}

fn project_reader(snap: &Snapshot, page: i64, undated: &Ids, key: &ProjectionKey) -> Snapshot {
    let revealed: Ids = snap
        .reader_assertions()
        .filter(|(r, x)| {
            r.frame_id.is_none()
                || snap
                    .get(&x.target)
                    .is_some_and(|t| t.frame_id == r.frame_id)
        })
        .map(|(_, r)| r.target.as_str())
        .collect();
    let edge_ok = |r: &Record, e: &Edge| {
        revealed.contains(r.id.as_str()) || (!is_private(e) && !undated.contains(r.id.as_str()))
    };
    let edges: Vec<_> = snap
        .edges()
        .filter(|(r, e)| r.frame_id.is_none() && edge_ok(r, e))
        .collect();
    // The page cut has already excluded future and unplaced events.
    let on_page = |id: &str| {
        snap.get(id)
            .is_some_and(|r| r.frame_id.is_none() && matches!(r.body, Body::Event(_)))
    };
    let want_known = |r: &Record, w: &Want| {
        revealed.contains(r.id.as_str())
            || w.visibility == Visibility::Common && !undated.contains(r.id.as_str())
    };
    let mut named = revealed.clone();
    for (_, e) in snap.events().filter(|(r, _)| r.frame_id.is_none()) {
        named.extend(event_names(e));
    }
    let sayings: Vec<_> = snap
        .sayings()
        .filter(|(r, _)| frame_of(r, &snap.records).is_none() && !undated.contains(r.id.as_str()))
        .collect();
    for (_, s) in &sayings {
        if s.speaker != NARRATOR_SPEAKER && !s.words.trim().is_empty() {
            named.insert(s.speaker.as_str());
        }
    }
    // A dated link on the page can introduce the other person, place
    // or thing. A hidden endpoint must never introduce its neighbour.
    let entity = |id: &str| {
        snap.get(id)
            .is_some_and(|r| r.frame_id.is_none() && is_entity(r))
    };
    let mut introduced = Ids::new();
    let q = key.query();
    for (r, e) in &edges {
        if q.expired(r) {
            continue;
        }
        if revealed.contains(r.id.as_str()) {
            introduced.insert(e.src.as_str());
            introduced.extend(e.dst.iter());
        } else if geography(e) && !e.flag("public") {
            continue;
        } else if let Some(d) = e.dst.single() {
            for (a, b) in [(e.src.as_str(), d), (d, e.src.as_str())] {
                if (on_page(a) || named.contains(a) && entity(a)) && entity(b) {
                    introduced.insert(b);
                }
            }
        }
    }
    named.extend(introduced);
    let permitted = |r: &Record| {
        let told = revealed.contains(r.id.as_str());
        match &r.body {
            Body::Event(_) => on_page(&r.id),
            Body::Thread(t) => {
                told || (t.visibility != Visibility::Secret
                    && (r.own_dates().page.is_some()
                        || t.setup_event_id.as_deref().is_some_and(on_page)))
            }
            Body::Fact(_) | Body::Constraint(_) => {
                told || (!is_secret(r) && r.own_dates().page.is_some())
            }
            Body::Want(w) => want_known(r, w),
            Body::Object(o) if o.concealed => told,
            _ => named.contains(r.id.as_str()),
        }
    };
    let real_visible: Ids = snap
        .nodes()
        .filter(|r| r.frame_id.is_none() && permitted(r))
        .map(|r| r.id.as_str())
        .collect();
    let framed = framed_contents(
        snap,
        &real_visible,
        |r| !undated.contains(r.id.as_str()) || revealed.contains(r.id.as_str()),
        |r| match &r.body {
            Body::Want(w) => want_known(r, w),
            _ => !is_secret(r) || revealed.contains(r.id.as_str()),
        },
        edge_ok,
    );
    let mut all_edges: Vec<_> = edges
        .into_iter()
        .filter(|(r, e)| {
            (q.expired(r) && entity(&e.src) && entity(e.dst.first()))
                || real_visible.contains(e.src.as_str())
                    && (e.dst.iter().all(|d| real_visible.contains(d))
                        || (e.rel == Rel::Implies
                            && e.dst.single().is_some_and(|d| snap.edge(d).is_some())))
        })
        .collect();
    all_edges.extend(framed.edges);
    let mut visible = real_visible;
    visible.extend(&framed.nodes);
    visible.extend(&framed.refs);
    let mut all_sayings = sayings;
    all_sayings.extend(framed.sayings);

    let mut view = View::new(None, key.include_quotes.then_some(page));
    view.add_nodes(snap, &visible);
    view.add_edges(&all_edges, &q);
    let signals = snap
        .signals()
        .filter(|(r, s)| r.frame_id.is_none() && !s.secret && !undated.contains(r.id.as_str()))
        .map(|(r, s)| (r, s.target.as_deref()))
        .chain(framed.signals);
    let readers = snap
        .reader_assertions()
        .map(|(r, x)| (r, Some(x.target.as_str())));
    view.add_claims(&signals.chain(readers).collect::<Vec<_>>());
    view.add_sayings(&all_sayings);
    view.snap
}

/// The permitted records so far, with private fields and references to hidden records removed.
struct View<'a> {
    own_char: Option<&'a str>,
    quote_page: Option<i64>,
    ids: Ids<'a>,
    snap: Snapshot,
}

/// Whether a record itself is dated on or before `page`, so a reader view with `include_quotes` may quote it.
pub fn is_quotable_for_reader(rec: &Record, page: i64) -> bool {
    !matches!(rec.body, Body::Part(_)) && matches!(rec.body_page(), Some(at) if at <= page)
}

impl<'a> View<'a> {
    fn new(own_char: Option<&'a str>, quote_page: Option<i64>) -> Self {
        Self {
            own_char,
            quote_page,
            ids: Ids::new(),
            snap: Snapshot::default(),
        }
    }

    fn add_nodes(&mut self, snap: &'a Snapshot, visible: &Ids<'a>) {
        self.ids = visible.clone();
        for &id in visible {
            self.keep(&snap.records[id]);
        }
    }

    fn add_edges(&mut self, edges: &[(&'a Record, &'a Edge)], q: &QueryContext) {
        // A known position that ended prevents an older one from returning,
        // even if its place is no longer reachable in this view.
        let (places, past, tentative) = self.snap.positions(edges.iter().copied(), q, true);
        self.snap.locations = places;
        self.snap.tentative_locations = tentative;
        let (mut warrants, plain): (Vec<_>, Vec<_>) = edges
            .iter()
            .filter(|(r, e)| self.ids.contains(e.src.as_str()) && !past.contains(&r.id))
            .partition(|(_, e)| !e.dst.iter().all(|d| self.ids.contains(d)));
        let mut kept: Vec<&'a Record> = plain.into_iter().map(|(r, _)| r).collect();
        let mut shown: Ids = kept.iter().map(|r| r.id.as_str()).collect();
        // A warrant can back another warrant, so each is shown once its target is.
        loop {
            let (ready, rest): (Vec<_>, Vec<_>) = warrants.into_iter().partition(|(_, e)| {
                e.rel == Rel::Implies && e.dst.single().is_some_and(|d| shown.contains(d))
            });
            if ready.is_empty() {
                break;
            }
            shown.extend(ready.iter().map(|(r, _)| r.id.as_str()));
            kept.extend(ready.iter().map(|(r, _)| *r));
            warrants = rest;
        }
        for r in &kept {
            self.keep(r);
        }
        self.ids.extend(shown);
    }

    fn keep_all(&mut self, records: Vec<&'a Record>) {
        for r in &records {
            self.keep(r);
        }
        self.ids.extend(records.into_iter().map(|r| r.id.as_str()));
    }

    /// A delivery's summary can quote its fact, so the two are hidden together.
    fn add_deliveries(&mut self, deliveries: &[(&'a Record, &'a Delivery)]) {
        self.keep_all(
            deliveries
                .iter()
                .filter(|(_, d)| d.fact_id.as_deref().is_none_or(|f| self.ids.contains(f)))
                .map(|(r, _)| *r)
                .collect(),
        );
    }

    /// Words heard or read are shown to everyone who could hear or read them; `target` and `how`
    /// stay only when the target is visible in this view (handled in `View::public`).
    fn add_sayings(&mut self, sayings: &[(&'a Record, &'a Saying)]) {
        self.keep_all(
            sayings
                .iter()
                .filter(|(_, s)| {
                    let speaker_ok =
                        s.speaker == NARRATOR_SPEAKER || self.ids.contains(s.speaker.as_str());
                    let content_ok = !s.words.trim().is_empty()
                        || s.open_target()
                            .is_some_and(|t| self.ids.contains(t.as_str()));
                    speaker_ok && content_ok
                })
                .map(|(r, _)| *r)
                .collect(),
        );
    }

    fn add_beliefs(&mut self, beliefs: &[(&'a Record, &'a Belief)]) {
        self.keep_all(
            beliefs
                .iter()
                .filter(|(_, b)| self.ids.contains(b.target.as_str()))
                .map(|(r, _)| *r)
                .collect(),
        );
    }

    /// Records about a target. They follow it, never the reverse: a cycle cannot make itself visible.
    fn add_claims(&mut self, claims: &[(&'a Record, Option<&'a str>)]) {
        let mut dependents = Links::new();
        for (r, target) in claims {
            match target {
                Some(target) => {
                    dependents.entry(target).or_default().insert(&r.id);
                }
                None => {
                    self.ids.insert(&r.id);
                }
            }
        }
        let reachable = distances(self.ids.iter().copied(), &dependents);
        for (r, _) in claims {
            if reachable.contains_key(r.id.as_str()) {
                self.keep(r);
            }
        }
    }

    fn reference(&self, id: &Option<String>) -> Option<String> {
        id.clone().filter(|id| self.ids.contains(id.as_str()))
    }
    fn references(&self, ids: &[String]) -> Vec<String> {
        ids.iter()
            .filter(|id| self.ids.contains(id.as_str()))
            .cloned()
            .collect()
    }

    /// Whether the record itself is dated, and by the page. Anything else may be quoted from later text.
    fn quotable(&self, rec: &Record) -> bool {
        self.quote_page
            .is_some_and(|page| is_quotable_for_reader(rec, page))
    }

    fn keep(&mut self, r: &Record) {
        let group = matches!(r.body, Body::Group(_));
        // A document's name can give away as much as its text, so a span stays only with a quote to show.
        // Strip comments from the quote so hidden comments never leak into a reader view.
        let spans = r
            .spans
            .first()
            .filter(|s| s.quote.is_some() && self.quotable(r))
            .map(|s| {
                let clean_quote = s.quote.as_deref().map(|q| {
                    crate::prose::strip_comments(q)
                        .trim_end_matches('\n')
                        .to_string()
                });
                SourceSpan {
                    doc_id: s.doc_id.clone(),
                    quote: clean_quote,
                }
            });
        let public = Record {
            id: r.id.clone(),
            canon_status: r.canon_status,
            content_rating: r.content_rating,
            provenance: Default::default(),
            attestation: None,
            valid_from_story: r.valid_from_story.filter(|_| !group),
            valid_until_story: None,
            valid_from_page: r.valid_from_page.filter(|_| !group),
            valid_until_page: None,
            frame_id: self.reference(&r.frame_id),
            true_in_story: None,
            spans: spans.into_iter().collect(),
            disposition_reason: String::new(),
            scaffolding: false,
            keep: false,
            supersedes: None,
            meta: Default::default(),
            body: self.public(&r.id, r.body.clone()),
        };
        self.snap.records.insert(r.id.clone(), public);
    }

    /// Only the fields listed here are shown, so a new one stays hidden until someone decides who may see it.
    /// A field that can hold a record ID goes through `reference`.
    fn public(&self, id: &str, body: Body) -> Body {
        match body {
            Body::Char(x) => {
                let own = self.own_char == Some(id);
                let renamed = !x.public_name.is_empty();
                // That a `public_name` was used at all would give away the other name.
                let shown = Char {
                    name: if renamed { x.public_name } else { x.name },
                    lang: x.lang,
                    public_role: x.public_role,
                    ..Default::default()
                };
                Body::Char(if own {
                    Char {
                        skills_and_limits: x.skills_and_limits,
                        boundaries: x.boundaries,
                        ..shown
                    }
                } else {
                    shown
                })
            }
            Body::Place(x) => Body::Place(Place {
                name: x.name,
                lang: x.lang,
                parent_place_id: self.reference(&x.parent_place_id),
                ..Default::default()
            }),
            Body::Object(x) => Body::Object(Object {
                name: x.name,
                lang: x.lang,
                unique: x.unique,
                condition: x.condition,
                quantity: x.quantity,
                ..Default::default()
            }),
            Body::Event(x) => Body::Event(Event {
                summary: x.summary,
                t_story: x.t_story,
                t_page: x.t_page,
                location_id: self.reference(&x.location_id),
                actors: self.references(&x.actors),
                participants: self.references(&x.participants),
                observers: self.references(&x.observers),
                kills: self.references(&x.kills),
                posthumous_actors: self.references(&x.posthumous_actors),
                mentions: self.references(&x.mentions),
                teller: if x.teller.as_deref() == Some(NARRATOR_SPEAKER) {
                    x.teller
                } else {
                    self.reference(&x.teller)
                },
                ages: x
                    .ages
                    .into_iter()
                    .filter(|(who, _)| self.own_char == Some(who))
                    .collect(),
                ..Default::default()
            }),
            Body::Thread(x) => {
                // A thread still looks open to anyone who has not seen what ended it.
                let unseen = x.closers().any(|id| !self.ids.contains(id.as_str()));
                Body::Thread(Thread {
                    summary: x.summary,
                    status: if unseen { ThreadStatus::Open } else { x.status },
                    parent_id: self.reference(&x.parent_id),
                    setup_event_id: self.reference(&x.setup_event_id),
                    payoff_event_id: self.reference(&x.payoff_event_id),
                    visible_sign: x.visible_sign,
                    closed_by: if unseen { Vec::new() } else { x.closed_by },
                    ..Default::default()
                })
            }
            Body::Want(x) => Body::Want(Want {
                text: x.text,
                aim: x.aim,
                owner: if self.ids.contains(x.owner.as_str()) {
                    x.owner
                } else {
                    String::new()
                },
                for_who: self.reference(&x.for_who),
                ..Default::default()
            }),
            Body::Fact(x) => Body::Fact(Fact {
                text: x.text,
                observable_sign: x.observable_sign,
                ..Default::default()
            }),
            Body::Group(x) => Body::Group(Group {
                name: x.name,
                group_kind: x.group_kind,
                public_face: x.public_face,
                ..Default::default()
            }),
            Body::Constraint(x) => Body::Constraint(Constraint {
                name: x.name,
                statement: x.statement,
                observable_sign: x.observable_sign,
                year: x.year,
                ..Default::default()
            }),
            Body::Edge(x) => {
                let public = |key: &str| {
                    Prop::of(x.rel, key).is_some()
                        && (matches!(
                            key,
                            "door"
                                | "distance_band"
                                | "travel_time"
                                | "role"
                                | "status_label"
                                | "trust"
                                | "power"
                                | "warmth"
                                | "intimacy"
                                | "friction"
                        ) || self.own_char.is_none() && key == "frame")
                };
                Body::Edge(Edge {
                    props: x.props.into_iter().filter(|(key, _)| public(key)).collect(),
                    src: x.src,
                    rel: x.rel,
                    dst: x.dst,
                })
            }
            Body::Delivery(x) => Body::Delivery(Delivery {
                recipient_id: x.recipient_id,
                event_id: self.reference(&x.event_id),
                fact_id: x.fact_id,
                channel: x.channel,
                summary: x.summary,
                t_story: x.t_story,
                seq: x.seq,
            }),
            Body::Belief(x) => Body::Belief(Belief {
                holder: x.holder,
                target: x.target,
                epistemic_state: match x.epistemic_state {
                    Epistemic::KnowsTrue => Epistemic::Certain,
                    Epistemic::BelievesFalse => Epistemic::Disbelieves,
                    state => state,
                },
                value: x.value,
                acquisition: match x.acquisition {
                    Acquisition::LiedTo => Acquisition::ToldBy,
                    other => other,
                },
                modality: x.modality,
                source_event: self.reference(&x.source_event),
                delivery_id: self.reference(&x.delivery_id),
            }),
            Body::Reader(x) => Body::Reader(Reader {
                target: x.target,
                revealed_at_page: x.revealed_at_page,
                reliability: x.reliability,
                exposure: x.exposure,
            }),
            // Named one by one, so that a new field has to be decided on here.
            Body::Signal(x) => Body::Signal(Signal {
                concept: x.concept,
                target: x.target,
                t_page: x.t_page,
                t_story: x.t_story,
                value: x.value,
                note: x.note,
                secret: x.secret,
            }),
            Body::Saying(x) => {
                let target = self.reference(&x.open_target().cloned());
                let how = x.how.filter(|_| target.is_some());
                let liken_as = target.as_ref().and_then(|_| self.reference(&x.liken_as));
                Body::Saying(Saying {
                    speaker: x.speaker,
                    target,
                    how,
                    words: x.words,
                    to: self.references(&x.to),
                    private: x.private,
                    event_id: self.reference(&x.event_id),
                    t_page: x.t_page,
                    t_story: x.t_story,
                    form: x.form.filter(|_| liken_as.is_some()),
                    liken_as,
                    ground: String::new(),
                    colored_by: None,
                    angle: None,
                    recognized_at: None,
                })
            }
            _ => unreachable!("author-only record"),
        }
    }
}

pub(crate) fn link<'a>(links: &mut Links<'a>, a: &'a str, b: &'a str) {
    links.entry(a).or_default().insert(b);
    links.entry(b).or_default().insert(a);
}

/// What each record is tied to, both ways, by an edge or by a field that names it.
pub(crate) fn node_links(snap: &Snapshot) -> Links<'_> {
    let mut links = Links::new();
    for (_, e) in snap.edges() {
        for dst in e.dst.iter() {
            link(&mut links, &e.src, dst);
        }
    }
    for n in snap.nodes() {
        // Proximity is narrower than passage lookup: no mentions, planning
        // fields or parent side labels in a parallel row.
        let mut connect = |id| link(&mut links, &n.id, id);
        match &n.body {
            Body::Parallel(p) => p
                .pieces()
                .chain(p.refs().map(|(_, id)| id))
                .for_each(connect),
            _ => n.visit_refs(|field, id| match field {
                "frame_id" | "supersedes" | "mentions" | "closed_by" | "stakes.at_risk"
                | "stakes.for_char" | "voice" | "seen_by" | "dominant" => {}
                _ => connect(id),
            }),
        }
    }
    links
}

/// Hops from the nearest root to everything that `links` leads to.
pub(crate) fn distances<'a>(
    roots: impl IntoIterator<Item = &'a str>,
    links: &Links<'a>,
) -> HashMap<&'a str, usize> {
    let mut dist: HashMap<_, _> = roots.into_iter().map(|id| (id, 0)).collect();
    let mut queue: VecDeque<_> = dist.keys().copied().collect();
    while let Some(id) = queue.pop_front() {
        let next = dist[id] + 1;
        for &to in links.get(id).into_iter().flatten() {
            dist.entry(to).or_insert_with(|| {
                queue.push_back(to);
                next
            });
        }
    }
    dist
}

/// The outward sign of a Fact, Constraint or Thread the character already knows of. A hidden one leaves none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ObservableTrace {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tentative: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorldItem {
    pub record: Record,
    pub secret: bool,
}

/// Bounded scene context for a writer, nearest records first.
///
/// Without `pov_char_id` the packet is author-only and marks secret records. Never give that packet to a drafter
/// writing from one character's point of view.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorldViewPacket {
    pub place_id: String,
    pub char_ids: Vec<String>,
    pub pov_char_id: Option<String>,
    pub items: Vec<WorldItem>,
    pub traces: Vec<ObservableTrace>,
    pub truncated: bool,
}

impl WorldViewPacket {
    pub fn render(&self, detail: Detail) -> String {
        let items = self.items.iter().map(|i| {
            let mark = if i.secret { "[SECRET] " } else { "" };
            let line = render_record(&i.record, detail);
            format!("{mark}{line}")
        });
        let traces = self.traces.iter().map(|t| {
            if t.tentative {
                format!("observable [tentative]: {}", t.text)
            } else {
                format!("observable: {}", t.text)
            }
        });
        let warning = self
            .truncated
            .then(|| "# Truncated. Omit the limit for the full scene.".to_owned());
        items
            .chain(traces)
            .chain(warning)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn is_secret(rec: &Record) -> bool {
    match &rec.body {
        Body::Signal(s) => s.secret,
        Body::Object(o) => o.concealed,
        Body::Edge(e) => is_private(e),
        _ => rec.visibility() == Some(Visibility::Secret),
    }
}

/// The records nearest to a scene, filtered to what `key` may see. For author and pov mode.
///
/// The scene itself is shown to the character, unless `known_scene_only` refuses one they do not know: set it when
/// the caller is not trusted to choose the scene.
pub fn build_world_packet(
    maps: &RawKbMaps,
    key: &ProjectionKey,
    place_id: &str,
    char_ids: &[String],
    known_scene_only: bool,
    limit: usize,
) -> Result<WorldViewPacket, ProjectionError> {
    if limit == 0 {
        return Err(ProjectionError::Invalid("limit must be at least 1".into()));
    }
    if key.mode == ProjectionMode::Reader {
        return Err(ProjectionError::Invalid(
            "a scene is for author or pov mode".into(),
        ));
    }
    let place = nfc(place_id);
    let chars: Vec<_> = char_ids.iter().map(|c| nfc(c)).collect();
    let pov = key.pov_char_id.as_deref().map(nfc);
    let scene: Vec<&str> = chars
        .iter()
        .chain([&place])
        .chain(&pov)
        .map(String::as_str)
        .collect();
    let snap = project(maps, key, if known_scene_only { &[] } else { &scene })?;
    if !matches!(snap.node(&place).map(|r| &r.body), Some(Body::Place(_)))
        || !chars
            .iter()
            .all(|id| matches!(snap.node(id).map(|r| &r.body), Some(Body::Char(_))))
    {
        return Err(ProjectionError::NotFoundOrHidden);
    }

    let links = node_links(&snap);
    let hops = distances(scene.iter().copied(), &links);
    let far = snap.nodes().count() + 1;
    let hop = |id: &str| hops.get(id).copied().unwrap_or(far);
    let mut ranked = Vec::new();
    for r in snap.records.values() {
        let id = r.id.as_str();
        let (order, at) = match &r.body {
            Body::Edge(e) => (
                2,
                std::iter::once(e.src.as_str())
                    .chain(e.dst.iter())
                    .map(hop)
                    .max()
                    .unwrap_or(far),
            ),
            Body::Delivery(d) => {
                let about = d.event_id.as_ref().or(d.fact_id.as_ref());
                (
                    3,
                    hop(&d.recipient_id).max(hop(about.unwrap_or(&d.recipient_id))),
                )
            }
            Body::Saying(s) => {
                let sp = (s.speaker != NARRATOR_SPEAKER).then(|| hop(&s.speaker));
                let tg = s.target.as_deref().map(hop);
                let dist = match (sp, tg) {
                    (Some(a), Some(b)) => a.max(b),
                    (Some(a), None) => a,
                    (None, Some(b)) => b,
                    (None, None) => s.event_id.as_deref().map(hop).unwrap_or(far),
                };
                (3, dist)
            }
            Body::Belief(b) => (4, hop(&b.holder).max(hop(&b.target))),
            Body::Reader(x) if x.exposure == Exposure::Withheld => continue,
            Body::Reader(x) => (5, hop(&x.target)),
            Body::Signal(s) => (6, s.target.as_deref().map_or(far, hop)),
            Body::Play(p) => (6, hop(&p.what)),
            _ => (0, hop(id)),
        };
        let here = matches!(&r.body, Body::Event(e) if e.location_id.as_ref() == Some(&place));
        ranked.push((
            (
                at,
                !here,
                r.frame_id.is_some(),
                order,
                std::cmp::Reverse(r.own_dates().page),
                id,
            ),
            r,
        ));
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    let truncated = ranked.len() > limit;
    let mut traces = Vec::new();
    let items = ranked
        .into_iter()
        .take(limit)
        .map(|(_, r)| {
            let sign = match &r.body {
                Body::Fact(f) => &f.observable_sign,
                Body::Thread(t) => &t.visible_sign,
                Body::Constraint(c) => &c.observable_sign,
                _ => "",
            };
            if pov.is_some() && !sign.is_empty() {
                traces.push(ObservableTrace {
                    text: sign.into(),
                    tentative: r.canon_status != Status::Committed,
                });
            }
            WorldItem {
                record: r.clone(),
                secret: pov.is_none() && is_secret(r),
            }
        })
        .collect();
    Ok(WorldViewPacket {
        place_id: place,
        char_ids: chars,
        pov_char_id: pov,
        items,
        traces,
        truncated,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundRecord {
    pub canon_status: Status,
    pub id: String,
    pub kind: &'static str,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundRecords {
    pub records: Vec<FoundRecord>,
    pub truncated: bool,
}

/// For matching whatever the case. Character by character, so a final sigma matches any other.
pub(crate) fn folded(text: &str) -> String {
    nfc(text)
        .chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

/// The records whose visible text holds the most words of the query, each word matched anywhere in it.
///
/// Only projected records are read, so a hidden one cannot change a match, the order, the pages or `truncated`.
pub fn find_records(
    maps: &RawKbMaps,
    key: &ProjectionKey,
    query: &str,
    kinds: Option<&[String]>,
    limit: usize,
    offset: usize,
) -> Result<FoundRecords, ProjectionError> {
    check_limit(limit)?;
    let allowed = key.mode.record_kinds();
    if let Some(unknown) = kinds
        .into_iter()
        .flatten()
        .find(|k| !allowed.contains(&k.as_str()))
    {
        return Err(ProjectionError::Invalid(format!(
            "Unknown record kind: {unknown}. Use {}",
            allowed.join(", ")
        )));
    }
    let query = folded(query);
    let terms: BTreeSet<_> = query.split_whitespace().collect();
    let snap = project_snapshot(maps, key)?;
    let mut ranked: Vec<_> = snap
        .records
        .values()
        .filter(|r| kinds.is_none_or(|kinds| kinds.iter().any(|k| k == r.kind())))
        .filter_map(|r| {
            let text = searchable(r);
            let hits = terms.iter().filter(|term| text.contains(**term)).count();
            (hits > 0).then_some((std::cmp::Reverse(hits), r))
        })
        .collect();
    // Already in ID order, which a stable sort keeps within equal hits.
    ranked.sort_by_key(|(hits, _)| *hits);
    Ok(FoundRecords {
        truncated: ranked.len() > offset.saturating_add(limit),
        records: ranked
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(_, r)| FoundRecord {
                canon_status: r.canon_status,
                id: r.id.clone(),
                kind: r.kind(),
                label: r
                    .label()
                    .map(str::to_owned)
                    .unwrap_or_else(|| render_record(r, Detail::Compact)),
            })
            .collect(),
    })
}

/// Search values, including nested notes, without matching JSON keys or invented defaults.
fn searchable(r: &Record) -> String {
    fn collect(value: Value, text: &mut String) {
        match value {
            Value::String(s) => {
                text.push_str(&s);
                text.push('\n');
            }
            Value::Object(map) => map.into_iter().for_each(|(_, v)| collect(v, text)),
            Value::Array(items) => items.into_iter().for_each(|v| collect(v, text)),
            _ => {}
        }
    }
    let mut text = String::new();
    for (_, value) in r.said(&[]) {
        collect(value, &mut text);
    }
    folded(&text)
}
