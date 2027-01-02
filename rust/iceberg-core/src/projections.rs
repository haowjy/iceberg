//! What an author, a character or a reader may see.
//!
//! The permission filter runs before anything counts, ranks or truncates records, and no surviving record keeps a
//! reference to a hidden one.
use super::*;
use crate::dsl::nfc;
use crate::schema::*;
use crate::snapshot::{cut, load};
use std::collections::VecDeque;

/// The most records a bounded read returns.
pub const MAX_LIMIT: usize = 15;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectionMode {
    #[default]
    Author,
    Pov,
    Reader,
}

impl ProjectionMode {
    /// Node kinds to offer a searcher in this view.
    pub fn node_kinds(self) -> &'static [&'static str] {
        match self {
            Self::Author => NODE_KINDS,
            Self::Pov | Self::Reader => &[
                "Char",
                "Place",
                "Object",
                "Event",
                "Thread",
                "Fact",
                "Group",
                "Constraint",
            ],
        }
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
    pub include_tentative: bool,
    #[serde(default)]
    pub include_undated_reveals: bool,
    /// Reader mode only: quote the records dated on or before the page.
    #[serde(default)]
    pub include_quotes: bool,
    pub max_content_rating: Option<ContentRating>,
}

impl ProjectionKey {
    pub fn new(mode: ProjectionMode) -> Self {
        Self {
            mode,
            pov_char_id: None,
            as_of_story: None,
            as_of_page: None,
            include_tentative: false,
            include_undated_reveals: false,
            include_quotes: false,
            max_content_rating: None,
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
            include_tentative: self.include_tentative,
            include_undated_reveals: self.include_undated_reveals,
            max_content_rating: self.max_content_rating,
            ..Default::default()
        }
    }
}

pub(crate) fn check_limit(limit: usize) -> Result<(), ProjectionError> {
    if (1..=MAX_LIMIT).contains(&limit) {
        return Ok(());
    }
    Err(ProjectionError::Invalid(format!(
        "limit must be in [1, {MAX_LIMIT}], got {limit}"
    )))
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
    let mut records = load(maps).map_err(|error| {
        if key.mode == ProjectionMode::Author {
            error
        } else {
            ProjectionError::Invalid("The story cannot be read right now".into())
        }
    })?;
    if key.mode != ProjectionMode::Author {
        keep_story(&mut records, key);
    }
    let (snap, dates) = cut(&records, &q);
    match (key.mode, &key.pov_char_id, key.as_of_page) {
        (ProjectionMode::Pov, Some(pov), _) => {
            project_pov(&snap, &nfc(pov), scene, &undated_ids(&snap, &dates, &q))
        }
        (ProjectionMode::Reader, _, Some(page)) => {
            // A reader follows the pages, so what has a page needs no story time.
            q.as_of_story = None;
            Ok(project_reader(
                &snap,
                &dates,
                page,
                &undated_ids(&snap, &dates, &q),
                key,
            ))
        }
        _ => Ok(snap),
    }
}

type Ids<'a> = HashSet<&'a str>;
pub(crate) type Links<'a> = HashMap<&'a str, BTreeSet<&'a str>>;

fn editorial(rec: &Record) -> bool {
    match &rec.body {
        Body::Problem(_)
        | Body::Want(_)
        | Body::Expectation(_)
        | Body::Scheme(_)
        | Body::Parallel(_)
        | Body::Play(_) => true,
        Body::Edge(e) => {
            matches!(
                e.rel,
                Rel::Rationalizes
                    | Rel::Needs
                    | Rel::Advances
                    | Rel::Grants
                    | Rel::Costs
                    | Rel::Ends
                    | Rel::Opposes
            ) || e.annotated()
        }
        Body::Constraint(c) => c.layer == Layer::Style,
        Body::Saying(s) => s.target.as_deref().is_some_and(|id| id.starts_with('^')),
        _ => false,
    }
}

/// Author-only notes and how the telling is built.
pub(crate) fn author_only(rec: &Record) -> bool {
    // Something passed over in silence. With words, it is a line like any other.
    let silence = matches!(&rec.body, Body::Saying(s)
        if s.how == Some(SayingHow::Hides) && s.words.trim().is_empty());
    silence
        || editorial(rec)
        || matches!(
            rec.body,
            Body::Part(_)
                | Body::Voice(_)
                | Body::Image(_)
                | Body::Edge(Edge {
                    rel: Rel::Evokes,
                    ..
                })
        )
}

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
        if editorial(r) {
            ed.insert(&r.id);
        }
        if author_only(r) {
            hidden.insert(r.id.clone());
        }
        let mut add = |id| claims.entry(id).or_default().push(r.id.as_str());
        match &r.body {
            Body::Edge(e) => std::iter::once(e.src.as_str())
                .chain(e.dst.iter())
                .for_each(add),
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
                    Some(_) if in_frame => matches!(speaker, Some(Body::Char(_))),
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
fn undated_ids<'a>(snap: &'a Snapshot, dates: &Dates, q: &QueryContext) -> Ids<'a> {
    if q.include_undated_reveals {
        return Ids::new();
    }
    let timeless = |r: &Record| {
        // Entities and rules stand outside time: a view reaches them only through records that are dated.
        matches!(
            r.body,
            Body::Char(_)
                | Body::Place(_)
                | Body::Object(_)
                | Body::Group(_)
                | Body::Constraint(_)
                | Body::Fact(Fact {
                    visibility: Visibility::Common,
                    ..
                })
        )
    };
    snap.records
        .values()
        .filter(|r| !timeless(r))
        .filter(|r| {
            let at = dates[&r.id];
            (q.as_of_page.is_some() && at.page.is_none())
                || (r.frame_id.is_none() && q.as_of_story.is_some() && at.story.is_none())
        })
        .map(|r| r.id.as_str())
        .collect()
}

fn is_covert(e: &Edge) -> bool {
    e.rel == Rel::MemberOf && e.flag("covert")
}

/// A relation is public unless marked otherwise; one involving a Group must say so.
fn is_public_relation(e: &Edge, snap: &Snapshot) -> bool {
    let public = e.props.get("public").and_then(|v| v.as_bool());
    let group = |id: &str| matches!(snap.get(id), Some(r) if matches!(r.body, Body::Group(_)));
    if group(&e.src) || e.dst.iter().any(group) {
        public == Some(true)
    } else {
        public != Some(false)
    }
}

#[derive(Default)]
struct Framed<'a> {
    nodes: Ids<'a>,
    refs: Ids<'a>,
    edges: Vec<(&'a Record, &'a Edge)>,
    sayings: Vec<(&'a Record, &'a Saying)>,
    signals: Vec<(&'a Record, Option<&'a str>)>,
}

fn effective_frame<'a>(r: &'a Record, snap: &'a Snapshot) -> Option<&'a str> {
    r.frame_id.as_deref().or_else(|| match &r.body {
        Body::Saying(s) => s
            .event_id
            .as_deref()
            .and_then(|id| snap.get(id))
            .and_then(|e| e.frame_id.as_deref()),
        _ => None,
    })
}

/// Records inside tellings already visible in `roots` (transitively for nested tales).
/// Referenced real-world entities are returned in `refs` as node-only context so no unreached real-world edges leak.
fn framed_contents<'a>(
    snap: &'a Snapshot,
    roots: &Ids<'a>,
    undated: &Ids<'a>,
    node_ok: impl Fn(&'a Record) -> bool,
    edge_ok: impl Fn(&'a Record, &'a Edge) -> bool,
) -> Framed<'a> {
    let mut by_frame: HashMap<&'a str, Vec<&'a Record>> = HashMap::new();
    for r in snap.records.values() {
        if let Some(frame) = effective_frame(r, snap) {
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
            if undated.contains(r.id.as_str()) {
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
    let is_entity = |id: &str| {
        snap.get(id)
            .filter(|r| r.frame_id.is_none())
            .is_some_and(|r| match &r.body {
                Body::Char(_) | Body::Place(_) | Body::Group(_) | Body::Constraint(_) => true,
                Body::Object(o) => !o.concealed,
                _ => false,
            })
    };
    let mut add_ref = |id: &str| {
        if id != NARRATOR_SPEAKER && !roots.contains(id) && !out.nodes.contains(id) && is_entity(id)
        {
            out.refs.insert(&snap.records[id].id);
        }
    };
    for &id in &out.nodes {
        match &snap.records[id].body {
            Body::Event(e) => {
                for who in e
                    .present_chars()
                    .chain(e.location_id.as_deref())
                    .chain(e.mentions.iter().map(String::as_str))
                {
                    add_ref(who);
                }
            }
            Body::Place(p) => {
                if let Some(parent) = p.parent_place_id.as_deref() {
                    add_ref(parent);
                }
            }
            Body::Group(g) => {
                for id in [&g.leader_id, &g.home_place_id].into_iter().flatten() {
                    add_ref(id);
                }
            }
            Body::Constraint(c) => {
                if let Some(who) = c.enforced_by.as_deref() {
                    add_ref(who);
                }
            }
            _ => {}
        }
    }
    let ok_end = |id: &str| roots.contains(id) || out.nodes.contains(id) || is_entity(id);
    for (_, e) in &out.edges {
        if ok_end(&e.src) && e.dst.iter().all(ok_end) {
            add_ref(&e.src);
            e.dst.iter().for_each(&mut add_ref);
        }
    }
    for (_, s) in &out.sayings {
        add_ref(&s.speaker);
        for to in &s.to {
            add_ref(to);
        }
    }
    out
}

/// What character `pov` may see.
///
/// A Fact or Thread needs a reason to be here: it is common, they know it, or it is theirs to guess at.
fn project_pov(
    snap: &Snapshot,
    pov: &str,
    scene: &[&str],
    undated: &Ids,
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
            if b.holder != pov || !dated(r) || matches!(b.epistemic_state, Unaware | Misremembers) {
                return false;
            }
            // A file can be read before check has caught a bad citation. Never let a
            // missing, unheard or unrelated Saying unlock the target in the meantime.
            let secret = snap.get(&b.target).is_some_and(Record::secret_fact);
            let Some(id) = &b.delivery_id else {
                return !secret
                    || !matches!(b.acquisition, Acquisition::ToldBy | Acquisition::LiedTo);
            };
            let Some(source) = snap.get(id) else {
                return false;
            };
            match &source.body {
                Body::Saying(s) => dated(source) && s.authorizes(source, r, b, |id| snap.get(id)),
                Body::Delivery(d) if secret => d.authorizes(b, true, false, r.valid_from_story),
                Body::Delivery(d) => d.recipient_id == pov,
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
    let deliveries: Vec<_> = snap
        .deliveries()
        .filter(|(r, d)| r.frame_id.is_none() && d.recipient_id == pov && dated(r))
        .collect();
    let sayings: Vec<_> = snap
        .sayings()
        .filter(|(r, s)| {
            effective_frame(r, snap).is_none()
                && dated(r)
                && (s.speaker == pov || s.heard_by(pov, |id| snap.get(id)))
        })
        .collect();
    let received: Ids = deliveries
        .iter()
        .map(|(r, _)| r.id.as_str())
        .chain(sayings.iter().map(|(r, _)| r.id.as_str()))
        .collect();
    let observed = || factual().filter(|b| b.acquisition == Acquisition::Observed);
    let disclosed: Ids = observed()
        .filter(|b| b.epistemic_state == KnowsTrue)
        .filter(|b| {
            b.delivery_id
                .as_deref()
                .is_some_and(|d| received.contains(d))
        })
        .map(|b| b.target.as_str())
        .collect();
    let mut witnessed: Ids = deliveries
        .iter()
        .filter_map(|(_, d)| d.event_id.as_deref())
        .collect();
    for b in observed() {
        witnessed.insert(&b.target);
        witnessed.extend(b.source_event.as_deref());
    }
    let dated_edges: Vec<_> = snap
        .edges()
        .filter(|(r, _)| r.frame_id.is_none() && (dated(r) || disclosed.contains(r.id.as_str())))
        .collect();
    let held: Ids = dated_edges
        .iter()
        .filter(|(_, e)| e.rel == Rel::Holds && e.src == pov)
        .map(|(_, e)| e.dst.first())
        .collect();

    let grasped = |r: &Record, visibility| {
        let id = r.id.as_str();
        known.contains(id) || (visibility == Visibility::Local && guessed.contains(id))
    };
    let attended = |r: &Record| match &r.body {
        Body::Event(e) => {
            let present = e.present_chars().any(|c| c == pov);
            witnessed.contains(r.id.as_str()) || (present && dated(r))
        }
        _ => false,
    };
    let permitted = |r: &Record| match &r.body {
        Body::Fact(f) => f.visibility == Visibility::Common || grasped(r, f.visibility),
        Body::Thread(t) => {
            let open_to_them = match t.visibility {
                Visibility::Common => true,
                Visibility::Local => t
                    .setup_event_id
                    .as_deref()
                    .and_then(|id| snap.get(id))
                    .filter(|e| e.frame_id.is_none())
                    .is_some_and(attended),
                Visibility::Secret => false,
            };
            grasped(r, t.visibility) || (open_to_them && dated(r))
        }
        Body::Object(o) => {
            let id = r.id.as_str();
            !o.concealed || held.contains(id) || known.contains(id)
        }
        Body::Event(_) => attended(r),
        _ => true,
    };
    let edge_permitted = |r: &Record, e: &Edge| {
        let told = disclosed.contains(r.id.as_str());
        match e.rel {
            _ if is_covert(e) => e.src == pov || told,
            Rel::Violates => e.src == pov || is_public_relation(e, snap) || told,
            Rel::RelatesTo => {
                e.src == pov || e.dst.contains(pov) || is_public_relation(e, snap) || told
            }
            _ => true,
        }
    };

    let allowed: Ids = snap
        .nodes()
        .filter(|r| r.frame_id.is_none() && permitted(r))
        .map(|r| r.id.as_str())
        .collect();
    let from_allowed = || {
        dated_edges
            .iter()
            .copied()
            .filter(|(r, e)| allowed.contains(e.src.as_str()) && edge_permitted(r, e))
    };
    let node_edges: Vec<_> = from_allowed()
        .filter(|(_, e)| e.dst.iter().all(|d| allowed.contains(d)))
        .collect();
    let warrant_edges = from_allowed().filter(|(_, e)| {
        e.rel == Rel::Implies && e.dst.single().is_some_and(|d| snap.edge(d).is_some())
    });
    let assertion_edges: Vec<_> = from_allowed()
        .filter(|(_, e)| e.dst.iter().any(|d| d.starts_with('^')))
        .collect();

    // An entity shows up only if something visible leads from `pov` to it, so an unlinked secret place or group
    // leaves no trace. Everyone may know a rule, but sharing one with a hidden group must not reveal the group, so
    // nothing is reached through a Constraint.
    let is_rule =
        |id: &str| matches!(snap.get(id), Some(r) if matches!(r.body, Body::Constraint(_)));
    let mut links = Links::new();
    let mut roots: BTreeSet<&str> = scene.iter().copied().chain([pov]).collect();
    for (r, e) in &node_edges {
        if !is_rule(&e.src) {
            for dst in e.dst.iter().filter(|d| !is_rule(d)) {
                links.entry(&e.src).or_default().insert(dst);
                links.entry(dst).or_default().insert(&e.src);
            }
        }
        if disclosed.contains(r.id.as_str()) {
            roots.insert(&e.src);
        }
    }
    for &id in &allowed {
        match &snap.records[id].body {
            Body::Event(e) => {
                roots.insert(id);
                links
                    .entry(id)
                    .or_default()
                    .extend(e.present_chars().chain(e.location_id.as_deref()));
            }
            Body::Fact(_) | Body::Thread(_) => {
                roots.insert(id);
            }
            Body::Object(_) if known.contains(id) => {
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
        .filter(|id| reached.contains_key(id) || is_rule(id))
        .collect();
    let framed = framed_contents(
        snap,
        &real_visible,
        undated,
        |r| match &r.body {
            Body::Fact(f) => f.visibility != Visibility::Secret || known.contains(r.id.as_str()),
            Body::Thread(t) => t.visibility != Visibility::Secret || known.contains(r.id.as_str()),
            Body::Object(o) => !o.concealed || known.contains(r.id.as_str()),
            _ => true,
        },
        edge_permitted,
    );
    let real_edges: Vec<_> = node_edges
        .into_iter()
        .filter(|(_, e)| {
            real_visible.contains(e.src.as_str()) && e.dst.iter().all(|d| real_visible.contains(d))
        })
        .chain(warrant_edges.filter(|(_, e)| real_visible.contains(e.src.as_str())))
        .collect();
    let assertion_edges: Vec<_> = assertion_edges
        .into_iter()
        .filter(|(_, e)| real_visible.contains(e.src.as_str()))
        .collect();
    let mut visible = real_visible;
    visible.extend(&framed.nodes);
    visible.extend(&framed.refs);
    let mut edges = real_edges;
    edges.extend(framed.edges);
    let mut all_sayings = sayings;
    all_sayings.extend(framed.sayings);

    let mut view = View::new(Some(pov), None);
    view.add_nodes(snap, &visible);
    view.add_edges(&edges);
    view.add_deliveries(&deliveries);
    view.add_sayings(&all_sayings);
    view.add_beliefs(&beliefs);
    if !assertion_edges.is_empty() {
        view.add_edges(&assertion_edges);
    }
    Ok(view.snap)
}

/// What a reader who has finished `page` has been shown.
///
/// `snap` is already cut at `page`, so its reader assertions are disclosed and dated
/// (or undated when `include_undated_reveals` is set).
fn project_reader(
    snap: &Snapshot,
    dates: &Dates,
    page: i64,
    undated: &Ids,
    key: &ProjectionKey,
) -> Snapshot {
    let revealed: Ids = snap
        .reader_assertions()
        .map(|(_, r)| r.target.as_str())
        .collect();
    let shown = |t_page: Option<i64>| match t_page {
        Some(at) => at <= page,
        None => key.include_undated_reveals,
    };
    let edge_ok = |r: &Record, e: &Edge| {
        let told = revealed.contains(r.id.as_str());
        let open = match e.rel {
            _ if is_covert(e) => false,
            Rel::RelatesTo | Rel::Violates => is_public_relation(e, snap),
            _ => true,
        };
        told || (open && !undated.contains(r.id.as_str()))
    };
    let edges: Vec<_> = snap
        .edges()
        .filter(|(r, e)| r.frame_id.is_none() && edge_ok(r, e))
        .collect();
    let on_page = |id: &str| {
        snap.get(id)
            .filter(|r| r.frame_id.is_none())
            .and_then(|r| match &r.body {
                Body::Event(e) => Some(shown(e.t_page)),
                _ => None,
            })
            .unwrap_or(false)
    };
    let mut named = revealed.clone();
    for (_, e) in snap
        .events()
        .filter(|(r, e)| r.frame_id.is_none() && shown(e.t_page))
    {
        named.extend(
            e.present_chars()
                .filter(|&id| id != NARRATOR_SPEAKER)
                .chain(e.location_id.as_deref()),
        );
    }
    for (r, e) in &edges {
        if revealed.contains(r.id.as_str()) {
            named.insert(&e.src);
            named.extend(e.dst.iter());
        } else if matches!(e.rel, Rel::Violates | Rel::BoundBy) && on_page(&e.src) {
            named.extend(e.dst.iter());
        }
    }
    let sayings: Vec<_> = snap
        .sayings()
        .filter(|(r, _)| effective_frame(r, snap).is_none() && !undated.contains(r.id.as_str()))
        .collect();
    for (_, s) in &sayings {
        if s.speaker != NARRATOR_SPEAKER && !s.words.trim().is_empty() {
            named.insert(s.speaker.as_str());
        }
    }
    let permitted = |r: &Record| {
        let told = revealed.contains(r.id.as_str());
        match &r.body {
            Body::Event(e) => shown(e.t_page),
            Body::Thread(t) => {
                told || (t.visibility != Visibility::Secret
                    && t.setup_event_id.as_deref().is_some_and(on_page))
            }
            Body::Fact(f) if f.visibility == Visibility::Secret => told,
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
        undated,
        |r| {
            let told = revealed.contains(r.id.as_str());
            match &r.body {
                Body::Event(_) => shown(dates[&r.id].page),
                Body::Fact(f) => f.visibility != Visibility::Secret || told,
                Body::Thread(t) => t.visibility != Visibility::Secret || told,
                Body::Object(o) => !o.concealed || told,
                _ => true,
            }
        },
        edge_ok,
    );
    let mut all_edges: Vec<_> = edges
        .into_iter()
        .filter(|(_, e)| {
            real_visible.contains(e.src.as_str())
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
    view.add_edges(&all_edges);
    let signals = snap
        .signals()
        .filter(|(r, s)| r.frame_id.is_none() && !s.secret && shown(s.t_page))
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
    let at = match &rec.body {
        Body::Event(e) => e.t_page,
        Body::Signal(s) => s.t_page,
        Body::Reader(r) => r.revealed_at_page,
        Body::Saying(s) => s.t_page,
        _ => None,
    };
    matches!(at, Some(at) if at <= page)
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

    fn add_edges(&mut self, edges: &[(&'a Record, &'a Edge)]) {
        let (mut warrants, plain): (Vec<_>, Vec<_>) = edges
            .iter()
            .filter(|(_, e)| self.ids.contains(e.src.as_str()))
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

    /// A delivery's summary can quote its fact, so the two are hidden together.
    fn add_deliveries(&mut self, deliveries: &[(&'a Record, &'a Delivery)]) {
        let kept: Vec<_> = deliveries
            .iter()
            .filter(|(_, d)| d.fact_id.as_deref().is_none_or(|f| self.ids.contains(f)))
            .map(|(r, _)| *r)
            .collect();
        for r in &kept {
            self.keep(r);
        }
        self.ids.extend(kept.iter().map(|r| r.id.as_str()));
    }

    /// Words heard or read are shown to everyone who could hear or read them; `target` and `how`
    /// stay only when the target is visible in this view (handled in `View::public`).
    fn add_sayings(&mut self, sayings: &[(&'a Record, &'a Saying)]) {
        let kept: Vec<_> = sayings
            .iter()
            .filter(|(_, s)| {
                let speaker_ok =
                    s.speaker == NARRATOR_SPEAKER || self.ids.contains(s.speaker.as_str());
                let content_ok = !s.words.trim().is_empty()
                    || s.target.as_deref().is_some_and(|t| self.ids.contains(t));
                speaker_ok && content_ok
            })
            .map(|(r, _)| *r)
            .collect();
        for r in &kept {
            self.keep(r);
        }
        self.ids.extend(kept.iter().map(|r| r.id.as_str()));
    }

    fn add_beliefs(&mut self, beliefs: &[(&'a Record, &'a Belief)]) {
        let kept: Vec<_> = beliefs
            .iter()
            .filter(|(_, b)| self.ids.contains(b.target.as_str()))
            .map(|(r, _)| *r)
            .collect();
        for r in &kept {
            self.keep(r);
        }
        self.ids.extend(kept.iter().map(|r| r.id.as_str()));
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
                    uri: s.uri.clone(),
                }
            });
        let public = Record {
            id: r.id.clone(),
            canon_status: r.canon_status,
            content_rating: r.content_rating,
            provenance: r.provenance,
            variance: if group {
                Default::default()
            } else {
                r.variance
            },
            attestation: r.attestation.filter(|_| !group),
            valid_from_story: r.valid_from_story.filter(|_| !group),
            valid_until_story: r.valid_until_story.filter(|_| !group),
            valid_from_page: r.valid_from_page.filter(|_| !group),
            valid_until_page: r.valid_until_page.filter(|_| !group),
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
                    aliases: if renamed { Vec::new() } else { x.aliases },
                    lang: x.lang,
                    lifecycle: x.lifecycle,
                    public_role: x.public_role,
                    external_id: x.external_id,
                    ..Default::default()
                };
                Body::Char(if own {
                    Char {
                        motive: x.motive,
                        wound: x.wound,
                        blind_spots: x.blind_spots,
                        skills_and_limits: x.skills_and_limits,
                        boundaries: x.boundaries,
                        ..shown
                    }
                } else {
                    shown
                })
            }
            Body::Place(x) => Body::Place(Place {
                description: x.description,
                name: x.name,
                aliases: x.aliases,
                lang: x.lang,
                parent_place_id: self.reference(&x.parent_place_id),
                external_id: x.external_id,
                ..Default::default()
            }),
            Body::Object(x) => Body::Object(Object {
                description: x.description,
                name: x.name,
                aliases: x.aliases,
                lang: x.lang,
                unique: x.unique,
                concealed: x.concealed,
                condition: x.condition,
                quantity: x.quantity,
                external_id: x.external_id,
                ..Default::default()
            }),
            Body::Event(x) => Body::Event(Event {
                summary: x.summary,
                t_story: x.t_story,
                t_page: x.t_page,
                location_id: self.reference(&x.location_id),
                role: x.role,
                track: x.track,
                turn_type: x.turn_type,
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
                staging_pos: x.staging_pos,
                temporal_rel: x.temporal_rel,
                duration_mode: x.duration_mode,
                external_id: x.external_id,
                ..Default::default()
            }),
            Body::Thread(x) => {
                // A thread still looks open to anyone who has not seen what ended it.
                let unseen = x.closers().any(|id| !self.ids.contains(id.as_str()));
                Body::Thread(Thread {
                    summary: x.summary,
                    status: if unseen { ThreadStatus::Open } else { x.status },
                    affect_type: x.affect_type,
                    mode: x.mode,
                    truth_mode: x.truth_mode,
                    track: x.track,
                    parent_id: self.reference(&x.parent_id),
                    setup_event_id: self.reference(&x.setup_event_id),
                    payoff_event_id: self.reference(&x.payoff_event_id),
                    deadline: x.deadline,
                    visible_sign: x.visible_sign,
                    visibility: x.visibility,
                    closed_by: if unseen { Vec::new() } else { x.closed_by },
                    ..Default::default()
                })
            }
            Body::Fact(x) => Body::Fact(Fact {
                text: x.text,
                visibility: x.visibility,
                truth_mode: x.truth_mode,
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
                description: x.description,
                name: x.name,
                layer: x.layer,
                rigor: x.rigor,
                statement: x.statement,
                cost_or_consequence: x.cost_or_consequence,
                enforced_by: self.reference(&x.enforced_by),
                observable_sign: x.observable_sign,
                exception_or_dissent: x.exception_or_dissent,
                ..Default::default()
            }),
            Body::Part(_)
            | Body::Voice(_)
            | Body::Image(_)
            | Body::Problem(_)
            | Body::Want(_)
            | Body::Expectation(_)
            | Body::Scheme(_)
            | Body::Parallel(_)
            | Body::Play(_) => {
                unreachable!("author-only record")
            }
            Body::Edge(x) => {
                let waiver_shown = x
                    .props
                    .get("waiver_ref")
                    .and_then(|v| v.as_str())
                    .is_some_and(|id| self.ids.contains(id));
                let public = |key: &str| {
                    Prop::of(x.rel, key).is_some()
                        && (waiver_shown
                            || !matches!(key, "waiver_ref" | "waiver_scope" | "cost_note"))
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
                origin_event_id: self.reference(&x.origin_event_id),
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
                phase: x.phase,
                phase_label: x.phase_label,
                cycle: x.cycle,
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
        let named: Vec<&Option<String>> = match &n.body {
            Body::Event(e) => {
                for c in e.present_chars() {
                    link(&mut links, &n.id, c);
                }
                vec![&e.location_id]
            }
            Body::Thread(t) => vec![&t.setup_event_id, &t.payoff_event_id, &t.parent_id],
            Body::Group(g) => vec![&g.leader_id, &g.home_place_id],
            Body::Constraint(c) => vec![&c.enforced_by],
            Body::Part(p) => vec![&p.parent_id],
            Body::Voice(v) => vec![&v.char_id, &v.to],
            Body::Image(i) => vec![&i.parent_id],
            Body::Want(w) => {
                link(&mut links, &n.id, &w.owner);
                vec![&w.for_who, &w.from]
            }
            Body::Expectation(x) => {
                link(&mut links, &n.id, &x.target);
                for cause in &x.because_of {
                    link(&mut links, &n.id, cause);
                }
                vec![]
            }
            Body::Problem(p) => {
                for id in p.on.iter().chain(&p.because_of) {
                    link(&mut links, &n.id, id);
                }
                vec![]
            }
            Body::Parallel(p) => {
                for id in p.pieces().chain(p.refs().map(|(_, id)| id)) {
                    link(&mut links, &n.id, id);
                }
                vec![]
            }
            Body::Place(p) => vec![&p.parent_place_id],
            _ => vec![],
        };
        for id in named.into_iter().flatten() {
            link(&mut links, &n.id, id);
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

/// The outward sign of a Fact or Thread the character already knows of. A hidden one leaves none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ObservableTrace {
    pub text: String,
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
        let traces = self
            .traces
            .iter()
            .map(|t| format!("observable: {}", t.text));
        items.chain(traces).collect::<Vec<_>>().join("\n")
    }
}

fn is_secret(rec: &Record) -> bool {
    match &rec.body {
        Body::Signal(s) => s.secret,
        Body::Object(o) => o.concealed,
        Body::Edge(e) => {
            is_covert(e)
                || (matches!(e.rel, Rel::RelatesTo | Rel::Violates)
                    && e.props.get("public").and_then(|v| v.as_bool()) == Some(false))
        }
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
    check_limit(limit)?;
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

    enum Entry<'a> {
        Item(&'a Record),
        Trace(&'a str),
    }
    let links = node_links(&snap);
    let hops = distances(scene.iter().copied(), &links);
    let far = snap.nodes().count() + 1;
    let hop = |id: &str| hops.get(id).copied().unwrap_or(far);
    // Within a hop, nodes come first, then traces, then records that mention nodes.
    let mut ranked: Vec<(usize, u8, &str, Entry)> = Vec::new();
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
        ranked.push((at, order, id, Entry::Item(r)));
        let sign = match &r.body {
            Body::Fact(f) => &f.observable_sign,
            Body::Thread(t) => &t.visible_sign,
            _ => "",
        };
        if pov.is_some() && !sign.is_empty() {
            ranked.push((at, 1, id, Entry::Trace(sign)));
        }
    }
    ranked.sort_by_key(|&(at, order, id, _)| (at, order, id));
    let truncated = ranked.len() > limit;
    let (mut items, mut traces) = (Vec::new(), Vec::new());
    for (.., entry) in ranked.into_iter().take(limit) {
        match entry {
            Entry::Item(r) => items.push(WorldItem {
                record: r.clone(),
                secret: pov.is_none() && is_secret(r),
            }),
            Entry::Trace(text) => traces.push(ObservableTrace { text: text.into() }),
        }
    }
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
pub struct FoundNode {
    pub node_id: String,
    pub kind: &'static str,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundNodes {
    pub nodes: Vec<FoundNode>,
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

/// The nodes whose visible text holds the most words of the query, each word matched anywhere in it.
///
/// Only projected nodes are read, so a hidden one cannot change a match, the order, the pages or `truncated`.
pub fn find_records(
    maps: &RawKbMaps,
    key: &ProjectionKey,
    query: &str,
    kinds: Option<&[String]>,
    limit: usize,
    offset: usize,
) -> Result<FoundNodes, ProjectionError> {
    check_limit(limit)?;
    if let Some(unknown) = kinds
        .into_iter()
        .flatten()
        .find(|k| !key.mode.node_kinds().contains(&k.as_str()))
    {
        return Err(ProjectionError::Invalid(format!(
            "Unknown node kind: {unknown}. Use {}",
            key.mode.node_kinds().join(", ")
        )));
    }
    let query = folded(query);
    let terms: BTreeSet<_> = query.split_whitespace().collect();
    let snap = project_snapshot(maps, key)?;
    let mut ranked: Vec<_> = snap
        .nodes()
        .filter(|r| kinds.is_none_or(|kinds| kinds.iter().any(|k| k == r.kind())))
        .filter_map(|r| {
            let text = searchable(r);
            let hits = terms.iter().filter(|term| text.contains(**term)).count();
            (hits > 0).then_some((std::cmp::Reverse(hits), r))
        })
        .collect();
    // Already in ID order, which a stable sort keeps within equal hits.
    ranked.sort_by_key(|(hits, _)| *hits);
    Ok(FoundNodes {
        truncated: ranked.len() > offset.saturating_add(limit),
        nodes: ranked
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|(_, r)| FoundNode {
                node_id: r.id.clone(),
                kind: r.kind(),
                label: r.label().unwrap_or_default().into(),
            })
            .collect(),
    })
}

fn searchable(r: &Record) -> String {
    let extra_joined;
    let more = match &r.body {
        Body::Char(x) => x.public_name.as_str(),
        Body::Constraint(x) => &x.statement,
        Body::Part(x) => &x.change,
        Body::Voice(x) => {
            extra_joined = x.traits.join("\n");
            extra_joined.as_str()
        }
        Body::Problem(x) => {
            extra_joined = x.tried.join("\n");
            extra_joined.as_str()
        }
        _ => "",
    };
    let parts: Vec<_> = [
        r.id.as_str(),
        r.label().unwrap_or_default(),
        r.description(),
        more,
    ]
    .into_iter()
    .chain(r.aliases().iter().chain(r.tags()).map(String::as_str))
    .collect();
    folded(&parts.join("\n"))
}
