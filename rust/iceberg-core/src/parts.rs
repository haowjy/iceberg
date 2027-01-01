//! What each Part of the telling holds, counted from the pages that other records already give.
//!
//! These are counts, not verdicts. A quiet stretch may be deliberate, and no view says that one is dull.
use super::*;
use crate::schema::*;
use serde_json::{json, Map, Value};

/// The Parts of a snapshot laid along its pages.
pub(crate) struct Telling<'a> {
    snap: &'a Snapshot,
    parts: BTreeMap<&'a str, &'a Part>,
    children: BTreeMap<&'a str, Vec<&'a str>>,
    /// Where each placed Part starts, in page order. At one page, the innermost comes last.
    starts: Vec<(i64, usize, &'a str)>,
    /// The page that first shows the reader each record.
    shown: HashMap<&'a str, i64>,
    told_late: HashSet<&'a str>,
    threads: Vec<Question<'a>>,
}

struct Question<'a> {
    record: &'a Record,
    opened: Option<(&'a str, i64)>,
    moves: Vec<i64>,
    closed: Option<(&'a str, i64)>,
}

/// The pages a Part covers: from its first page up to, and not including, the next Part's.
type Stretch = (i64, Option<i64>);

fn within((from, until): Stretch, page: i64) -> bool {
    from <= page && until.is_none_or(|until| page < until)
}

/// What a later record loses if a Part is lifted out.
pub(crate) struct Lifted<'a> {
    pub record: &'a Record,
    pub why: &'static str,
    pub inside: &'a str,
}

impl<'a> Telling<'a> {
    pub fn new(snap: &'a Snapshot) -> Self {
        let parts: BTreeMap<_, _> = snap.parts().map(|(r, p)| (r.id.as_str(), p)).collect();
        let parent = |id: &str| {
            let parent = parts.get(id)?.parent_id.as_deref()?;
            parts.get_key_value(parent).map(|(id, _)| *id)
        };
        let mut children: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut starts = Vec::new();
        for (&id, p) in &parts {
            if let Some(parent) = parent(id) {
                children.entry(parent).or_default().push(id);
            }
            if let Some(from) = p.from_page {
                let mut above = HashSet::from([id]);
                let mut at = id;
                while let Some(up) = parent(at).filter(|up| above.insert(up)) {
                    at = up;
                }
                starts.push((from, above.len(), id));
            }
        }
        starts.sort_unstable();

        let mut shown = HashMap::new();
        for (_, x) in snap.reader_assertions() {
            if let (Some(page), false) = (x.revealed_at_page, x.exposure == Exposure::Withheld) {
                let first = shown.entry(x.target.as_str()).or_insert(page);
                *first = page.min(*first);
            }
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
        let threads = snap
            .threads()
            .map(|(record, t)| {
                let opened = t.setup_event_id.as_deref().and_then(on_page);
                let closed = t
                    .payoff_event_id
                    .iter()
                    .chain(&t.closed_by)
                    .filter_map(|id| on_page(id))
                    .max_by_key(|(_, page)| *page);
                let ends = [opened, closed].map(|end| end.map(|(id, _)| id));
                let moves: BTreeSet<_> = tied
                    .get(record.id.as_str())
                    .into_iter()
                    .flatten()
                    .filter(|id| !ends.contains(&Some(**id)))
                    .filter_map(|id| on_page(id))
                    .collect();
                Question {
                    record,
                    opened,
                    moves: moves.into_iter().map(|(_, page)| page).collect(),
                    closed,
                }
            })
            .collect();

        let mut telling = Self {
            snap,
            parts,
            children,
            starts,
            shown,
            told_late,
            threads,
        };
        let order: HashMap<_, _> = telling
            .parts
            .keys()
            .map(|id| (*id, telling.stretch(id).map(|(from, _)| from)))
            .collect();
        for siblings in telling.children.values_mut() {
            siblings.sort_by_key(|id| (order[id].is_none(), order[id], *id));
        }
        telling
    }

    pub fn has(&self, id: &str) -> bool {
        self.parts.contains_key(id)
    }

    /// Parts that no other Part holds, in reading order.
    pub fn tops(&self) -> Vec<&'a str> {
        let held: HashSet<_> = self.children.values().flatten().copied().collect();
        let mut tops: Vec<_> = self
            .parts
            .keys()
            .copied()
            .filter(|id| !held.contains(id))
            .collect();
        tops.sort_by_key(|id| {
            let from = self.stretch(id).map(|(from, _)| from);
            (from.is_none(), from, *id)
        });
        tops
    }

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

    fn stretch(&self, id: &str) -> Option<Stretch> {
        let (&id, _) = self.parts.get_key_value(id)?;
        let family = self.family(id);
        let inside = |at: &(i64, usize, &str)| family.contains(at.2);
        let first = self.starts.iter().position(inside)?;
        let last = self.starts.iter().rposition(inside)?;
        Some((self.starts[first].0, self.starts.get(last + 1).map(|s| s.0)))
    }

    /// Its own count, or else the sum of its Parts' when all of them have one.
    fn words(&self, id: &str, above: &mut Vec<&'a str>) -> Option<u64> {
        let (&id, part) = self.parts.get_key_value(id)?;
        if part.words.is_some() || above.contains(&id) || self.children(id).is_empty() {
            return part.words;
        }
        above.push(id);
        let sum = self.children(id).iter().map(|c| self.words(c, above)).sum();
        above.pop();
        sum
    }

    /// How many Parts that start earlier, at any level but those around it, make the same kind of move.
    fn same_function_before(&self, id: &str, part: &Part) -> usize {
        let function = part.function.trim().to_lowercase();
        let Some((from, _)) = self.stretch(id).filter(|_| !function.is_empty()) else {
            return 0;
        };
        self.parts
            .iter()
            .filter(|(_, other)| other.function.trim().to_lowercase() == function)
            .filter(|(other, _)| self.stretch(other).is_some_and(|(start, _)| start < from))
            .filter(|(other, _)| !self.family(other).contains(id))
            .count()
    }

    /// What can be counted of one Part. What its records do not say is left out, never guessed.
    pub fn counts(&self, id: &str) -> Map<String, Value> {
        let mut note = Map::new();
        let Some(part) = self.parts.get(id) else {
            return note;
        };
        if !self.children(id).is_empty() {
            note.insert("parts".into(), json!(self.children(id).len()));
        }
        let same = self.same_function_before(id, part);
        if same > 0 {
            note.insert("same_function_before".into(), json!(same));
        }
        let words = self.words(id, &mut Vec::new());
        if let Some(words) = words {
            note.insert("words".into(), json!(words));
        }
        let Some(stretch) = self.stretch(id) else {
            return note;
        };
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
        let news = self.shown.values().filter(|page| here(**page)).count();
        let count = |at: &dyn Fn(&Question) -> usize| self.threads.iter().map(at).sum::<usize>();
        let opens = count(&|t| usize::from(t.opened.is_some_and(|(_, page)| here(page))));
        let moves = count(&|t| t.moves.iter().filter(|page| here(**page)).count());
        let closes = count(&|t| usize::from(t.closed.is_some_and(|(_, page)| here(page))));
        let by_end = |page: i64| stretch.1.is_none_or(|until| page < until);
        let open_at_end = count(&|t| {
            let opened = t.opened.is_some_and(|(_, page)| by_end(page));
            usize::from(opened && !t.closed.is_some_and(|(_, page)| by_end(page)))
        });
        // An outline that stops here is not an empty stretch of story.
        if turns + texture + news + opens + moves + closes == 0 {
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
        if late > 0 {
            note.insert("told_late".into(), json!(late));
        }
        if let (Some(first), Some(last)) = (first, last) {
            note.insert("story_time".into(), json!(last - first));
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
        note.insert("used_elsewhere".into(), json!(self.lift(id).len()));
        note
    }

    /// Everything outside the Part that rests on something inside it: Events, and Threads that cross its edge.
    pub fn lift(&self, id: &str) -> Vec<Lifted<'a>> {
        let Some(stretch) = self.stretch(id) else {
            return Vec::new();
        };
        let here = |page: i64| within(stretch, page);
        let inside = |id: &str| {
            let page = self.snap.event(id).and_then(|e| e.t_page);
            page.or_else(|| self.shown.get(id).copied())
                .is_some_and(here)
        };
        let mut found = Vec::new();
        for t in &self.threads {
            let opened = t.opened.filter(|(_, page)| here(*page));
            let closed = t.closed.filter(|(_, page)| here(*page));
            let (why, inside) = match (opened, closed) {
                (Some((id, _)), None) if t.closed.is_some() => {
                    ("opened here, closed elsewhere", id)
                }
                (Some((id, _)), None) => ("opened here, still open", id),
                (None, Some((id, _))) => ("closed here", id),
                _ => continue,
            };
            found.push(Lifted {
                record: t.record,
                why,
                inside,
            });
        }
        let links = slices::dependency_links(self.snap, true);
        let roots = self
            .snap
            .nodes()
            .map(|r| r.id.as_str())
            .filter(|id| inside(id));
        let mut queue: Vec<_> = roots.map(|id| (id, id)).collect();
        let mut seen: HashSet<_> = queue.iter().map(|(id, _)| *id).collect();
        while let Some((at, root)) = queue.pop() {
            for &(to, _) in links.get(at).into_iter().flatten() {
                let Some(record) = self.snap.get(to) else {
                    continue;
                };
                if matches!(record.body, Body::Thread(_)) || !seen.insert(&record.id) {
                    continue;
                }
                if matches!(record.body, Body::Event(_)) {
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
