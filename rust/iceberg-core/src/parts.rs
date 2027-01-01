//! What each Part of the telling holds, counted from the pages that other records already give.
//!
//! These are counts, not verdicts. A quiet stretch may be deliberate, and no view says that one is dull.
use super::*;
use crate::projections::author_ids;
use crate::schema::*;
use serde_json::{json, Map, Value};

/// The pages a Part covers: from its first page up to, and not including, its last.
type Stretch = (i64, Option<i64>);

fn within((from, until): Stretch, page: i64) -> bool {
    from <= page && until.is_none_or(|until| page < until)
}

/// The Parts as a tree, each with the pages it covers.
///
/// A Part runs until the next one beside it starts, or until the Part around it ends. Where two claims on a page
/// disagree, none of the Parts involved is given any pages.
pub(crate) struct Layout<'a> {
    parts: BTreeMap<&'a str, &'a Part>,
    /// In reading order, those without a page last. A Part that no other holds is under "".
    children: HashMap<&'a str, Vec<&'a str>>,
    stretches: HashMap<&'a str, Stretch>,
    /// Its own count, or else the sum of its Parts' when all of them have one.
    words: HashMap<&'a str, u64>,
    /// A Part whose start fits none of the pages left to it, and the Part it disagrees with.
    pub clashes: Vec<(&'a str, &'a str)>,
}

impl<'a> Layout<'a> {
    pub fn new(parts: impl Iterator<Item = (&'a str, &'a Part)>) -> Self {
        let mut layout = Self {
            parts: parts.collect(),
            children: HashMap::new(),
            stretches: HashMap::new(),
            words: HashMap::new(),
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
        for id in order.iter().rev() {
            let own = layout.parts.get(id).and_then(|p| p.from_page);
            let inside = || layout.children(id).iter().filter_map(|c| starts.get(c));
            if let Some(from) = own.or_else(|| inside().min().copied()) {
                starts.insert(id, from);
            }
            let inside = layout.children(id);
            let sum = || {
                let mut words = inside.iter().map(|c| layout.words.get(c));
                words.try_fold(0u64, |sum, n| sum.checked_add(*n?))
            };
            let own = layout.parts.get(id).and_then(|p| p.words);
            if let Some(words) = own.or_else(|| sum().filter(|_| !inside.is_empty())) {
                layout.words.insert(id, words);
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
                if let [_, rest @ ..] = together {
                    layout
                        .clashes
                        .extend(rest.iter().map(|(_, id)| (*id, first)));
                    if rest.is_empty() {
                        layout.stretches.insert(first, (from, until));
                    }
                }
                until = Some(from);
            }
        }
        layout
    }

    fn parent(&self, id: &str) -> Option<&'a str> {
        let parent = self.parts.get(id)?.parent_id.as_deref()?;
        self.parts.get_key_value(parent).map(|(id, _)| *id)
    }

    /// The Parts right inside one, in reading order. Inside "" are those that no other Part holds.
    pub fn children(&self, id: &str) -> &[&'a str] {
        self.children.get(id).map_or(&[], Vec::as_slice)
    }

    /// The Part and everything nested in it.
    fn family(&self, id: &'a str) -> HashSet<&'a str> {
        let mut family = HashSet::from([id]);
        let mut queue = vec![id];
        while let Some(id) = queue.pop() {
            queue.extend(self.children(id).iter().filter(|c| family.insert(c)));
        }
        family
    }

    /// The Part and every one around it.
    fn around(&self, mut id: &'a str) -> HashSet<&'a str> {
        let mut around = HashSet::from([id]);
        while let Some(up) = self.parent(id).filter(|up| around.insert(up)) {
            id = up;
        }
        around
    }
}

/// The Parts of a snapshot, with what its other records put on their pages.
pub(crate) struct Telling<'a> {
    snap: &'a Snapshot,
    pub layout: Layout<'a>,
    functions: HashMap<&'a str, String>,
    /// The first page to tell the reader each fact, link or hidden object.
    news: HashMap<&'a str, i64>,
    /// The pages on which the reader, or a character, first gets a record.
    given: HashMap<&'a str, BTreeSet<i64>>,
    told_late: HashSet<&'a str>,
    questions: Vec<Question<'a>>,
    links: slices::Dependencies<'a>,
}

struct Question<'a> {
    record: &'a Record,
    opened: Option<(&'a str, i64)>,
    moves: Vec<i64>,
    ending: Ending<'a>,
}

enum Ending<'a> {
    Open,
    At(&'a str, i64),
    /// It ends, or is meant to, on a page that nobody has written down.
    Unplaced,
    SetAside,
}

/// What a later record loses if a Part is lifted out.
pub(crate) struct Lifted<'a> {
    pub record: &'a Record,
    pub why: &'static str,
    pub inside: &'a str,
}

fn closers(t: &Thread) -> impl Iterator<Item = &String> {
    t.payoff_event_id.iter().chain(&t.closed_by)
}

impl<'a> Telling<'a> {
    pub fn new(snap: &'a Snapshot) -> Self {
        let layout = Layout::new(snap.parts().map(|(r, p)| (r.id.as_str(), p)));
        let functions = snap
            .parts()
            .map(|(r, p)| (r.id.as_str(), p.function.trim().to_lowercase()))
            .collect();

        // The same exclusions and dates as a reader's view, or the outline would place a reveal where no reader sees it.
        let author = author_ids(&snap.records);
        let first_page = |r: &Record| Floors::of(r, &snap.records).page;
        let mut shown: HashMap<&str, i64> = HashMap::new();
        for (r, x) in snap.reader_assertions() {
            let Some(target) = snap.get(&x.target).filter(|_| !author.contains(&r.id)) else {
                continue;
            };
            if x.revealed_at_page.is_some() && x.exposure != Exposure::Withheld {
                if let Some(page) = first_page(r).max(first_page(target)) {
                    let first = shown.entry(&target.id).or_insert(page);
                    *first = page.min(*first);
                }
            }
        }
        // Events and Threads are counted as what they are.
        let is_news = |id: &str| match snap.get(id).map(|r| &r.body) {
            Some(Body::Object(o)) => o.concealed,
            Some(body) => matches!(body, Body::Fact(_) | Body::Edge(_)),
            None => false,
        };
        let news = shown.iter().filter(|(id, _)| is_news(id));
        let news = news.map(|(id, page)| (*id, *page)).collect();

        let mut told: HashMap<(&str, &str), Option<i64>> = HashMap::new();
        for (r, d) in snap.deliveries() {
            if let Some(fact) = &d.fact_id {
                // Known from the start, or since nobody knows when, comes before every page.
                let page = first_page(r);
                let first = told.entry((&d.recipient_id, fact)).or_insert(page);
                *first = page.min(*first);
            }
        }
        let mut given: HashMap<_, BTreeSet<_>> = HashMap::new();
        let told = told
            .into_iter()
            .filter_map(|((_, fact), page)| Some((fact, page?)));
        for (id, page) in shown.iter().map(|(id, page)| (*id, *page)).chain(told) {
            given.entry(id).or_default().insert(page);
        }

        let mut clocks: Vec<_> = snap
            .events()
            .filter_map(|(r, e)| Some((e.t_page?, e.t_story?, r.id.as_str())))
            .collect();
        clocks.sort_unstable();
        let mut latest = None;
        let mut told_late = HashSet::new();
        for (_, story, id) in clocks {
            if latest.is_some_and(|latest| story < latest) {
                told_late.insert(id);
            }
            latest = latest.max(Some(story));
        }

        let on_page = |id: &'a str| Some((id, snap.event(id)?.t_page?));
        let mut tied: HashMap<&str, Vec<&str>> = HashMap::new();
        for (_, e) in snap.edges() {
            tied.entry(&e.src).or_default().push(&e.dst);
            tied.entry(&e.dst).or_default().push(&e.src);
        }
        let questions = snap
            .threads()
            .map(|(record, thread)| {
                let ended = closers(thread)
                    .filter_map(|id| {
                        on_page(id).or_else(|| Some((id.as_str(), *shown.get(id.as_str())?)))
                    })
                    .max_by_key(|(_, page)| *page);
                let ending = match (ended, thread.status) {
                    (Some((id, page)), _) => Ending::At(id, page),
                    _ if thread.commitment == Commitment::Dropped => Ending::SetAside,
                    (_, ThreadStatus::Parked | ThreadStatus::Refuted) => Ending::SetAside,
                    (_, ThreadStatus::Resolved) => Ending::Unplaced,
                    _ if closers(thread).next().is_some() => Ending::Unplaced,
                    _ => Ending::Open,
                };
                let is_end = |id: &str| {
                    let mut ends = thread.setup_event_id.iter().chain(closers(thread));
                    ends.any(|end| end == id)
                };
                let moves: BTreeSet<_> = tied
                    .get(record.id.as_str())
                    .into_iter()
                    .flatten()
                    .filter(|id| !is_end(id))
                    .filter_map(|id| on_page(id))
                    .collect();
                Question {
                    record,
                    opened: thread.setup_event_id.as_deref().and_then(on_page),
                    moves: moves.into_iter().map(|(_, page)| page).collect(),
                    ending,
                }
            })
            .collect();

        Self {
            snap,
            layout,
            functions,
            news,
            given,
            told_late,
            questions,
            links: slices::dependency_links(snap, true),
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.layout.parts.contains_key(id)
    }

    /// Whether the Part's own pages are known. Without them, nothing in it can be counted.
    pub fn placed(&self, id: &str) -> bool {
        self.layout.stretches.contains_key(id)
    }

    /// How many Parts that start earlier, at any level but those around it, make the same kind of move.
    fn same_function_before(&self, id: &'a str, from: i64) -> usize {
        let function = &self.functions[id];
        if function.is_empty() {
            return 0;
        }
        let around = self.layout.around(id);
        let earlier = |other: &&str| {
            let stretch = self.layout.stretches.get(other);
            stretch.is_some_and(|(start, _)| *start < from)
        };
        self.functions
            .iter()
            .filter(|(_, other)| *other == function)
            .filter(|(other, _)| earlier(other) && !around.contains(*other))
            .count()
    }

    /// What can be counted of one Part. What its records do not say is left out, never guessed.
    pub fn counts(&self, id: &str) -> Map<String, Value> {
        let mut note = Map::new();
        let Some((&id, _)) = self.layout.parts.get_key_value(id) else {
            return note;
        };
        let inside = self.layout.children(id).len();
        if inside > 0 {
            note.insert("parts".into(), json!(inside));
        }
        let words = self.layout.words.get(id).copied();
        if let Some(words) = words {
            note.insert("words".into(), json!(words));
        }
        let Some(&stretch) = self.layout.stretches.get(id) else {
            note.insert("unplaced".into(), json!(true));
            return note;
        };
        let same = self.same_function_before(id, stretch.0);
        if same > 0 {
            note.insert("same_function_before".into(), json!(same));
        }
        let here = |page: i64| within(stretch, page);
        let (mut turns, mut texture, mut late) = (0, 0, 0);
        let (mut first, mut last) = (None::<i64>, None::<i64>);
        for (r, e) in self
            .snap
            .events()
            .filter(|(_, e)| e.t_page.is_some_and(here))
        {
            match e.role {
                EventRole::TurningPoint => turns += 1,
                EventRole::Texture => texture += 1,
            }
            late += usize::from(self.told_late.contains(r.id.as_str()));
            if let Some(at) = e.t_story {
                first = Some(first.map_or(at, |t| t.min(at)));
                last = last.max(Some(at));
            }
        }
        let news = self.news.values().filter(|page| here(**page)).count();
        let count = |at: &dyn Fn(&Question) -> usize| self.questions.iter().map(at).sum::<usize>();
        let opens = count(&|t| usize::from(t.opened.is_some_and(|(_, page)| here(page))));
        let moves = count(&|t| t.moves.iter().filter(|page| here(**page)).count());
        let closes = count(&|t| match t.ending {
            Ending::At(_, page) => usize::from(here(page)),
            _ => 0,
        });
        let by_end = |page: i64| stretch.1.is_none_or(|until| page < until);
        let opened = || {
            let opened = |t: &&Question| t.opened.is_some_and(|(_, page)| by_end(page));
            self.questions.iter().filter(opened)
        };
        let open_at_end = opened()
            .filter(|t| match t.ending {
                Ending::Open => true,
                Ending::At(_, page) => !by_end(page),
                Ending::Unplaced | Ending::SetAside => false,
            })
            .count();
        let unplaced = opened()
            .filter(|t| matches!(t.ending, Ending::Unplaced))
            .count();
        // An outline that stops here is not an empty stretch of story.
        let used = self.lift(id).len();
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
        if let Some(words) = words.filter(|words| *words > 0) {
            let per = |n: usize| (n as f64 * 10_000.0 / words as f64).round() / 10.0;
            note.insert("turns_per_1000_words".into(), json!(per(turns)));
            note.insert("news_per_1000_words".into(), json!(per(news)));
            note.insert(
                "questions_per_1000_words".into(),
                json!(per(opens + moves + closes)),
            );
        }
        note.insert("used_elsewhere".into(), json!(used));
        note
    }

    /// What rests directly on something inside the Part: Events and Parts outside it, and the questions that cross
    /// its edge. What rests on those in turn is left out.
    pub fn lift(&self, id: &str) -> Vec<Lifted<'a>> {
        let Some((&id, &stretch)) = self.layout.stretches.get_key_value(id) else {
            return Vec::new();
        };
        let here = |page: i64| within(stretch, page);
        let mut found = Vec::new();
        for t in &self.questions {
            let opened = t.opened.filter(|(_, page)| here(*page));
            let (why, inside) = match (opened, &t.ending) {
                (Some(_), Ending::At(_, page)) if here(*page) => continue,
                (Some((id, _)), Ending::At(..)) => ("opened here, closed elsewhere", id),
                (Some((id, _)), Ending::Open) => ("opened here, still open", id),
                (Some((id, _)), Ending::Unplaced) => ("opened here, no page for its closing", id),
                (Some((id, _)), Ending::SetAside) => ("opened here, set aside", id),
                (None, Ending::At(id, page)) if here(*page) => ("closed here", *id),
                _ => continue,
            };
            found.push(Lifted {
                record: t.record,
                why,
                inside,
            });
        }
        let opened: HashSet<&str> = self
            .questions
            .iter()
            .filter(|t| t.opened.is_some_and(|(_, page)| here(page)))
            .map(|t| t.record.id.as_str())
            .collect();
        let events = self.snap.events();
        let events = events.filter(|(_, e)| e.t_page.is_some_and(here));
        let unpaged = |id: &str| self.snap.event(id).is_none_or(|e| e.t_page.is_none());
        let given = self.given.iter();
        let given = given.filter(|(id, pages)| unpaged(id) && pages.iter().any(|p| here(*p)));
        let mut queue: Vec<_> = events
            .map(|(r, _)| r.id.as_str())
            .chain(given.map(|(id, _)| *id))
            .chain(self.layout.family(id))
            .map(|id| (id, id))
            .collect();
        queue.sort_unstable();
        let mut seen: HashSet<_> = queue.iter().map(|(id, _)| *id).collect();
        while let Some((at, root)) = queue.pop() {
            for &(to, _) in self.links.get(at).into_iter().flatten() {
                let Some(record) = self.snap.get(to) else {
                    continue;
                };
                // What rests on a question that opened elsewhere rests on that opening.
                if matches!(record.body, Body::Thread(_)) && !opened.contains(to) {
                    continue;
                }
                if !seen.insert(&record.id) {
                    continue;
                }
                if matches!(record.body, Body::Event(_) | Body::Part(_)) {
                    found.push(Lifted {
                        record,
                        why: "rests on it",
                        inside: root,
                    });
                } else {
                    queue.push((&record.id, root));
                }
            }
        }
        let page = |r: &Record| self.snap.event(&r.id).and_then(|e| e.t_page);
        found.sort_by_key(|l| (page(l.record).is_none(), page(l.record), &l.record.id));
        found
    }
}
