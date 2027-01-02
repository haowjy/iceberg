//! What each Part of the telling holds, counted from the pages that other records already give.
//!
//! These are counts, not verdicts. A quiet stretch may be deliberate, and no view says that one is dull.
use super::*;
use crate::projections::author_ids;
use crate::schema::*;
use serde_json::{json, Map, Value};

/// The pages a Part covers: from its first page up to, and not including, its last.
pub(crate) type Stretch = (i64, Option<i64>);

pub(crate) fn within((from, until): Stretch, page: i64) -> bool {
    from <= page && until.is_none_or(|until| page < until)
}

/// The Parts as a tree, each with the pages it covers.
///
/// A Part runs until the next one beside it starts, or until the Part around it ends. Where two claims on a page
/// disagree, none of the Parts involved is given any pages.
pub(crate) struct Layout<'a> {
    pub(crate) parts: BTreeMap<&'a str, &'a Part>,
    /// In reading order, those without a page last. A Part that no other holds is under "".
    children: HashMap<&'a str, Vec<&'a str>>,
    /// Innermost Part from each change of page range. "" marks a gap at the top level.
    pages: BTreeMap<i64, &'a str>,
    pub(crate) stretches: HashMap<&'a str, Stretch>,
    /// A Part whose start fits none of the pages left to it, and the Part it disagrees with.
    pub clashes: Vec<(&'a str, &'a str)>,
}

impl<'a> Layout<'a> {
    pub fn new(parts: impl Iterator<Item = (&'a str, &'a Part)>) -> Self {
        let mut layout = Self {
            parts: parts.collect(),
            children: HashMap::new(),
            pages: BTreeMap::new(),
            stretches: HashMap::new(),
            clashes: Vec::new(),
        };
        for &id in layout.parts.keys() {
            let parent = layout.parent(id).unwrap_or("");
            layout.children.entry(parent).or_default().push(id);
        }
        // Parents before children. What is caught in a cycle hangs from nothing, so it is never reached.
        let mut order = vec![""];
        let mut at = 0;
        while let Some(&id) = order.get(at) {
            order.extend(layout.children(id));
            at += 1;
        }
        let mut starts: HashMap<&str, i64> = HashMap::new();
        for &id in order.iter().rev() {
            let own = layout.parts.get(id);
            let inside = layout.children(id);
            let child_start = || inside.iter().filter_map(|c| starts.get(c)).min().copied();
            if let Some(from) = own.and_then(|p| p.from_page).or_else(child_start) {
                starts.insert(id, from);
            }
        }
        for siblings in layout.children.values_mut() {
            siblings.sort_by_key(|id| (!starts.contains_key(id), starts.get(id), *id));
        }
        layout.stretches.insert("", (i64::MIN, None));
        for &parent in &order {
            let Some(&around) = layout.stretches.get(parent) else {
                continue;
            };
            let mut placed: Vec<(i64, &str)> = Vec::new();
            for &id in layout.children.get(parent).into_iter().flatten() {
                match starts.get(id) {
                    Some(&from) if within(around, from) => placed.push((from, id)),
                    Some(_) => layout.clashes.push((id, parent)),
                    None => {}
                }
            }
            let mut until = around.1;
            for together in placed.chunk_by(|a, b| a.0 == b.0).rev() {
                let (from, first) = together[0];
                // Children are visited after their parents, so a deeper start
                // on the same page wins. A clash leaves only the parent.
                if together.len() == 1 {
                    layout.stretches.insert(first, (from, until));
                    layout.pages.insert(from, first);
                } else {
                    layout.pages.insert(from, parent);
                    layout
                        .clashes
                        .extend(together[1..].iter().map(|(_, id)| (*id, first)));
                }
                until = Some(from);
            }
        }
        layout
    }

    pub(crate) fn parent(&self, id: &str) -> Option<&'a str> {
        let parent = self.parts.get(id)?.parent_id.as_deref()?;
        self.parts.get_key_value(parent).map(|(id, _)| *id)
    }

    /// The Parts right inside one, in reading order. Inside "" are those that no other Part holds.
    pub fn children(&self, id: &str) -> &[&'a str] {
        self.children.get(id).map_or(&[], Vec::as_slice)
    }

    /// The Part and everything nested in it.
    pub(crate) fn family(&self, id: &'a str) -> HashSet<&'a str> {
        let mut family = HashSet::from([id]);
        let mut queue = vec![id];
        while let Some(id) = queue.pop() {
            queue.extend(self.children(id).iter().filter(|c| family.insert(c)));
        }
        family
    }

    /// The Part and every one around it, from innermost to outermost.
    pub(crate) fn ancestors(&self, id: &'a str) -> impl Iterator<Item = &'a str> + '_ {
        let mut seen = HashSet::new();
        std::iter::successors(Some(id), |id| self.parent(id)).take_while(move |&p| seen.insert(p))
    }

    /// Lowest Part that holds every site. An unplaced site leaves it unknown.
    pub fn common(&self, parts: impl IntoIterator<Item = Option<&'a str>>) -> Option<&'a str> {
        parts.into_iter().reduce(|a, b| self.lca(a?, b?)).flatten()
    }

    /// Lowest common ancestor of two Parts in the Part tree, or `None` if they share none.
    fn lca(&self, a: &'a str, b: &'a str) -> Option<&'a str> {
        if a == b {
            return Some(a);
        }
        let above_a: HashSet<_> = self.ancestors(a).collect();
        self.ancestors(b).find(|p| above_a.contains(p))
    }

    /// Walk `id` then its enclosing Parts until `pick` returns `Some`.
    fn inherit<T>(
        &self,
        id: &'a str,
        pick: impl Fn(&'a Part) -> Option<T>,
    ) -> Option<(T, &'a str)> {
        self.ancestors(id)
            .find_map(|id| Some((pick(self.parts.get(id)?)?, id)))
    }

    pub fn effective_seen_by(&self, id: &'a str) -> Option<(&'a str, &'a str)> {
        self.inherit(id, |p| p.seen_by.as_deref())
    }

    pub fn effective_level(&self, id: &'a str) -> Option<&'a str> {
        self.inherit(id, |p| (!p.level.is_empty()).then_some(p.level.as_str()))
            .map(|(level, _)| level)
    }

    pub fn innermost_at(&self, page: i64) -> Option<&'a str> {
        let (_, &id) = self.pages.range(..=page).next_back()?;
        (!id.is_empty()).then_some(id)
    }
}

/// The Parts of a snapshot, with what its other records put on their pages.
pub(crate) struct Telling<'a> {
    pub(crate) snap: &'a Snapshot,
    pub layout: Layout<'a>,
    steps: std::cell::OnceCell<HashMap<&'a str, Vec<Value>>>,
    ages: std::cell::OnceCell<crate::ages::Ages<'a>>,
    /// The first page to tell the reader each fact, link or hidden object.
    news: Vec<i64>,
    /// Unpaged records and the pages on which the reader, or a character, first gets each.
    given: HashMap<&'a str, i64>,
    told_late: HashMap<&'a str, i64>,
    reveals: HashMap<&'a str, i64>,
    questions: Vec<Question<'a>>,
    pub(crate) deps: crate::refactor::DepIndex<'a>,
    dated: std::cell::OnceCell<Vec<(i64, &'a str)>>,
}

struct Question<'a> {
    record: &'a Record,
    opened: Option<i64>,
    moves: Vec<i64>,
    ending: Ending<'a>,
}

impl Question<'_> {
    fn moves_in(&self, (from, until): Stretch) -> usize {
        let before = |page| self.moves.partition_point(|p| *p < page);
        until.map_or(self.moves.len(), before) - before(from)
    }

    fn open_at(&self, page: i64) -> bool {
        self.opened.is_some_and(|start| start < page)
            && match self.ending {
                Ending::At(end, _) => end >= page,
                Ending::Open | Ending::Unplaced => true,
                Ending::SetAside => false,
            }
    }
}

enum Ending<'a> {
    Open,
    At(i64, &'a str),
    /// It ends, or is meant to, on a page that nobody has written down.
    Unplaced,
    SetAside,
}

impl<'a> Telling<'a> {
    pub fn new(snap: &'a Snapshot) -> Self {
        let layout = Layout::new(snap.parts().map(|(r, p)| (r.id.as_str(), p)));

        // The same exclusions and dates as a reader's view, or the outline would place a reveal where no reader sees it.
        let author = author_ids(&snap.records);
        let first_page = |r: &Record| Floors::of(r, &snap.records).page;
        let mut shown = HashMap::new();
        let mut reveals = HashMap::new();
        for (r, x, page) in snap.disclosures() {
            let first = |map: &mut HashMap<_, i64>| {
                let p = map.entry(x.target.as_str()).or_insert(page);
                *p = page.min(*p);
            };
            if x.reliability == Reliability::Reliable {
                first(&mut reveals);
            }
            if !author.contains(&r.id) {
                first(&mut shown);
            }
        }
        // Events and Threads are counted as what they are.
        let is_news = |id: &str| match snap.get(id).map(|r| &r.body) {
            Some(Body::Object(o)) => o.concealed,
            Some(Body::Fact(_) | Body::Edge(_)) => true,
            _ => false,
        };
        let news = shown
            .iter()
            .filter_map(|(&id, &page)| is_news(id).then_some(page))
            .collect();

        let mut told: HashMap<(&str, &str), Option<i64>> = HashMap::new();
        for (r, d) in snap.deliveries() {
            if let Some(fact) = &d.fact_id {
                // Known from the start, or since nobody knows when, comes before every page.
                let page = first_page(r);
                let first = told.entry((&d.recipient_id, fact)).or_insert(page);
                *first = page.min(*first);
            }
        }
        for (r, s) in snap.sayings() {
            let Some(target) = s.open_target() else {
                continue;
            };
            if !matches!(snap.get(target).map(|t| &t.body), Some(Body::Fact(_))) {
                continue;
            }
            let present = s
                .event_id
                .as_deref()
                .and_then(|id| snap.event(id))
                .into_iter()
                .flat_map(Event::present_chars);
            let page = first_page(r);
            for recipient in s.to.iter().map(String::as_str).chain(present) {
                if recipient != s.speaker
                    && matches!(snap.get(recipient).map(|r| &r.body), Some(Body::Char(_)))
                    && s.heard_by(recipient, |id| snap.get(id))
                {
                    let first = told.entry((recipient, target.as_str())).or_insert(page);
                    *first = page.min(*first);
                }
            }
        }
        let unpaged = |id: &str| snap.event(id).is_none_or(|e| e.t_page.is_none());
        let told = told.into_iter().filter_map(|((_, f), p)| Some((f, p?)));
        let mut given = HashMap::new();
        for (id, page) in shown
            .iter()
            .map(|(&id, &p)| (id, p))
            .chain(told)
            .filter(|&(id, _)| unpaged(id))
        {
            let first = given.entry(id).or_insert(page);
            *first = page.min(*first);
        }

        // On a page, compare against the furthest point reached on *earlier* pages.
        // Each frame has a clock of its own. Learning an old fact doesn't advance the clock.
        type ClockRow<'a> = (i64, i64, &'a str, bool);
        let mut clocks_by_frame: HashMap<Option<&str>, Vec<ClockRow<'_>>> = HashMap::new();
        for (r, e) in snap.events() {
            if let (Some(page), Some(story)) = (e.t_page, e.t_story) {
                clocks_by_frame
                    .entry(r.frame_id.as_deref())
                    .or_default()
                    .push((page, story, r.id.as_str(), true));
            }
        }
        for (&id, &page) in &reveals {
            let r = &snap.records[id];
            if matches!(&r.body, Body::Fact(f) if f.is_canon() && f.truth_mode == Truth::Settled) {
                if let Some(date) = r.valid_from_story {
                    clocks_by_frame
                        .entry(r.frame_id.as_deref())
                        .or_default()
                        .push((page, date, id, false));
                }
            }
        }
        let mut told_late = HashMap::new();
        for mut clocks in clocks_by_frame.into_values() {
            clocks.sort_unstable();
            let mut latest = None;
            for (page, story, id, advances) in clocks {
                if latest.is_some_and(|latest| story < latest) {
                    told_late.insert(id, page);
                }
                if advances {
                    latest = latest.max(Some(story));
                }
            }
        }

        let on_page = |id: &'a str| {
            let r = snap.get(id)?;
            match &r.body {
                Body::Event(_) => Some((id, first_page(r)?)),
                Body::Part(_) => Some((id, layout.stretches.get(id)?.0)),
                _ => None,
            }
        };
        let mut tied: HashMap<&str, Vec<&str>> = HashMap::new();
        for (_, e) in snap.edges() {
            for dst in e.dst.iter() {
                tied.entry(&e.src).or_default().push(dst);
                tied.entry(dst).or_default().push(&e.src);
            }
        }
        let questions = snap
            .threads()
            .map(|(record, thread)| {
                let ended = thread
                    .closers()
                    .filter_map(|id| {
                        let rec = snap.get(id)?;
                        if rec.frame_id != record.frame_id {
                            return None;
                        }
                        on_page(id).or_else(|| Some((id.as_str(), *reveals.get(id.as_str())?)))
                    })
                    .max_by_key(|(_, page)| *page);
                let ending = match (ended, thread.status) {
                    (Some((id, page)), _) => Ending::At(page, id),
                    _ if thread.commitment == Commitment::Dropped => Ending::SetAside,
                    (_, ThreadStatus::Parked | ThreadStatus::Refuted) => Ending::SetAside,
                    (_, ThreadStatus::Resolved) => Ending::Unplaced,
                    _ if thread.closers().next().is_some() => Ending::Unplaced,
                    _ => Ending::Open,
                };
                let ends: HashSet<_> = thread
                    .setup_event_id
                    .iter()
                    .chain(thread.closers())
                    .map(String::as_str)
                    .collect();
                let moves: BTreeSet<_> = tied
                    .get(record.id.as_str())
                    .into_iter()
                    .flatten()
                    .filter(|&&id| !ends.contains(id))
                    .filter_map(|id| on_page(id))
                    .collect();
                let mut moves: Vec<_> = moves.into_iter().map(|(_, page)| page).collect();
                moves.sort_unstable();
                Question {
                    record,
                    opened: first_page(record),
                    moves,
                    ending,
                }
            })
            .collect();

        Self {
            snap,
            layout,
            steps: Default::default(),
            ages: Default::default(),
            news,
            given,
            told_late,
            reveals,
            questions,
            deps: crate::refactor::DepIndex::new(snap),
            dated: Default::default(),
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.layout.parts.contains_key(id)
    }

    /// Whether the Part's own pages are known. Without them, nothing in it can be counted.
    pub fn placed(&self, id: &str) -> bool {
        self.layout.stretches.contains_key(id)
    }

    /// A page inherited from a setup places a question for discussion.
    /// Only a date on the record itself puts it in the cut.
    pub fn location(&self, id: &str) -> Option<&'a str> {
        let place = |r: &'a Record| {
            if self.has(&r.id) {
                return Some(r.id.as_str());
            }
            let page = Floors::of(r, &self.snap.records)
                .page
                .or_else(|| self.given.get(r.id.as_str()).copied())?;
            self.layout.innermost_at(page)
        };
        place(self.snap.get(id)?).or_else(|| {
            let e = self.snap.edge(id)?;
            self.snap
                .get(&e.src)
                .and_then(place)
                .or_else(|| e.dst.iter().find_map(|d| self.snap.get(d).and_then(place)))
        })
    }

    pub fn contents(&self, id: &'a str) -> HashSet<&'a str> {
        let mut ids = self.layout.family(id);
        if let Some(&(from, until)) = self.layout.stretches.get(id) {
            let dated = self.dated.get_or_init(|| {
                let mut rows: Vec<_> = self
                    .snap
                    .records
                    .values()
                    .filter_map(|r| {
                        let p = r.placed_page(|id| {
                            self.snap
                                .get(id)
                                .and_then(|t| Floors::of(t, &self.snap.records).page)
                        })?;
                        Some((p, r.id.as_str()))
                    })
                    .collect();
                rows.sort_unstable_by_key(|r| r.0);
                rows
            });
            let start = dated.partition_point(|r| r.0 < from);
            let end = until.map_or(dated.len(), |p| dated.partition_point(|r| r.0 < p));
            ids.extend(dated[start..end].iter().map(|r| r.1));
        }
        ids
    }

    /// What crosses the cut before a Part, including causes or obstacles from other Parts.
    pub fn join(&self, id: &str) -> Option<Value> {
        let (&right, _) = self.layout.parts.get_key_value(id)?;
        let (page, _) = *self.layout.stretches.get(right)?;
        let parent = self.layout.parent(right).unwrap_or("");
        let siblings = self.layout.children(parent);
        let left = siblings.windows(2).find(|pair| pair[1] == right)?[0];
        if self.layout.stretches.get(left)?.1 != Some(page) {
            return None;
        }
        let sides = [self.contents(left), self.contents(right)];
        let part_for = |other: &'a str| -> Option<&'a str> {
            if sides[0].contains(other) {
                return Some(left);
            }
            if sides[1].contains(other) {
                return None;
            }
            let loc = self.location(other)?;
            if loc == right || self.layout.ancestors(loc).any(|a| a == right) {
                return None;
            }
            let target = self
                .layout
                .ancestors(loc)
                .find(|&a| self.layout.parent(a).unwrap_or("") == parent)
                .unwrap_or(loc);
            (target != right).then_some(target)
        };
        let mut shared = BTreeMap::new();
        let mut links = Vec::new();
        let mut grants = HashMap::new();
        let mut costs = Vec::new();
        let mut items = [BTreeMap::new(), BTreeMap::new()];
        for (side, ids) in sides.iter().enumerate() {
            for &id in ids {
                if let Some(event) = self.snap.event(id) {
                    items[side].extend(
                        event
                            .present_chars()
                            .filter(|c| {
                                matches!(self.snap.get(c).map(|r| &r.body), Some(Body::Char(_)))
                            })
                            .map(|c| (c, "people")),
                    );
                    if let Some(place) = &event.location_id {
                        items[side].insert(place.as_str(), "places");
                    }
                }
            }
        }
        for (r, line) in self.snap.sayings() {
            let Some(p) = Floors::of(r, &self.snap.records).page else {
                continue;
            };
            for (i, part) in [left, right].into_iter().enumerate() {
                if !within(self.layout.stretches[part], p) {
                    continue;
                }
                if matches!(
                    self.snap.get(&line.speaker).map(|r| &r.body),
                    Some(Body::Char(_))
                ) {
                    items[i].insert(&line.speaker, "people");
                }
                for id in [&line.target, &line.liken_as].into_iter().flatten() {
                    if matches!(self.snap.get(id).map(|r| &r.body), Some(Body::Image(_))) {
                        items[i].insert(id, "images");
                    }
                }
            }
        }
        let earlier = |part: &str| {
            self.layout
                .stretches
                .get(part)
                .is_some_and(|&(from, _)| from < page)
        };
        for (r, e) in self.snap.edges() {
            use Rel::*;
            let src = e.src.as_str();
            let dst = e.dst.first();
            let from_left = sides[0].contains(src);
            let from_right = sides[1].contains(src);
            let to_right = sides[1].contains(dst);
            let causal = match e.rel {
                CausedBy if from_right => {
                    let source_part = if e.dst.iter().any(|id| part_for(id) == Some(left)) {
                        Some(left)
                    } else {
                        e.dst.iter().find_map(&part_for)
                    };
                    source_part.map(|from| {
                        let cause_page = e
                            .dst
                            .iter()
                            .filter_map(|id| {
                                Floors::of(self.snap.get(id)?, &self.snap.records).page
                            })
                            .max();
                        (src, from, cause_page)
                    })
                }
                Enables if to_right => part_for(src).map(|from| {
                    let cause_page = self
                        .snap
                        .get(src)
                        .and_then(|rec| Floors::of(rec, &self.snap.records).page);
                    (dst, from, cause_page)
                }),
                Hinders => {
                    let other = if to_right {
                        part_for(src)
                    } else if from_right {
                        part_for(dst)
                    } else {
                        None
                    };
                    if let Some(from) = other.filter(|&p| p == left || earlier(p)) {
                        let mut link = json!({"kind":"but", "edge":r.id});
                        if from != left {
                            link["from"] = json!(from);
                        }
                        links.push(link);
                    }
                    None
                }
                _ => None,
            };
            if let Some((effect, from, cause_page)) = causal {
                let effect_page = self
                    .snap
                    .get(effect)
                    .and_then(|rec| rec.own_dates().page)
                    .unwrap_or(page);
                let revealed = self.reveals.get(r.id.as_str()).copied().max(cause_page);
                let mut link = match revealed {
                    Some(p) if p > effect_page => {
                        json!({"kind":"why later", "edge":r.id, "page":p})
                    }
                    _ => json!({"kind":"because","edge":r.id}),
                };
                if from != left {
                    link["from"] = json!(from);
                }
                links.push(link);
            }
            if from_left && e.rel == Grants {
                grants.insert(dst, &r.id);
            }
            if from_right && e.rel == Costs && !e.props.contains_key("price") {
                costs.push((dst, &r.id));
            }
            let kind = match e.rel {
                Evokes => "images",
                Grants | Advances | Costs | Ends | Hinders
                    if matches!(self.snap.get(dst).map(|r| &r.body), Some(Body::Want(_))) =>
                {
                    "wants"
                }
                _ => continue,
            };
            if from_left {
                items[0].insert(dst, kind);
            }
            if from_right {
                items[1].insert(dst, kind);
            }
        }
        for (want, cost) in costs {
            if let Some(grant) = grants.get(want) {
                links.push(json!({"kind":"but","grants":grant,"costs":cost,"want":want}));
            }
        }
        if links.is_empty() {
            links.push(json!({"kind":"then"}));
        }
        for (id, kind) in &items[0] {
            if items[1].contains_key(id) {
                shared.entry(*kind).or_insert_with(Vec::new).push(*id);
            }
        }
        for q in &self.questions {
            if q.open_at(page) {
                shared
                    .entry("questions")
                    .or_default()
                    .push(q.record.id.as_str());
            }
        }
        Some(json!({"from":left, "links":links, "shared":shared}))
    }

    pub fn questions(&self, target: &str, limit: usize) -> Result<SliceResult, ProjectionError> {
        let mut rows = Vec::new();
        let mut asked = HashSet::new();
        for q in &self.questions {
            let Body::Thread(t) = &q.record.body else {
                unreachable!()
            };
            if !target.is_empty() && target != q.record.id {
                continue;
            }
            let page = q.opened;
            if page.is_none() && target.is_empty() {
                continue;
            }
            let mut note = json!({"page":page, "setup":t.setup_event_id});
            let start = Floors::of(q.record, &self.snap.records).story;
            if let Some(page) = page {
                asked.extend(
                    t.closers()
                        .map(String::as_str)
                        .filter(|id| self.told_late.get(id).is_some_and(|&p| p >= page)),
                );
            }
            if let Ending::At(end, id) = q.ending {
                note["answer"] = json!(id);
                note["answered"] = json!(end);
                let answer = &self.snap.records[id];
                if let (Some(a), Some(b)) = (start, Floors::of(answer, &self.snap.records).story) {
                    if a != b
                        && page.is_some_and(|page| end >= page)
                        && answer.frame_id == q.record.frame_id
                    {
                        note["kind"] = json!(if a < b { "suspense" } else { "curiosity" });
                    }
                }
            }
            rows.push((page, q.record, note));
            let Some(page) = page else { continue };
            if target.is_empty() {
                continue;
            }
            for (&id, &(from, until)) in &self.layout.stretches {
                if id.is_empty()
                    || self
                        .layout
                        .children(id)
                        .iter()
                        .any(|c| self.layout.stretches.contains_key(c))
                    || until.is_some_and(|p| p <= page)
                    || (from > page && !q.open_at(from))
                {
                    continue;
                }
                let here = |p| within((from, until), p);
                let motion = if matches!(q.ending, Ending::At(p, _) if here(p)) {
                    "answers"
                } else if here(page) {
                    "opens"
                } else if q.moves_in((from, until)) > 0 {
                    "moves"
                } else {
                    "leaves alone"
                };
                rows.push((
                    Some(from),
                    &self.snap.records[id],
                    json!({"page":from,"question":target,"action":motion}),
                ));
            }
        }
        if target.is_empty() {
            for (&id, &page) in &self.told_late {
                if !asked.contains(id) {
                    rows.push((
                        Some(page),
                        &self.snap.records[id],
                        json!({"page":page,"kind":"surprise"}),
                    ));
                }
            }
        } else if !matches!(
            self.snap.get(target).map(|r| &r.body),
            Some(Body::Thread(_))
        ) {
            return Err(ProjectionError::Invalid(format!(
                "questions needs a Thread, not {target}"
            )));
        }
        rows.sort_by_key(|(p, r, _)| (r.id != target, p.is_none(), *p, &r.id));
        let mut result = crate::slices::bounded(limit, rows.iter().map(|(_, r, _)| *r));
        for (_, r, note) in rows.into_iter().take(limit) {
            result
                .notes
                .insert(r.id.clone(), note.as_object().unwrap().clone());
        }
        Ok(result)
    }

    /// What can be counted of one Part. What its records do not say is left out, never guessed.
    pub fn counts(&self, id: &str) -> Map<String, Value> {
        let mut note = Map::new();
        let Some((&id, part)) = self.layout.parts.get_key_value(id) else {
            return note;
        };
        if let Some(level) = self.layout.effective_level(id) {
            note.insert("level".into(), json!(level));
        }
        if let Some((voice, _)) = self.layout.inherit(id, |p| p.voice.as_deref()) {
            note.insert("voice".into(), json!(voice));
        }
        if let Some((seen_by, _)) = self.layout.effective_seen_by(id) {
            note.insert("seen_by".into(), json!(seen_by));
        }
        if let Some((distance, _)) = self.layout.inherit(id, |p| p.distance) {
            note.insert("distance".into(), json!(distance));
        }
        if let Some((pace, _)) = self.layout.inherit(id, |p| p.pace) {
            note.insert("pace".into(), json!(pace));
        }
        if let Some(dominant) = &part.dominant {
            note.insert("dominant".into(), json!(dominant));
        }
        let inside = self.layout.children(id).len();
        if inside > 0 {
            note.insert("parts".into(), json!(inside));
        }
        let Some(&stretch) = self.layout.stretches.get(id) else {
            note.insert("unplaced".into(), json!(true));
            return note;
        };
        if let Some(steps) = self
            .steps
            .get_or_init(|| crate::schemes::earlier_steps(self.snap, &self.layout))
            .get(id)
        {
            note.insert("steps".into(), json!(steps));
        }
        let here = |page: i64| within(stretch, page);
        let (mut turns, mut texture, mut late) = (0, 0, 0);
        let (mut first, mut last) = (None::<i64>, None::<i64>);
        let mut clock_frame: Option<Option<&str>> = None;
        let mut mixed_clocks = false;
        let mut last_seen = BTreeMap::new();
        for (r, e) in self
            .snap
            .events()
            .filter(|(_, e)| e.t_page.is_some_and(here))
        {
            match e.role {
                EventRole::TurningPoint => turns += 1,
                EventRole::Texture => texture += 1,
            }
            late += usize::from(self.told_late.contains_key(r.id.as_str()));
            if let Some(at) = e.t_story {
                let frame = r.frame_id.as_deref();
                if frame.is_none() {
                    for who in e.present_chars() {
                        last_seen
                            .entry(who)
                            .and_modify(|t| *t = at.max(*t))
                            .or_insert(at);
                    }
                }
                match clock_frame {
                    None => clock_frame = Some(frame),
                    Some(prev) if prev != frame => mixed_clocks = true,
                    _ => {}
                }
                first = Some(first.map_or(at, |t| t.min(at)));
                last = last.max(Some(at));
            }
        }
        if mixed_clocks {
            first = None;
            last = None;
        }
        let news = self.news.iter().filter(|&&page| here(page)).count();
        let by_end = |page: i64| stretch.1.is_none_or(|until| page < until);
        let (mut opens, mut moves, mut closes, mut open_at_end, mut unplaced) = (0, 0, 0, 0, 0);
        for t in &self.questions {
            if let Some(page) = t.opened {
                opens += usize::from(here(page));
                if by_end(page) {
                    match t.ending {
                        Ending::Open => open_at_end += 1,
                        Ending::At(end, _) if !by_end(end) => open_at_end += 1,
                        Ending::Unplaced => unplaced += 1,
                        _ => {}
                    }
                }
            }
            moves += t.moves_in(stretch);
            if let Ending::At(end, _) = t.ending {
                closes += usize::from(here(end));
            }
        }
        // An outline that stops here is not an empty stretch of story.
        let used = self.used_elsewhere(id);
        if turns + texture + news + opens + moves + closes == 0 {
            if used > 0 {
                note.insert("used_elsewhere".into(), json!(used));
            }
            note.insert("nothing_recorded".into(), json!(true));
            return note;
        }
        for (name, n) in [
            ("turns", turns),
            ("texture", texture),
            ("news", news),
            ("opens", opens),
            ("moves", moves),
            ("closes", closes),
            ("open_at_end", open_at_end),
        ] {
            note.insert(name.into(), json!(n));
        }
        if unplaced > 0 {
            note.insert("closing_unplaced".into(), json!(unplaced));
        }
        if late > 0 {
            note.insert("told_late".into(), json!(late));
        }
        if let (Some(first), Some(last)) = (first, last) {
            note.insert("story_time".into(), json!(last.abs_diff(first)));
        }
        let ages = self
            .ages
            .get_or_init(|| crate::ages::Ages::of(self.snap.records.values()));
        let ages: Map<_, _> = last_seen
            .into_iter()
            .filter_map(|(who, at)| Some((who.to_string(), json!(ages.at(who, at)?))))
            .collect();
        if !ages.is_empty() {
            note.insert("ages".into(), json!(ages));
        }
        note.insert("used_elsewhere".into(), json!(used));
        note
    }
}
