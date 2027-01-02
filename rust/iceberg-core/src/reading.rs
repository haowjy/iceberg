//! What changes for a character or for the reader, in page order.
use super::*;
use crate::knowledge::TellingIndex;
use crate::schema::*;
use crate::slices::bounded;
use serde_json::{json, Value};

type Reveals<'a> = HashMap<&'a str, (i64, &'a Record, Exposure)>;
type Shown<'a> = HashMap<&'a str, (i64, Exposure)>;

struct Reading<'a> {
    snap: &'a Snapshot,
    dates: &'a Dates,
    rows: Vec<(Option<i64>, &'a Record, Value)>,
    context: Vec<(Option<i64>, &'a str)>,
}

impl<'a> Reading<'a> {
    fn add(&mut self, r: &'a Record, page: Option<i64>, mut note: Value) {
        note["page"] = json!(page);
        self.rows.push((page, r, note));
    }

    fn turn_of(&self, id: &str, told: &Reveals<'a>) -> Option<(i64, Floors, &'a Record)> {
        let rec = self.snap.get(id)?;
        let event = |eid: &str, ev: &'a Record| {
            ev.event_page()?;
            let f = self.dates[eid];
            Some((f.page?, f, ev))
        };
        match &rec.body {
            Body::Event(_) => event(id, rec),
            Body::Fact(_) | Body::Want(_) => told.get(id).map(|&(p, r, _)| {
                let story = self.dates[&r.id].story;
                (
                    p,
                    Floors {
                        page: Some(p),
                        story,
                    },
                    r,
                )
            }),
            Body::Thread(t) => {
                let pid = t.payoff_event_id.as_deref()?;
                event(pid, self.snap.get(pid)?)
            }
            _ => None,
        }
    }

    /// Each telling is an event in the surrounding story. Its contents can lie on
    /// disjoint pages and a nested telling has its own audience.
    fn tales(&mut self, target: &str) -> Result<(), ProjectionError> {
        let snap = self.snap;
        let frames: HashSet<_> = snap
            .records
            .values()
            .filter_map(|r| r.frame_id.as_deref())
            .collect();
        let mut told = HashSet::new();
        for r in snap.records.values() {
            let telling = matches!(&r.body, Body::Event(e) if e.teller.is_some() || frames.contains(r.id.as_str()));
            let inside = r.frame_id.as_deref() == Some(target);
            if !(inside || telling && (target.is_empty() || target == r.id)) {
                continue;
            }
            let mut note = json!({"inside": r.frame_id});
            if let Body::Event(e) = &r.body {
                note["story"] = json!(e.t_story);
                if telling {
                    note["teller"] = json!(e.teller);
                    note["heard_by"] = json!(e.observers);
                }
            }
            if inside && (matches!(r.body, Body::Event(_)) || r.true_in_story.is_some()) {
                note["true_in_story"] = json!(r.true_in_story);
            }
            told.insert(r.id.as_str());
            self.add(r, self.dates[&r.id].page, note);
        }
        if target.is_empty() {
            return Ok(());
        }
        if !told.contains(target) {
            return Err(ProjectionError::Invalid(format!(
                "tales needs a telling, not {target}"
            )));
        }
        let from_tale = |id: &str| {
            told.contains(id)
                || snap.get(id).is_some_and(|r| match &r.body {
                    Body::Saying(s) => s.event_id.as_deref().is_some_and(|e| told.contains(e)),
                    Body::Delivery(d) => d.event_id.as_deref().is_some_and(|e| told.contains(e)),
                    _ => false,
                })
        };
        let mut sources = told.clone();
        for (r, b) in snap.beliefs() {
            if !told.contains(r.id.as_str())
                && (told.contains(b.target.as_str())
                    || b.source_event
                        .as_deref()
                        .is_some_and(|id| told.contains(id))
                    || b.delivery_id.as_deref().is_some_and(from_tale))
            {
                sources.insert(r.id.as_str());
                self.add(
                    r,
                    self.dates[&r.id].page,
                    json!({
                        "holder":b.holder, "about":b.target, "state":b.epistemic_state,
                        "acquisition":b.acquisition, "modality":b.modality, "value":b.value
                    }),
                );
            }
        }
        let mut consequences: BTreeMap<&'a str, BTreeSet<&'a str>> = BTreeMap::new();
        for (_, e) in snap.edges() {
            match e.rel {
                Rel::CausedBy if !sources.contains(e.src.as_str()) => {
                    for dst in e.dst.iter().filter(|d| sources.contains(d)) {
                        consequences.entry(&e.src).or_default().insert(dst);
                    }
                }
                Rel::Enables
                    if sources.contains(e.src.as_str()) && !sources.contains(e.dst.first()) =>
                {
                    consequences
                        .entry(e.dst.first())
                        .or_default()
                        .insert(&e.src);
                }
                _ => {}
            }
        }
        for (id, causes) in consequences {
            if let Some(r) = snap.get(id) {
                self.add(r, self.dates[id].page, json!({"because_of": causes}));
            }
        }
        Ok(())
    }

    fn wants(&mut self, target: &str) {
        let snap = self.snap;
        let wants: HashMap<_, _> = snap.wants().map(|(r, w)| (r.id.as_str(), w)).collect();
        let mut chain = HashSet::new();
        if wants.contains_key(target) {
            let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
            for (&id, w) in &wants {
                if let Some(prev) = w.from.as_deref().filter(|p| wants.contains_key(p)) {
                    next.entry(prev).or_default().push(id);
                }
            }
            let mut pending = vec![target];
            while let Some(id) = pending.pop() {
                if chain.insert(id) {
                    pending.extend(wants[id].from.as_deref().filter(|p| wants.contains_key(p)));
                    pending.extend(next.get(id).into_iter().flatten().copied());
                }
            }
        }
        let selected = |id: &str| {
            wants.get(id).is_some_and(|w| {
                target.is_empty()
                    || chain.contains(id)
                    || w.owner == target
                    || w.for_who.as_deref() == Some(target)
            })
        };
        for (r, w) in snap.wants().filter(|(r, _)| selected(&r.id)) {
            let mut note = json!({"owner": w.owner, "aim": w.aim});
            if let Some(b) = &w.for_who {
                note["for"] = json!(b);
            }
            if let Some(p) = &w.from {
                note["from"] = json!(p);
            }
            if w.visibility != Visibility::Local {
                note["visibility"] = json!(w.visibility);
            }
            self.add(r, self.dates[&r.id].page, note);
        }
        for (r, b) in snap
            .beliefs()
            .filter(|(_, b)| b.modality == Modality::Factual && selected(&b.target))
        {
            self.add(
                r,
                self.dates[&r.id].page,
                json!({
                    "holder": b.holder, "want": b.target,
                    "state": b.epistemic_state, "story": self.dates[&r.id].story
                }),
            );
        }
        let lines: Vec<_> = snap
            .sayings()
            .filter(|(_, s)| {
                s.target.as_deref().is_some_and(selected)
                    && matches!(
                        s.how,
                        Some(SayingHow::Asserts | SayingHow::Denies | SayingHow::Hides)
                    )
            })
            .collect();
        if !lines.is_empty() {
            let index = TellingIndex::new(snap.records.values());
            for (r, s) in lines {
                let want = s.target.as_deref().unwrap_or_default();
                let verdict = index.judge(r, s).map(|v| v.label);
                self.add(
                    r,
                    self.dates[&r.id].page,
                    json!({
                        "speaker": s.speaker, "want": want,
                        "how": s.how, "verdict": verdict
                    }),
                );
            }
        }
        for (r, e) in snap.edges() {
            let Some(w) = wants.get(e.dst.first()) else {
                continue;
            };
            if e.rel == Rel::Opposes {
                let Some(other) = wants.get(e.src.as_str()) else {
                    continue;
                };
                let (left, right) = (selected(&e.src), selected(e.dst.first()));
                if left || right {
                    for (seen, id) in [(left, e.src.as_str()), (right, e.dst.first())] {
                        if !seen {
                            self.context.push((self.dates[id].page, id));
                        }
                    }
                    self.add(
                        r,
                        self.dates[&r.id].page,
                        json!({"opponents": [other.owner, w.owner]}),
                    );
                }
            } else if matches!(
                e.rel,
                Rel::Advances | Rel::Hinders | Rel::Grants | Rel::Costs | Rel::Ends
            ) && snap.get(&e.src).is_some()
                && (selected(e.dst.first()) || target == e.src)
            {
                let page = self.dates[&r.id].page.max(self.dates[&e.src].page);
                let mut note = json!({
                    "source": e.src, "effect": e.rel, "want": e.dst,
                    "owner": w.owner, "aim": w.aim, "text": w.text
                });
                if let Some(b) = &w.for_who {
                    note["for"] = json!(b);
                }
                self.add(r, page, note);
            }
        }
    }

    fn expectation_row(
        &mut self,
        r: &'a Record,
        x: &'a Expectation,
        shown: &Shown,
        answer: Option<i64>,
    ) {
        let mut page = r.own_dates().page;
        for cause in &x.because_of {
            if let Some(d) = self.dates.get(cause) {
                page = page
                    .max(d.page)
                    .max(shown.get(cause.as_str()).map(|&(p, _)| p));
            }
        }
        let expects = x
            .text
            .as_deref()
            .or_else(|| self.snap.get(&x.target)?.label());
        let outcome = match x.outcome {
            Some(Outcome::Confirmed) => "confirmed",
            Some(Outcome::Overturned) => "overturned",
            None if x.text.is_none() && answer.is_some() => "confirmed",
            None => "open",
        };
        let mut note = json!({
            "target": x.target, "expects": expects,
            "because_of": x.because_of, "outcome": outcome
        });
        if let Some((answer, _)) = answer.zip(page).filter(|(answer, cue)| answer < cue) {
            note["already_revealed_at"] = json!(answer);
        }
        self.add(r, page, note);
    }

    fn expectations(&mut self, target: &str, told: &Reveals<'a>, shown: &Shown<'a>) {
        let snap = self.snap;

        // A character's introduction doesn't settle a prediction about them.
        // Keep explicit payoffs separate even for guesses about the same person.
        let mut payoffs = HashMap::new();
        for (_, e) in snap.edges().filter(|(_, e)| e.rel == Rel::PayoffFor) {
            if let Some(turn) = self.turn_of(&e.src, told) {
                let first = payoffs.entry(e.dst.first()).or_insert(turn);
                if (turn.0, &turn.2.id) < (first.0, &first.2.id) {
                    *first = turn;
                }
            }
        }
        if target.is_empty() {
            for (r, x) in snap.expectations() {
                let turn = self
                    .turn_of(&x.target, told)
                    .or_else(|| payoffs.get(r.id.as_str()).copied());
                self.expectation_row(r, x, shown, turn.map(|t| t.0));
            }
            return;
        }
        let (expect_only, subject) = match snap.get(target).map(|r| &r.body) {
            Some(Body::Expectation(x)) => {
                if let Some(d) = self.dates.get(&x.target) {
                    self.context.push((d.page, &x.target));
                }
                (Some(target), x.target.as_str())
            }
            _ => (None, target),
        };
        let matched: Vec<_> = snap
            .expectations()
            .filter(|(r, x)| expect_only.map_or(x.target == subject, |id| r.id == id))
            .collect();
        let matched_ids: HashSet<&str> = matched.iter().map(|(r, _)| r.id.as_str()).collect();
        let turn = self.turn_of(subject, told);
        let reveal = turn.or_else(|| {
            matched_ids
                .iter()
                .filter_map(|id| payoffs.get(id).copied())
                .min_by_key(|(p, _, r)| (*p, &r.id))
        });
        if let Some((page, _, rec)) = reveal {
            self.add(rec, Some(page), json!({"turn": subject}));
        }
        for &(r, x) in &matched {
            for cause in &x.because_of {
                let page = self
                    .dates
                    .get(cause)
                    .and_then(|d| d.page)
                    .or_else(|| shown.get(cause.as_str()).map(|&(p, _)| p));
                self.context.push((page, cause.as_str()));
            }
            self.expectation_row(
                r,
                x,
                shown,
                turn.or_else(|| payoffs.get(r.id.as_str()).copied())
                    .map(|t| t.0),
            );
        }
        for (r, b) in snap.beliefs().filter(|(_, b)| {
            b.target == subject
                && b.modality == Modality::Factual
                && b.epistemic_state == Epistemic::KnowsTrue
        }) {
            let b_at = self.dates[&r.id];
            let knew_before = match reveal {
                Some((_, t_at, t_rec)) => match (b_at.story, t_at.story) {
                    (Some(bs), Some(ts)) if r.frame_id == t_rec.frame_id => {
                        bs < ts && r.valid_until_story.is_none_or(|u| u >= ts)
                    }
                    _ => match (b_at.page, t_at.page) {
                        (Some(bp), Some(tp)) => {
                            bp < tp && r.valid_until_page.is_none_or(|u| u >= tp)
                        }
                        _ => true,
                    },
                },
                None => true,
            };
            if knew_before {
                self.add(
                    r,
                    b_at.page,
                    json!({"knows": b.holder, "story": b_at.story}),
                );
            }
        }
        for (r, e) in snap.edges() {
            let hint = match e.rel {
                Rel::Foreshadows
                    if e.dst.first() == subject || matched_ids.contains(e.dst.first()) =>
                {
                    &e.src
                }
                Rel::PayoffFor if e.src == subject => e.dst.first(),
                _ => continue,
            };
            let Some(source) = snap.get(hint) else {
                continue;
            };
            let (page, exposure) = if let Some(&(page, exposure)) = shown.get(hint) {
                (Some(page), Some(exposure))
            } else {
                match &source.body {
                    Body::Reader(x) if x.exposure != Exposure::Withheld => (
                        source.placed_page(|id| self.dates.get(id).and_then(|d| d.page)),
                        Some(x.exposure),
                    ),
                    Body::Event(_) | Body::Saying(_) | Body::Part(_) => {
                        (self.dates[hint].page, None)
                    }
                    _ => continue,
                }
            };
            if let Some(at) = page.filter(|p| reveal.is_none_or(|(t, _, _)| *p < t)) {
                self.context.push((Some(at), hint));
                self.add(r, Some(at), json!({"hint": hint, "exposure": exposure}));
            }
        }
    }

    fn needs(&mut self, target: &str, told: &Reveals<'a>) {
        let snap = self.snap;
        let matched: Vec<_> = snap
            .edges()
            .filter(|(_, e)| {
                e.rel == Rel::Needs
                    && snap.get(&e.src).is_some()
                    && snap.get(e.dst.first()).is_some()
                    && (target.is_empty() || e.src == target || e.dst.first() == target)
            })
            .collect();
        let terms: HashSet<&str> = matched.iter().map(|(_, e)| e.dst.first()).collect();
        let mut first = HashMap::<&str, i64>::new();
        if !terms.is_empty() {
            let mut bump = |term: &'a str, at: Option<i64>| {
                if let Some(at) = at.filter(|_| terms.contains(term)) {
                    let page = first.entry(term).or_insert(at);
                    *page = at.min(*page);
                }
            };
            for (r, e) in snap.edges() {
                if e.rel == Rel::Needs && snap.get(&e.src).is_some() {
                    bump(e.dst.first(), self.dates[&r.id].page);
                }
            }
            for (r, ev) in snap.events() {
                let at = self.dates[&r.id].page;
                ev.mentions.iter().for_each(|m| bump(m, at));
            }
            for (r, s) in snap.sayings() {
                if s.how != Some(SayingHow::Hides) {
                    if let Some(t) = &s.target {
                        bump(t, self.dates[&r.id].page);
                    }
                }
            }
        }
        for (r, e) in matched {
            let page = self.dates[&r.id].page;
            let explain = told
                .get(e.dst.first())
                .map(|&(p, rec, exp)| (p, &rec.id, Some(exp)))
                .or_else(|| {
                    let rec = snap.get(e.dst.first())?;
                    rec.event_page()?;
                    Some((self.dates[e.dst.first()].page?, &rec.id, None))
                });
            let explanation = explain.map(|(p, ..)| p);
            let mut note = json!({
                "passage": e.src, "term": e.dst,
                "first_use": first.get(e.dst.first()),
                "explained": explanation,
                "explanation": explain.map(|(_, id, _)| id),
                "told_by_then": page.map(|p| explanation.is_some_and(|t| t <= p))
            });
            if let Some((_, _, Some(exp))) = explain {
                note["exposure"] = json!(exp);
            }
            self.add(r, page, note);
        }
    }
}

pub(crate) fn read(
    snap: &Snapshot,
    dates: &Dates,
    slice: Slice,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let root = snap.get(target);
    if !target.is_empty() && root.is_none() {
        return Err(ProjectionError::NotFoundOrHidden);
    }
    let mut reading = Reading {
        snap,
        dates,
        rows: Vec::new(),
        context: Vec::new(),
    };
    if slice == Slice::Tales {
        reading.tales(target)?;
    } else if slice == Slice::Wants {
        reading.wants(target);
    } else {
        let mut told = Reveals::new();
        let mut shown = Shown::new();
        for (r, x, p) in snap.disclosures() {
            if slice == Slice::Expectations {
                let first = shown.entry(&x.target).or_insert((p, x.exposure));
                if first.0 > p {
                    *first = (p, x.exposure);
                }
            }
            if x.reliability == Reliability::Reliable {
                let first = told.entry(&x.target).or_insert((p, r, x.exposure));
                if first.0 > p {
                    *first = (p, r, x.exposure);
                }
            }
        }
        if slice == Slice::Needs {
            reading.needs(target, &told);
        } else {
            reading.expectations(target, &told, &shown);
        }
    }
    reading
        .rows
        .sort_by_key(|(page, r, _)| (page.is_none(), *page, !r.is_node(), &r.id));
    reading
        .context
        .sort_by_key(|(page, id)| (page.is_none(), *page, *id));
    // Reasons and clues use the space left after the dated assertions.
    let context = reading.context.iter().filter_map(|(_, id)| snap.get(id));
    let mut result = bounded(
        limit,
        root.into_iter()
            .chain(reading.rows.iter().map(|(_, r, _)| *r))
            .chain(context),
    );
    for (_, r, note) in reading.rows {
        if result.snapshot.get(&r.id).is_some() {
            if let Value::Object(row) = note {
                result.notes.insert(r.id.clone(), row);
            }
        }
    }
    Ok(result)
}
