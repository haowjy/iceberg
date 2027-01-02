//! Bounded reads of the author's records, or of what a character or a reader may see of them.
//!
//! A slice returns at most `MAX_LIMIT` records, so everything is filtered before `bounded`, never after.
use super::*;
use crate::dsl::nfc;
use crate::parts::Telling;
use crate::projections::*;
use crate::refactor::{problems_slice, visit_dependencies, without_slice};
use crate::schema::*;
use crate::snapshot::{cut, load};
use crate::telling::{image_slice, told_slice, voice_slice};
use serde_json::{json, Map, Value};
use std::cmp::Reverse;
use std::collections::VecDeque;

const MAX_HOPS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceTarget {
    None,
    Optional(&'static str),
    Required(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Shared,
    Pov,
    Reader,
    Author,
    WholePlan,
}

pub struct SliceSpec {
    pub group: &'static str,
    pub target: SliceTarget,
    pub summary: &'static str,
    scope: Scope,
}

// Every variant appears in the CLI and the author menu. Locked menus draw
// from the same rows, so shared summaries must not mention author options.
macro_rules! slices {
    ($($group:literal { $($slice:ident: $scope:ident, $target:expr, $summary:literal;)* })*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Slice { $($($slice,)*)* }

        impl Slice {
            pub const ALL: &'static [Slice] = &[$($(Self::$slice,)*)*];

            pub fn spec(self) -> SliceSpec {
                use SliceTarget::*;
                match self {
                    $($(Self::$slice => SliceSpec {
                        group: $group, scope: Scope::$scope, target: $target, summary: $summary,
                    },)*)*
                }
            }
        }
    };
}

slices! {
    "World & POV" {
        WhatKnows: Pov, Required("char_id"), "what the character knows";
        Sightlines: Shared, Required("place_id"), "places reachable by sight or sound (max_hops)";
        Relations: Shared, Required("entity_id"), "edges touching an entity (kind)";
        ReaderKnows: Reader, None, "what the reader has been shown";
    }
    "Planning & Pacing" {
        OpenSetups: Shared, None, "what is still open";
        NeedsPlant: WholePlan, None, "threads needing an earlier plant (before_page)";
        Readiness: WholePlan, None, "planned scenes not yet ready (page is where the draft stands)";
        Shape: WholePlan, Optional("part_id"), "outline Parts, contents, and joins (omit target for the top)";
        Questions: WholePlan, Optional("thread_id"), "openings, answers, surprises, and scene movement";
        Scheme: WholePlan, Required("scheme_id"), "steps and roles by storyline";
        Wants: WholePlan, Optional("target_id"), "wants and changes (scene, owner, want, or whole book)";
        Expectations: WholePlan, Optional("target_id"), "reader guesses, clues, reveals, and who knew";
        Needs: WholePlan, Optional("target_id"), "prerequisites and when each was explained";
    }
    "Craft & Telling" {
        Tales: WholePlan, Optional("telling_id"), "framed tellings, or one telling and its contents";
        Voice: Author, Required("voice_id"), "lies, mistakes, withholdings, names, and likenings for a Voice or Char";
        Image: Author, Required("image_id"), "appearances in page order, real things, and unlinked pairs";
        Told: Author, Required("target_id"), "everything said about a record, naming delay, and recognition";
        Parallels: WholePlan, Required("target_id"), "sides, corresponding pieces, page order, gaps, and spoken lines";
    }
    "Refactoring" {
        TraceBack: Shared, Required("target_id"), "what it rests on (max_hops)";
        TraceForward: Shared, Required("target_id"), "what rests on it (max_hops)";
        Without: WholePlan, Required("target_id"), "what falls, is shaken, is left hanging, and which keeps are touched";
        Problems: WholePlan, Optional("part_id"), "open Problems and workarounds, roots, premises, and counts from without";
    }
}

impl Slice {
    pub fn name(self) -> String {
        word(&self)
    }

    pub fn available_in(self, mode: ProjectionMode) -> bool {
        match mode {
            ProjectionMode::Author => true,
            ProjectionMode::Pov => matches!(self.spec().scope, Scope::Shared | Scope::Pov),
            ProjectionMode::Reader => matches!(self.spec().scope, Scope::Shared | Scope::Reader),
        }
    }

    pub fn for_mode(mode: ProjectionMode) -> Vec<Slice> {
        Self::ALL
            .iter()
            .copied()
            .filter(|s| s.available_in(mode))
            .collect()
    }

    /// The argument that names the record to start from, if the slice requires one.
    pub fn target(self) -> Option<&'static str> {
        match self.spec().target {
            SliceTarget::Required(arg) => Some(arg),
            SliceTarget::Optional(_) | SliceTarget::None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Promised,
    Ambient,
    Dropped,
    All,
}

impl Tier {
    fn covers(self, c: Commitment) -> bool {
        match self {
            Tier::All => true,
            Tier::Promised => c == Commitment::Promised,
            Tier::Ambient => c == Commitment::Ambient,
            Tier::Dropped => c == Commitment::Dropped,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SliceOptions {
    /// Whose view to read. A restricted one is projected first, so nothing in the answer depends on what it hides.
    pub mode: ProjectionMode,
    pub pov_char_id: Option<String>,
    pub as_of_story: Option<i64>,
    /// For `readiness`, where the draft stands.
    pub as_of_page: Option<i64>,
    pub include_tentative: bool,
    pub include_undated_reveals: bool,
    pub max_content_rating: Option<ContentRating>,
    /// Framed tale (an Event with a `teller`) to read from inside.
    pub inside: Option<String>,
    /// `sightlines` and the traces.
    pub max_hops: Option<usize>,
    /// `relations`: only edges of this relation, or whose props name this kind.
    pub kind: Option<String>,
    /// `open_setups`; `promised` by default. For the author only: no view shows a commitment.
    pub commitment: Option<Tier>,
    /// `needs_plant`: only Threads that need their plant by this page.
    pub before_page: Option<i64>,
    pub detail: Detail,
    pub limit: Option<usize>,
}

impl SliceOptions {
    pub fn for_key(key: &ProjectionKey) -> Self {
        Self {
            mode: key.mode,
            pov_char_id: key.pov_char_id.clone(),
            as_of_story: key.as_of_story,
            as_of_page: key.as_of_page,
            include_tentative: key.include_tentative,
            include_undated_reveals: key.include_undated_reveals,
            max_content_rating: key.max_content_rating,
            inside: key.inside.clone(),
            ..Default::default()
        }
    }
    fn key(&self) -> ProjectionKey {
        ProjectionKey {
            pov_char_id: self.pov_char_id.clone(),
            as_of_story: self.as_of_story,
            as_of_page: self.as_of_page,
            include_tentative: self.include_tentative,
            include_undated_reveals: self.include_undated_reveals,
            max_content_rating: self.max_content_rating,
            inside: self.inside.clone(),
            ..ProjectionKey::new(self.mode)
        }
    }
}

pub(crate) type Notes = BTreeMap<String, Map<String, Value>>;

/// A bounded read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SliceResult {
    pub snapshot: Snapshot,
    pub order: Vec<String>,
    pub truncated: bool,
    /// What the slice worked out about the records it returns, by record ID.
    pub notes: Notes,
    /// Whole-project counts, for slices whose point is how much is left.
    pub totals: BTreeMap<&'static str, usize>,
}

impl SliceResult {
    pub(crate) fn extend<'a>(
        &mut self,
        limit: usize,
        records: impl IntoIterator<Item = &'a Record>,
    ) {
        for r in records {
            if self.snapshot.records.contains_key(&r.id) {
                continue;
            }
            if self.order.len() == limit {
                self.truncated = true;
                break;
            }
            self.order.push(r.id.clone());
            self.snapshot.records.insert(r.id.clone(), r.clone());
        }
    }

    pub(crate) fn with_notes(mut self, notes: Notes) -> Self {
        self.notes = notes
            .into_iter()
            .filter(|(id, note)| !note.is_empty() && self.snapshot.get(id).is_some())
            .collect();
        self
    }
}

/// What `run_slice` answers with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SliceReport {
    pub slice: Slice,
    pub order: Vec<String>,
    pub truncated: bool,
    pub counts: BTreeMap<&'static str, usize>,
    pub totals: BTreeMap<&'static str, usize>,
    pub notes: Notes,
    pub dsl: String,
}

fn invalid<T>(message: impl Into<String>) -> Result<T, ProjectionError> {
    Err(ProjectionError::Invalid(message.into()))
}

/// Run one slice. `target` is the record that `Slice::target` asks for.
pub fn run_slice(
    maps: &RawKbMaps,
    slice: Slice,
    target: Option<&str>,
    options: &SliceOptions,
) -> Result<SliceReport, ProjectionError> {
    let res = slice_records(maps, slice, target, options)?;
    let mut counts = BTreeMap::from([
        ("nodes", 0),
        ("edges", 0),
        ("deliveries", 0),
        ("beliefs", 0),
        ("reader_assertions", 0),
        ("signals", 0),
        ("sayings", 0),
    ]);
    for r in res.snapshot.records.values() {
        let map = match r.map() {
            "reader" => "reader_assertions",
            map => map,
        };
        *counts.entry(map).or_default() += 1;
    }
    let dsl = res
        .order
        .iter()
        .map(|id| render_record(&res.snapshot.records[id], options.detail))
        .collect::<Vec<_>>()
        .join("\n");
    Ok(SliceReport {
        slice,
        order: res.order,
        truncated: res.truncated,
        counts,
        totals: res.totals,
        notes: res.notes,
        dsl,
    })
}

/// The records of one slice.
pub fn slice_records(
    maps: &RawKbMaps,
    slice: Slice,
    target: Option<&str>,
    options: &SliceOptions,
) -> Result<SliceResult, ProjectionError> {
    let name = slice.name();
    let spec = slice.spec();
    let target = match (spec.target, target.filter(|t| !t.is_empty())) {
        (SliceTarget::Required(arg), None) => {
            return invalid(format!(
                "slice '{name}' needs {arg}, the record to start from"
            ))
        }
        (SliceTarget::None, Some(_)) => {
            return invalid(format!("slice '{name}' takes no record to start from"))
        }
        (_, target) => target.map(nfc).unwrap_or_default(),
    };
    for (option, given, taken) in [
        (
            "max_hops",
            options.max_hops.is_some(),
            matches!(
                slice,
                Slice::Sightlines | Slice::TraceBack | Slice::TraceForward
            ),
        ),
        ("kind", options.kind.is_some(), slice == Slice::Relations),
        (
            "commitment",
            options.commitment.is_some(),
            slice == Slice::OpenSetups,
        ),
        (
            "before_page",
            options.before_page.is_some(),
            slice == Slice::NeedsPlant,
        ),
    ] {
        if given && !taken {
            return invalid(format!("slice '{name}' does not take {option}"));
        }
    }
    let limit = options.limit.unwrap_or(MAX_LIMIT);
    check_limit(limit)?;
    if let Some(hops) = options.max_hops.filter(|h| *h > MAX_HOPS) {
        return invalid(format!("max_hops must be in [0, {MAX_HOPS}], got {hops}"));
    }
    if matches!(spec.scope, Scope::Author | Scope::WholePlan)
        && options.mode != ProjectionMode::Author
    {
        return invalid(format!("{name} is for author mode only"));
    }
    // A cutoff would remove what these look for.
    if spec.scope == Scope::WholePlan && options.as_of_story.is_some() {
        return invalid(format!(
            "{name} reads the whole plan, so it takes no story-time cutoff"
        ));
    }
    if spec.scope == Scope::WholePlan && slice != Slice::Readiness && options.as_of_page.is_some() {
        let instead = match slice {
            Slice::NeedsPlant => "; use before_page instead of a page cutoff",
            _ => ", so it takes no page cutoff",
        };
        return invalid(format!("{name} reads the whole plan{instead}"));
    }

    let key = options.key();
    key.check()?;
    if options.mode != ProjectionMode::Author {
        return slice_view(maps, slice, &target, options, &key);
    }

    if slice == Slice::WhatKnows {
        if key.inside.is_some() {
            crate::snapshot::enter_tale(load(maps)?, &key.query(), true)?;
        }
        let pov = ProjectionKey {
            mode: ProjectionMode::Pov,
            pov_char_id: Some(target.clone()),
            ..key
        };
        return match project_snapshot(maps, &pov) {
            Ok(view) => Ok(what_knows(&view, &target, limit)),
            Err(ProjectionError::NotFoundOrHidden) => Ok(SliceResult::default()),
            Err(e) => Err(e),
        };
    }
    let mut q = key.query();
    if slice == Slice::Readiness {
        // The page says what counts as planned.
        q.as_of_page = None;
        q.include_tentative = true;
    }
    let records = crate::snapshot::enter_tale(load(maps)?, &q, true)?;
    let (snap, dates) = crate::snapshot::cut_records(&records, &q, slice == Slice::Voice);
    Ok(match slice {
        Slice::WhatKnows => unreachable!("already projected"),
        Slice::Sightlines => sightlines(&snap, &target, options.max_hops.unwrap_or(2), limit),
        Slice::OpenSetups => {
            let tier = options.commitment.unwrap_or(Tier::Promised);
            open_setups(&snap, options.as_of_page, tier, true, limit)
        }
        Slice::NeedsPlant => needs_plant(&snap, options.before_page, limit),
        Slice::Readiness => {
            // Read apart: a hypothetical replacement must not hide the record it might replace.
            q.include_hypothetical = true;
            readiness(&snap, &cut(&records, &q).0, options.as_of_page, limit)
        }
        Slice::ReaderKnows => reader_knows(&snap, limit),
        Slice::TraceBack | Slice::TraceForward => {
            let links = dependency_links(&snap, slice == Slice::TraceForward);
            let hops = options.max_hops.unwrap_or(MAX_HOPS);
            let result = trace(&snap, &target, &links, hops, limit);
            if hops == 0 {
                result
            } else {
                crate::refactor::with_reasons(&snap, result, limit, None, None)
            }
        }
        Slice::Relations => relations(&snap, &target, options.kind.as_deref(), limit),
        Slice::Scheme => crate::schemes::scheme_slice(&snap, &target, limit)?,
        Slice::Questions => Telling::new(&snap).questions(&target, limit)?,
        Slice::Shape | Slice::Problems => {
            let telling = Telling::new(&snap);
            if !target.is_empty() && !telling.has(&target) {
                return invalid(format!(
                    "slice '{name}' reads a Part, and {target} is not one in this view"
                ));
            }
            if slice == Slice::Shape {
                shape(&snap, &telling, &target, limit)
            } else {
                problems_slice(&snap, &telling, &target, limit)
            }
        }
        Slice::Without => {
            let telling = Telling::new(&snap);
            without_slice(&snap, &telling, &target, limit)?
        }
        Slice::Voice => voice_slice(&snap, &target, limit)?,
        Slice::Image => image_slice(&snap, &target, limit)?,
        Slice::Told => told_slice(&snap, &target, limit)?,
        Slice::Parallels => crate::parallels::read(&snap, &dates, &target, limit)?,
        Slice::Wants | Slice::Expectations | Slice::Needs | Slice::Tales => {
            crate::reading::read(&snap, &dates, slice, &target, limit)?
        }
    })
}

/// A slice of a restricted view. It reads the projected records and nothing else.
fn slice_view(
    maps: &RawKbMaps,
    slice: Slice,
    target: &str,
    options: &SliceOptions,
    key: &ProjectionKey,
) -> Result<SliceResult, ProjectionError> {
    if options.commitment.is_some() {
        return invalid("commitment is for author mode only: no other view shows it");
    }
    let own = key.pov_char_id.as_deref().map(nfc);
    if slice == Slice::WhatKnows && own.as_deref() != Some(target) {
        return invalid("what_knows answers only for the character who is asking");
    }
    let view = project_snapshot(maps, key)?;
    let limit = options.limit.unwrap_or(MAX_LIMIT);
    let hops = options.max_hops;
    Ok(match slice {
        Slice::WhatKnows => what_knows(&view, target, limit),
        Slice::Sightlines => sightlines(&view, target, hops.unwrap_or(2), limit),
        // A restricted view leaves target_payoff_page out, so overdue is omitted rather than always false.
        Slice::OpenSetups => open_setups(&view, options.as_of_page, Tier::All, false, limit),
        Slice::ReaderKnows => reader_knows(&view, limit),
        Slice::TraceBack | Slice::TraceForward => {
            let links = dependency_links(&view, slice == Slice::TraceForward);
            trace(&view, target, &links, hops.unwrap_or(MAX_HOPS), limit)
        }
        Slice::Relations => relations(&view, target, options.kind.as_deref(), limit),
        _ => unreachable!("author-only slice refused above"),
    })
}

/// What rests on a record of `snap`, itself first.
pub fn dependents(snap: &Snapshot, id: &str) -> SliceResult {
    trace(snap, id, &dependency_links(snap, true), MAX_HOPS, MAX_LIMIT)
}

/// Unbounded forward dependency graph built once from a snapshot for edit-impact analysis.
pub struct DependencyGraph<'a> {
    snap: &'a Snapshot,
    forward: Dependencies<'a>,
}

impl<'a> DependencyGraph<'a> {
    pub fn build(snap: &'a Snapshot) -> Self {
        Self {
            snap,
            forward: dependency_links(snap, true),
        }
    }

    /// Every record that transitively rests on `id` (excluding `id` itself) with its hop distance, unbounded.
    pub fn all_dependents(&self, id: &str) -> Vec<(&'a Record, usize)> {
        let Some(root) = self.snap.get(id) else {
            return vec![];
        };
        let mut seen: HashSet<&str> = HashSet::from([root.id.as_str()]);
        let mut queue = VecDeque::from([(root.id.as_str(), 0usize)]);
        let mut out = Vec::new();
        while let Some((cur, depth)) = queue.pop_front() {
            for &(to, _) in self.forward.get(cur).into_iter().flatten() {
                if let Some(r) = self.snap.get(to) {
                    if seen.insert(r.id.as_str()) {
                        out.push((r, depth + 1));
                        queue.push_back((r.id.as_str(), depth + 1));
                    }
                }
            }
        }
        out
    }
}

/// The first `limit` distinct records.
pub(crate) fn bounded<'a>(
    limit: usize,
    records: impl IntoIterator<Item = &'a Record>,
) -> SliceResult {
    let mut result = SliceResult::default();
    result.extend(limit, records);
    result
}

/// A character's own `view`: what they were told, what they believe, then what is nearest to them.
fn what_knows(view: &Snapshot, char_id: &str, limit: usize) -> SliceResult {
    let links = node_links(view);
    let hops = distances([char_id], &links);
    let hop = |id: &str| hops.get(id).copied().unwrap_or(hops.len());

    let mut known: Vec<&Record> = view.get(char_id).into_iter().collect();
    let mut told: Vec<_> = view.deliveries().collect();
    told.sort_by_key(|(r, d)| Reverse((d.t_story, d.seq, &r.id)));
    known.extend(told.into_iter().map(|(r, _)| r));
    let mut heard: Vec<_> = view.sayings().collect();
    heard.sort_by_key(|(r, _)| {
        let at = Floors::of(r, &view.records);
        Reverse((at.page, at.story, &r.id))
    });
    known.extend(heard.into_iter().map(|(r, _)| r));
    for (r, b) in view.beliefs() {
        known.push(r);
        known.extend(view.get(&b.target));
    }
    let nodes = view.nodes().map(|r| (hop(&r.id), 0, r));
    let edges = view.edges().map(|(r, e)| {
        (
            std::iter::once(e.src.as_str())
                .chain(e.dst.iter())
                .map(hop)
                .max()
                .unwrap_or(0),
            1,
            r,
        )
    });
    let mut nearest: Vec<_> = nodes.chain(edges).collect();
    nearest.sort_by_key(|&(hop, order, r)| (hop, order, &r.id));
    known.extend(nearest.into_iter().map(|(.., r)| r));
    bounded(limit, known)
}

fn sightlines(snap: &Snapshot, place_id: &str, max_hops: usize, limit: usize) -> SliceResult {
    let place = |id: &str| snap.get(id).filter(|r| matches!(r.body, Body::Place(_)));
    let Some(start) = place(place_id) else {
        return SliceResult::default();
    };
    let doors: Vec<_> = snap
        .edges()
        .filter(|(_, e)| e.rel == Rel::ConnectedTo)
        .collect();
    let blocked: HashSet<(&str, &str)> = doors
        .iter()
        .filter(|(_, e)| {
            matches!(
                e.props.get("door").and_then(|v| v.as_str()),
                Some("closed" | "locked")
            )
        })
        .flat_map(|(_, e)| {
            [
                (e.src.as_str(), e.dst.first()),
                (e.dst.first(), e.src.as_str()),
            ]
        })
        .collect();
    let mut outgoing: HashMap<&str, Vec<(&Record, &Edge)>> = HashMap::new();
    for (r, e) in snap.edges() {
        if e.rel == Rel::SoundBleedsTo
            || (e.rel == Rel::SightlineTo && !blocked.contains(&(e.src.as_str(), e.dst.first())))
        {
            outgoing.entry(&e.src).or_default().push((r, e));
        }
    }
    let mut found = vec![start];
    let mut seen = HashSet::from([start.id.as_str()]);
    let mut queue = VecDeque::from([(start.id.as_str(), 0)]);
    while let Some((id, depth)) = queue.pop_front() {
        if depth >= max_hops {
            continue;
        }
        for &(r, e) in outgoing.get(id).into_iter().flatten() {
            let Some(to) = place(e.dst.first()) else {
                continue;
            };
            found.push(r);
            if seen.insert(&to.id) {
                found.push(to);
                queue.push_back((&to.id, depth + 1));
            }
        }
    }
    found.extend(
        doors
            .into_iter()
            .filter(|(_, e)| seen.contains(e.src.as_str()) && seen.contains(e.dst.first()))
            .map(|(r, _)| r),
    );
    bounded(limit, found)
}

/// The page each Thread last came up on, as of `page`. A Thread never touched is absent.
///
/// That is the author's `last_touched_page`, unless it is still ahead of `page`; otherwise the latest dated Event
/// that the Thread names, that an edge ties to it, or that foreshadows or pays off its setup or payoff.
fn last_touched_pages(snap: &Snapshot, page: Option<i64>) -> HashMap<&str, i64> {
    let by_then = |at: &i64| page.is_none_or(|page| *at <= page);
    let mut tied: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut echoes: HashMap<&str, Vec<&str>> = HashMap::new();
    for (_, e) in snap.edges() {
        for dst in e.dst.iter() {
            for (a, b) in [(e.src.as_str(), dst), (dst, e.src.as_str())] {
                tied.entry(a).or_default().push(b);
                if matches!(e.rel, Rel::Foreshadows | Rel::PayoffFor) {
                    echoes.entry(a).or_default().push(b);
                }
            }
        }
    }
    snap.threads()
        .filter_map(|(r, t)| {
            if let Some(at) = t.last_touched_page.filter(by_then) {
                return Some((r.id.as_str(), at));
            }
            let ends = || {
                [&t.setup_event_id, &t.payoff_event_id]
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
            };
            let linked = ends()
                .chain(t.closed_by.iter().map(String::as_str))
                .chain(tied.get(r.id.as_str()).into_iter().flatten().copied())
                .chain(ends().filter_map(|x| echoes.get(x)).flatten().copied());
            let last = linked
                .filter_map(|x| snap.event(x)?.t_page)
                .filter(by_then)
                .max()?;
            Some((r.id.as_str(), last))
        })
        .collect()
}

/// Unresolved Threads of the given tier, and setups nothing has paid off, most pressing first.
///
/// A `foreshadows` edge belongs to the Thread at either end, or else to the Threads its source sets up, and is
/// listed only with them. One that belongs to no Thread counts as promised.
fn open_setups(
    snap: &Snapshot,
    page: Option<i64>,
    tier: Tier,
    include_overdue: bool,
    limit: usize,
) -> SliceResult {
    let mut set_up_by: HashMap<&str, Vec<&str>> = HashMap::new();
    for (r, t) in snap.threads() {
        if let Some(setup) = &t.setup_event_id {
            set_up_by.entry(setup).or_default().push(&r.id);
        }
    }
    let touched = last_touched_pages(snap, page);
    let mut notes = Notes::new();
    let mut wanted = Vec::new();
    for (r, t) in snap
        .threads()
        .filter(|(_, t)| tier.covers(t.commitment) && t.is_open())
    {
        let note = notes.entry(r.id.clone()).or_default();
        let last = touched.get(r.id.as_str());
        if let Some(last) = last {
            note.insert("last_touched_page".into(), json!(last));
        }
        let (mut overdue, mut stale) = (false, 0);
        if let Some(page) = page {
            if let Some(last) = last {
                stale = page - last;
                note.insert("stale_pages".into(), json!(stale));
            }
            if include_overdue {
                let paid = t.payoff_event_id.as_deref().and_then(|id| snap.node(id));
                overdue = t.target_payoff_page.is_some_and(|at| page > at) && paid.is_none();
                note.insert("overdue".into(), json!(overdue));
            }
        }
        wanted.push((!overdue, Reverse(stale), r));
    }
    wanted.sort_by_key(|&(on_time, stale, r)| (on_time, stale, &r.id));

    let is_wanted = |id: &str| notes.contains_key(id);
    let is_thread = |id: &str| matches!(snap.get(id), Some(r) if matches!(r.body, Body::Thread(_)));
    let listed = |e: &Edge| {
        if is_thread(&e.src) || is_thread(e.dst.first()) {
            return is_wanted(&e.src) || is_wanted(e.dst.first());
        }
        match set_up_by.get(e.src.as_str()) {
            Some(owners) => owners.iter().any(|id| is_wanted(id)),
            None => tier.covers(Commitment::Promised),
        }
    };
    let revealed: HashSet<_> = snap
        .disclosures()
        .filter(|(_, x, p)| {
            x.reliability == Reliability::Reliable && page.is_none_or(|end| *p <= end)
        })
        .map(|(_, x, _)| x.target.as_str())
        .chain(
            snap.events()
                .filter(|(_, e)| e.t_page.is_some())
                .map(|(r, _)| r.id.as_str()),
        )
        .collect();
    let paid: HashSet<(&str, &str)> = snap
        .edges()
        .filter(|(_, e)| e.rel == Rel::PayoffFor && snap.node(&e.src).is_some())
        .map(|(_, e)| (e.dst.first(), e.src.as_str()))
        .collect();
    let mut found: Vec<_> = wanted.into_iter().map(|(.., r)| r).collect();
    for (r, e) in snap.edges().filter(|(_, e)| e.rel == Rel::Foreshadows) {
        if let Some(setup) = snap.node(&e.src) {
            if !revealed.contains(e.dst.first())
                && !paid.contains(&(e.src.as_str(), e.dst.first()))
                && listed(e)
            {
                found.extend([r, setup]);
            }
        }
    }
    bounded(limit, found).with_notes(notes)
}

/// Threads whose setup must still be planted in earlier pages, earliest deadline first.
///
/// A Thread whose payoff is already written still needs its plant; a dropped, parked or refuted one does not. A
/// setup without a page is not planted yet.
fn needs_plant(snap: &Snapshot, before_page: Option<i64>, limit: usize) -> SliceResult {
    let mut queue = Vec::new();
    let mut notes = Notes::new();
    for (r, t) in snap.threads() {
        let Some(cutoff) = t.needs_plant_before_page else {
            continue;
        };
        if t.commitment == Commitment::Dropped
            || matches!(t.status, ThreadStatus::Parked | ThreadStatus::Refuted)
            || before_page.is_some_and(|page| cutoff > page)
        {
            continue;
        }
        let setup = t.setup_event_id.as_deref().and_then(|id| snap.node(id));
        let page = setup.and_then(|s| snap.event(&s.id)?.t_page);
        if page.is_some_and(|page| page < cutoff) {
            continue;
        }
        let state = match (setup, page) {
            (None, _) => "none".into(),
            (_, None) => "no page".into(),
            (_, Some(page)) => format!("page {page}"),
        };
        let note = notes.entry(r.id.clone()).or_default();
        note.insert("plant_before_page".into(), json!(cutoff));
        note.insert("setup".into(), json!(state));
        queue.push((cutoff, r, setup));
    }
    queue.sort_by_key(|&(cutoff, r, _)| (cutoff, &r.id));
    let threads = queue.iter().map(|&(_, r, _)| r);
    let setups = queue.iter().filter_map(|&(.., setup)| setup);
    bounded(limit, threads.chain(setups)).with_notes(notes)
}

/// Whether a delivery or hearable saying has let this character know or suspect the fact by then.
fn told(
    snap: &Snapshot,
    char_id: &str,
    fact_id: &str,
    by_story: Option<i64>,
    frame: Option<&str>,
) -> bool {
    snap.beliefs().any(|(r, b)| {
        if r.frame_id.as_deref() != frame
            || b.holder != char_id
            || b.target != fact_id
            || matches!(
                b.epistemic_state,
                Epistemic::Unaware | Epistemic::BelievesFalse
            )
        {
            return false;
        }
        let Some(src) = b.delivery_id.as_deref().and_then(|id| snap.get(id)) else {
            return false;
        };
        let (ok, when) = match &src.body {
            Body::Delivery(d) => (
                d.recipient_id == char_id && src.frame_id == r.frame_id,
                r.valid_from_story.max(d.t_story),
            ),
            Body::Saying(s) => (
                s.authorizes(src, r, b, |id| snap.get(id)),
                Floors::of(r, &snap.records).story,
            ),
            _ => (false, None),
        };
        ok && !matches!((when, by_story), (Some(when), Some(by)) if when > by)
    })
}

/// Planned Events and Threads that are not ready to draft, then the scaffolding still standing.
///
/// Planned means tentative, or later than `page`: an Event past that page, or an unresolved Thread whose payoff is.
/// A beat is not ready while it depends on an unsettled Fact, or while someone acts on a secret Fact that no
/// delivery has told them. `what_if` also holds the hypothetical records.
fn readiness(snap: &Snapshot, what_if: &Snapshot, page: Option<i64>, limit: usize) -> SliceResult {
    let ahead = |at: Option<i64>| matches!((at, page), (Some(at), Some(page)) if at > page);
    let tentative = |r: &Record| r.canon_status == Status::Tentative;
    let planned = |r: &Record| match &r.body {
        Body::Event(e) => tentative(r) || ahead(e.t_page),
        Body::Thread(t) => {
            let payoff = t.payoff_event_id.as_deref().and_then(|id| snap.event(id));
            t.commitment != Commitment::Dropped
                && t.is_open()
                && (tentative(r)
                    || ahead(t.target_payoff_page)
                    || ahead(payoff.and_then(|e| e.t_page)))
        }
        _ => false,
    };
    let mut needs: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for (_, e) in snap.edges() {
        match e.rel {
            Rel::DependsOn | Rel::CausedBy => needs.entry(&e.src).or_default().extend(e.dst.iter()),
            Rel::Enables => needs
                .entry(e.dst.first())
                .or_default()
                .extend([e.src.as_str()]),
            _ => continue,
        };
    }

    let mut beats: Vec<_> = snap.nodes().filter(|r| planned(r)).collect();
    beats.sort_by_key(|r| (r.event_page().is_none(), r.event_page(), &r.id));
    let mut notes = Notes::new();
    let (mut not_ready, mut causes) = (Vec::new(), Vec::new());
    for beat in beats {
        let mut unsettled = Vec::new();
        let mut untold = Map::new();
        for &id in needs.get(beat.id.as_str()).into_iter().flatten() {
            let Some(r) = snap.node(id).or_else(|| what_if.node(id)) else {
                continue;
            };
            let Body::Fact(f) = &r.body else { continue };
            let settled = r.canon_status == Status::Committed;
            if !settled {
                unsettled.push(id);
            }
            let mut unaware: Vec<&str> = Vec::new();
            if let (Visibility::Secret, Body::Event(e)) = (f.visibility, &beat.body) {
                if beat.frame_id == r.frame_id {
                    for c in &e.actors {
                        if !unaware.contains(&c.as_str())
                            && !told(snap, c, id, e.t_story, beat.frame_id.as_deref())
                        {
                            unaware.push(c);
                        }
                    }
                }
            }
            if !settled || !unaware.is_empty() {
                causes.push(r);
            }
            if !unaware.is_empty() {
                untold.insert(id.into(), json!(unaware));
            }
        }
        let mut note = Map::new();
        if !unsettled.is_empty() {
            note.insert("unsettled_facts".into(), json!(unsettled));
        }
        if !untold.is_empty() {
            note.insert("never_told".into(), untold.into());
        }
        if !note.is_empty() {
            notes.insert(beat.id.clone(), note);
            not_ready.push(beat);
        }
    }
    let standing: Vec<_> = snap.records.values().filter(|r| r.scaffolding).collect();
    let totals = BTreeMap::from([
        ("not_ready", not_ready.len()),
        ("scaffolding", standing.len()),
    ]);
    let found = not_ready.into_iter().chain(causes).chain(standing);
    SliceResult {
        totals,
        ..bounded(limit, found).with_notes(notes)
    }
}

fn reader_knows(snap: &Snapshot, limit: usize) -> SliceResult {
    let mut disclosed: Vec<_> = snap
        .reader_assertions()
        .filter(|(_, x)| x.exposure != Exposure::Withheld)
        .filter(|(_, x)| !snap.get(&x.target).is_some_and(Record::is_author_only))
        .collect();
    disclosed.sort_by_key(|(r, x)| (x.revealed_at_page.is_none(), x.revealed_at_page, &r.id));
    let found = disclosed
        .into_iter()
        .flat_map(|(r, x)| [Some(r), snap.get(&x.target)]);
    bounded(limit, found.flatten())
}

pub(crate) type Dependencies<'a> = HashMap<&'a str, Vec<(&'a str, Option<&'a Record>)>>;

/// Each record's direct dependents (`forward`) or dependencies, with the edge that says so.
pub(crate) fn dependency_links(snap: &Snapshot, forward: bool) -> Dependencies<'_> {
    let mut links = Dependencies::new();
    visit_dependencies(snap, |link| {
        if !link.explains() {
            return;
        }
        let (parent, child, edge) = (link.from, link.to, link.edge);
        let (from, to) = if forward {
            (parent, child)
        } else {
            (child, parent)
        };
        // Forward, the edge itself already appears as a dependent of each endpoint.
        links
            .entry(from)
            .or_default()
            .push((to, if forward { None } else { edge }));
    });
    links
}

/// Follow `links` from one record.
fn trace(
    snap: &Snapshot,
    target: &str,
    links: &Dependencies,
    max_hops: usize,
    limit: usize,
) -> SliceResult {
    let Some(root) = snap.get(target) else {
        return SliceResult::default();
    };
    let mut found = vec![root];
    if max_hops > 0 {
        let mut counterparts = BTreeSet::new();
        for (_, p) in snap.parallels() {
            if p.pieces().any(|id| id == target) {
                counterparts.extend(p.pieces().filter(|&id| id != target));
            }
        }
        found.extend(counterparts.into_iter().filter_map(|id| snap.get(id)));
    }
    let mut seen = HashSet::from([root.id.as_str()]);
    let mut queue = VecDeque::from([(root.id.as_str(), 0)]);
    while let Some((id, depth)) = queue.pop_front() {
        if depth >= max_hops {
            continue;
        }
        for &(to, edge) in links.get(id).into_iter().flatten() {
            let Some(r) = snap.get(to) else { continue };
            if seen.insert(&r.id) {
                found.push(r);
                queue.push_back((&r.id, depth + 1));
            }
            found.extend(edge);
        }
    }
    bounded(limit, found)
}

/// A Part and the Parts right inside it, with what can be counted of each. With no target, the Parts at the top of the
/// outline. The limit keeps the ones that come first in reading order.
fn shape(snap: &Snapshot, telling: &Telling, target: &str, limit: usize) -> SliceResult {
    let root = if target.is_empty() {
        None
    } else {
        snap.get(target)
    };
    let inside = telling.layout.children(target).iter();
    let result = bounded(
        limit,
        root.into_iter().chain(inside.filter_map(|id| snap.get(id))),
    );
    let ids = result.snapshot.records.keys();
    let notes = ids
        .map(|id| {
            let mut note = telling.counts(id);
            if let Some(join) = telling.join(id) {
                note.insert("join".into(), join);
            }
            (id.clone(), note)
        })
        .collect();
    result.with_notes(notes)
}

fn relations(snap: &Snapshot, entity_id: &str, kind: Option<&str>, limit: usize) -> SliceResult {
    let Some(root) = snap.get(entity_id) else {
        return SliceResult::default();
    };
    let mut found = vec![root];
    for (r, e) in snap.edges() {
        if e.src != root.id && !e.dst.contains(&root.id) {
            continue;
        }
        if let Some(kind) = kind {
            if word(&e.rel) != kind && e.props.get("kind").and_then(|v| v.as_str()) != Some(kind) {
                continue;
            }
        }
        if let Some(src) = snap.get(&e.src) {
            if e.dst.iter().all(|d| snap.get(d).is_some()) {
                found.extend([r, src]);
                found.extend(e.dst.iter().filter_map(|d| snap.get(d)));
            }
        }
    }
    bounded(limit, found)
}
