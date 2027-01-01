//! Evidence used both by the voice slice and by the warning about a narrator's knowledge.
use super::*;
use crate::schema::*;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldingKind {
    HoldsTrue,
    HoldsFalse,
    Unaware,
    Unsure,
    #[default]
    NotRecorded,
}

#[derive(Default)]
pub(crate) struct Holding<'a> {
    pub kind: HoldingKind,
    pub rests_on: Vec<&'a str>,
    pub later_belief: Option<&'a str>,
}

pub(crate) struct Verdict<'a> {
    pub label: &'static str,
    pub tally: Option<&'static str>,
    pub holding: Holding<'a>,
}

struct BeliefAt<'a> {
    record: &'a Record,
    start: Option<i64>,
    state: Epistemic,
}

type Subject<'a> = (&'a str, &'a str, Option<&'a str>);

pub(crate) struct TellingIndex<'a> {
    records: HashMap<&'a str, &'a Record>,
    beliefs: HashMap<Subject<'a>, Vec<BeliefAt<'a>>>,
    refuters: HashMap<&'a str, Vec<(&'a Record, &'a Record)>>,
}

// A missing clock cannot place a line inside a bounded interval.
pub(crate) fn applies(start: Option<i64>, end: Option<i64>, at: Option<i64>) -> bool {
    match at {
        Some(t) => start.is_none_or(|a| a <= t) && end.is_none_or(|b| t < b),
        None => start.is_none() && end.is_none(),
    }
}

impl<'a> TellingIndex<'a> {
    pub(crate) fn new(iter: impl IntoIterator<Item = &'a Record>) -> Self {
        let records: HashMap<_, _> = iter.into_iter().map(|r| (r.id.as_str(), r)).collect();
        let mut index = Self {
            records,
            beliefs: HashMap::new(),
            refuters: HashMap::new(),
        };
        let get = |id: &str| index.records.get(id).copied();
        for &r in index.records.values() {
            if r.canon_status != Status::Committed {
                continue;
            }
            match &r.body {
                Body::Belief(b) if b.modality == Modality::Factual => {
                    let key = (b.holder.as_str(), b.target.as_str(), r.frame_id.as_deref());
                    index.beliefs.entry(key).or_default().push(BeliefAt {
                        record: r,
                        start: Floors::from_lookup(r, get).story,
                        state: b.epistemic_state,
                    });
                }
                Body::Edge(e) if e.rel == Rel::Refutes => {
                    if let Some(src) = get(&e.src) {
                        index
                            .refuters
                            .entry(e.dst.first())
                            .or_default()
                            .push((r, src));
                    }
                }
                _ => {}
            }
        }
        for history in index.beliefs.values_mut() {
            history.sort_by_key(|b| (b.start, &b.record.id));
        }
        for edges in index.refuters.values_mut() {
            edges.sort_by_key(|(r, _)| &r.id);
        }
        index
    }

    fn time(&self, r: &'a Record) -> Floors {
        Floors::from_lookup(r, |id| self.records.get(id).copied())
    }

    fn in_frame(r: &Record, line: &Record) -> bool {
        r.canon_status == Status::Committed && r.frame_id == line.frame_id
    }

    /// A refutation settles a claim. Conflicting canon is an unresolved contradiction.
    fn truth(&self, target: &'a str, line: &'a Record) -> Holding<'a> {
        use HoldingKind::*;
        let mut result = Holding::default();
        let Some(&record) = self.records.get(target) else {
            return result;
        };
        let now = self.time(line);
        let current = |r: &Record| {
            Self::in_frame(r, line)
                && applies(r.valid_from_story, r.valid_until_story, now.story)
                && applies(r.valid_from_page, r.valid_until_page, now.page)
        };
        if !current(record) {
            return result;
        }
        result.kind = match &record.body {
            Body::Fact(f) if f.truth_mode != Truth::Settled => return result,
            Body::Fact(f) if f.role == Some(FactRole::Tombstone) => HoldsFalse,
            Body::Fact(f) if f.is_canon() => HoldsTrue,
            Body::Fact(_) => NotRecorded,
            Body::Event(e) if e.staging_mode != StagingMode::Dream => HoldsTrue,
            Body::Want(_) => HoldsTrue,
            _ => return result,
        };
        for &(edge, source) in self.refuters.get(target).into_iter().flatten() {
            let evidence = match &source.body {
                Body::Fact(f) => f.is_canon() && f.truth_mode == Truth::Settled,
                Body::Event(e) => e.staging_mode != StagingMode::Dream,
                Body::Object(_) => true,
                _ => false,
            };
            if evidence && current(edge) && current(source) {
                result
                    .rests_on
                    .extend([edge.id.as_str(), source.id.as_str()]);
            }
        }
        if !result.rests_on.is_empty() {
            result.kind = if result.kind == HoldsTrue {
                Unsure
            } else {
                HoldsFalse
            };
        }
        if result.kind != NotRecorded {
            result.rests_on.insert(0, target);
        }
        result
    }

    /// Latest effective belief in this frame. Neither page order nor ID breaks a tie.
    pub(crate) fn speaker_holding(
        &self,
        line: &'a Record,
        speaker: &'a str,
        target: &'a str,
    ) -> Holding<'a> {
        use HoldingKind::*;
        let mut result = Holding::default();
        let Some(&who) = self.records.get(speaker) else {
            return result;
        };
        let event = match &line.body {
            Body::Saying(s) => s.event_id.as_deref().and_then(|id| self.records.get(id)),
            _ => None,
        };
        if who.canon_status != Status::Committed
            || line.canon_status != Status::Committed
            || event.is_some_and(|e| {
                !Self::in_frame(e, line)
                    || matches!(&e.body, Body::Event(ev) if ev.staging_mode == StagingMode::Dream)
            })
        {
            result.kind = Unsure;
            return result;
        }
        let holder = match &who.body {
            Body::Voice(v) if v.effective_knows() == VoiceKnows::Everything => {
                result = self.truth(target, line);
                result.rests_on.insert(0, speaker);
                return result;
            }
            Body::Voice(v) => v.char_id.as_deref(),
            Body::Char(_) => Some(speaker),
            _ => None,
        };
        let Some(holder) = holder else { return result };
        let at = self.time(line);
        let key = (holder, target, line.frame_id.as_deref());
        let latest = if let Some(history) = self.beliefs.get(&key) {
            if at.story.is_none()
                && history
                    .iter()
                    .any(|b| b.start.is_some() || b.record.valid_until_story.is_some())
            {
                result.kind = Unsure;
                return result;
            }
            let split = history.partition_point(|b| b.start <= at.story);
            let active = |b: &&BeliefAt| {
                applies(b.start, b.record.valid_until_story, at.story)
                    && applies(b.record.valid_from_page, b.record.valid_until_page, at.page)
            };
            let mut candidates = history[..split].iter().rev().filter(active);
            let latest = candidates.next();
            if at.story.is_some() {
                result.later_belief = history[split..]
                    .iter()
                    .find(|b| latest.is_none_or(|l| l.state != b.state))
                    .map(|b| b.record.id.as_str());
            }
            if let Some(latest) = latest {
                result.kind = match latest.state {
                    Epistemic::KnowsTrue => HoldsTrue,
                    Epistemic::BelievesFalse => HoldsFalse,
                    Epistemic::Unaware => Unaware,
                    _ => Unsure,
                };
                result.rests_on.push(&latest.record.id);
                for b in candidates.take_while(|b| b.start == latest.start) {
                    result.rests_on.push(&b.record.id);
                    if b.state != latest.state {
                        result.kind = Unsure;
                    }
                }
            }
            latest
        } else {
            None
        };
        if latest.is_none() {
            if let Some(&rec) = self.records.get(target) {
                if matches!(&rec.body, Body::Want(w) if w.owner == holder)
                    && Self::in_frame(rec, line)
                    && applies(rec.valid_from_story, rec.valid_until_story, at.story)
                    && applies(rec.valid_from_page, rec.valid_until_page, at.page)
                {
                    result.kind = HoldsTrue;
                    result.rests_on.push(target);
                }
            }
        }
        result
    }

    pub(crate) fn judge(&self, line: &'a Record, s: &'a Saying) -> Option<Verdict<'a>> {
        use {HoldingKind::*, SayingHow::*};
        let how = s.how.filter(|h| matches!(h, Asserts | Denies | Hides))?;
        let target = s.target.as_deref()?;
        let mut holding = self.speaker_holding(line, &s.speaker, target);
        let (label, tally) = match (how, holding.kind) {
            (Asserts, HoldsFalse) | (Denies, HoldsTrue) => ("lie", Some("lies")),
            (Asserts, HoldsTrue) | (Denies, HoldsFalse) => {
                let truth = self.truth(target, line);
                holding.rests_on.extend(truth.rests_on);
                match (how, truth.kind) {
                    (Asserts, HoldsFalse) | (Denies, HoldsTrue) => ("mistake", Some("mistakes")),
                    _ => ("matches_belief", None),
                }
            }
            (Hides, HoldsTrue) => ("hidden_though_known", Some("hidden_though_known")),
            (Hides, Unaware) => ("unaware", None),
            _ => ("unknown", Some("unknown_belief")),
        };
        if !holding.rests_on.is_empty() {
            holding.rests_on.push(target);
            let mut seen = HashSet::new();
            holding.rests_on.retain(|id| seen.insert(*id));
        }
        Some(Verdict {
            label,
            tally,
            holding,
        })
    }
}
