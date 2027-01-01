//! Author-only slices over voices, images, and what is told of a record, plus the shared
//! speaker-knowledge and verdict judgment used by both `slice voice` and `R12_VOICE_KNOWLEDGE`.
use super::*;
use crate::projections::{folded, node_links};
use crate::schema::*;
use crate::slices::{bounded, Notes, SliceResult};
use serde_json::{json, Value};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldingKind {
    HoldsTrue,
    HoldsFalse,
    Unaware,
    Unsure,
    Misremembers,
    #[default]
    NotRecorded,
}

#[derive(Default)]
pub(crate) struct Holding<'a> {
    pub kind: HoldingKind,
    pub rests_on: Vec<&'a str>,
    pub later_belief: Option<&'a str>,
}

type Str = &'static str;
type Out = Result<SliceResult, ProjectionError>;
type Totals = BTreeMap<Str, usize>;
type Row<'a> = (&'a Record, &'a Saying, Floors);
type Verdict<'a> = (Str, Option<Str>, Vec<&'a str>, bool, Option<&'a str>);

fn add_note(notes: &mut Notes, id: &str, v: Value) {
    let Value::Object(mut m) = v else { return };
    m.retain(|_, v| {
        !v.is_null()
            && v.as_str().is_none_or(|s| !s.is_empty())
            && v.as_array().is_none_or(|a| !a.is_empty())
            && v.as_object().is_none_or(|o| !o.is_empty())
    });
    if !m.is_empty() {
        notes.insert(id.into(), m);
    }
}
fn non_canon(r: &Record) -> bool {
    use FactRole::*;
    matches!(&r.body, Body::Fact(f) if matches!(f.role, Some(Claim | Alibi | RedHerring | HotNote | Tombstone)))
}
fn dedup(mut ids: Vec<&str>) -> Vec<&str> {
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(*id));
    ids
}
fn sorted_sayings(snap: &Snapshot, keep: impl Fn(&Saying) -> bool) -> Vec<Row<'_>> {
    let mut out = Vec::new();
    for (r, s) in snap.sayings() {
        if keep(s) {
            out.push((r, s, Floors::of(r, &snap.records)));
        }
    }
    let ord = |o: Option<i64>| o.unwrap_or(i64::MAX);
    out.sort_by_key(|&(r, _, f)| (ord(f.page), ord(f.story), &r.id));
    out
}
fn bad(slice: &str, want: &str, target: &str) -> ProjectionError {
    ProjectionError::Invalid(format!("slice '{slice}' needs {want}, not {target}"))
}
fn finish(limit: usize, found: Vec<&Record>, notes: Notes, totals: impl Into<Totals>) -> Out {
    let mut res = bounded(limit, found).with_notes(notes);
    res.totals = totals.into();
    Ok(res)
}

/// Shared speaker-knowledge and verdict logic over any set of live records.
pub(crate) struct TellingIndex<'a> {
    records: HashMap<&'a str, &'a Record>,
}

impl<'a> TellingIndex<'a> {
    pub(crate) fn new(iter: impl IntoIterator<Item = &'a Record>) -> Self {
        Self {
            records: iter.into_iter().map(|r| (r.id.as_str(), r)).collect(),
        }
    }
    pub(crate) fn story_time(&self, r: &'a Record) -> Option<i64> {
        Floors::from_lookup(r, |id| self.records.get(id).copied()).story
    }

    fn truth(&self, id: &'a str) -> Option<(bool, Vec<&'a str>)> {
        let &t = self.records.get(id)?;
        let mut refuter: Option<(&'a str, &'a str)> = None;
        for &r in self.records.values() {
            let Body::Edge(e) = &r.body else { continue };
            let ok = e.rel == Rel::Refutes && e.dst == id && r.canon_status == Status::Committed;
            let Some(&s) = ok.then(|| self.records.get(e.src.as_str())).flatten() else {
                continue;
            };
            if s.canon_status == Status::Committed && !non_canon(s) {
                let c = (r.id.as_str(), e.src.as_str());
                refuter = Some(refuter.map_or(c, |m| m.min(c)));
            }
        }
        if let Some((edge, src)) = refuter {
            return Some((false, vec![id, edge, src]));
        }
        match &t.body {
            Body::Fact(f) if f.role == Some(FactRole::Tombstone) => Some((false, vec![id])),
            Body::Fact(_) if !non_canon(t) => Some((true, vec![id])),
            Body::Event(ev) if ev.staging_mode != StagingMode::Dream => Some((true, vec![id])),
            _ => None,
        }
    }

    /// What `speaker` holds about `target` at story time `at`.
    pub(crate) fn speaker_holding(
        &self,
        speaker: &'a str,
        target: &'a str,
        at: Option<i64>,
    ) -> Holding<'a> {
        use HoldingKind::*;
        let holder = match self.records.get(speaker).map(|r| &r.body) {
            Some(Body::Voice(v)) if v.effective_knows() == VoiceKnows::Everything => {
                let Some((so, mut ids)) = self.truth(target) else {
                    return Holding::default();
                };
                ids.insert(0, speaker);
                let (kind, rests_on) = (if so { HoldsTrue } else { HoldsFalse }, dedup(ids));
                return Holding {
                    kind,
                    rests_on,
                    later_belief: None,
                };
            }
            Some(Body::Voice(v)) => v.char_id.as_deref(),
            Some(Body::Char(_)) => Some(speaker),
            _ => None,
        };
        let Some(holder) = holder else {
            return Holding::default();
        };
        let mut bs = Vec::new();
        for &r in self.records.values() {
            let Body::Belief(b) = &r.body else { continue };
            if b.modality != Modality::Factual || b.holder != holder || b.target != target {
                continue;
            }
            let bt = self.story_time(r);
            let k = (bt, r.valid_from_page, r.id.as_str());
            let after = matches!((bt, at), (Some(bt), Some(st)) if bt > st);
            bs.push((k, b.epistemic_state, after));
        }
        let later_belief = bs
            .iter()
            .filter(|x| x.2)
            .min_by_key(|x| x.0)
            .map(|x| x.0 .2);
        let (kind, rests_on) = match bs.iter().filter(|x| !x.2).max_by_key(|x| x.0) {
            Some(&(k, Epistemic::KnowsTrue, _)) => (HoldsTrue, vec![k.2]),
            Some(&(k, Epistemic::BelievesFalse, _)) => (HoldsFalse, vec![k.2]),
            Some(&(k, Epistemic::Unaware, _)) => (Unaware, vec![k.2]),
            Some(&(k, Epistemic::Suspects | Epistemic::Uncertain, _)) => (Unsure, vec![k.2]),
            Some(&(k, Epistemic::Misremembers, _)) => (Misremembers, vec![k.2]),
            None => (NotRecorded, Vec::new()),
        };
        Holding {
            kind,
            rests_on,
            later_belief,
        }
    }

    fn judge(&self, r: &'a Record, s: &'a Saying) -> Option<Verdict<'a>> {
        use {HoldingKind::*, SayingHow::*};
        let how = s.how.filter(|h| matches!(h, Asserts | Denies | Hides))?;
        let target = s.target.as_deref()?;
        let h = self.speaker_holding(&s.speaker, target, self.story_time(r));
        let truth = self.truth(target);
        let so = truth.as_ref().map(|x| x.0);
        let (label, tally, use_truth) = match (how, h.kind, so) {
            (Asserts, HoldsFalse, _) | (Denies, HoldsTrue, _) => ("lie", Some("lies"), false),
            (Asserts, HoldsTrue, Some(false)) => ("mistake", Some("mistakes"), true),
            (Denies, HoldsFalse, Some(true)) => ("mistake", Some("mistakes"), true),
            (Asserts | Denies, Misremembers, _) => ("mistake", Some("mistakes"), false),
            (Asserts, HoldsTrue, s) | (Denies, HoldsFalse, s) => {
                ("matches_belief", None, s.is_some())
            }
            (Hides, HoldsTrue, _) => ("hidden_though_known", Some("hidden_though_known"), false),
            (Hides, Unaware, _) => ("unaware", None, false),
            _ => ("unknown", Some("unknown_belief"), false),
        };
        let mut rests = h.rests_on;
        if use_truth {
            rests.extend(truth.iter().flat_map(|x| x.1.iter().copied()));
        } else if !rests.is_empty() {
            rests.push(target);
        }
        let (nr, rests) = (h.kind == NotRecorded, dedup(rests));
        Some((label, tally, rests, nr, h.later_belief))
    }
}

/// What a `Voice` (narration only) or `Char` (speech plus its `Voice`s' narration) says.
pub(crate) fn voice_slice(snap: &Snapshot, target: &str, limit: usize) -> Out {
    let err = || bad("voice", "a Voice or Char", target);
    let root = snap.get(target).ok_or_else(err)?;
    let (knows, char_id, mut voices) = match &root.body {
        Body::Voice(v) => (v.effective_knows(), v.char_id.as_deref(), Vec::new()),
        Body::Char(_) => {
            let mut vs = Vec::new();
            for (r, v) in snap.voices() {
                if v.char_id.as_deref() == Some(target) {
                    vs.push(r);
                }
            }
            (VoiceKnows::Own, None, vs)
        }
        _ => return Err(err()),
    };
    voices.sort_by_key(|r| &r.id);
    let vids: HashSet<&str> = voices.iter().map(|r| r.id.as_str()).collect();
    let index = TellingIndex::new(snap.records.values());
    let sayings = sorted_sayings(snap, |s| {
        s.speaker == target || vids.contains(s.speaker.as_str())
    });

    let (mut notes, mut found) = (Notes::new(), vec![root]);
    found.extend(voices.iter().copied());
    let mut name_order: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let ks =
        "sayings speech narration lies mistakes hidden_though_known unknown_belief names likens";
    let mut totals: Totals = ks.split(' ').map(|k| (k, 0)).collect();
    totals.insert("sayings", sayings.len());

    for &(r, s, at) in &sayings {
        found.push(r);
        let narr = matches!(snap.get(&s.speaker).map(|x| &x.body), Some(Body::Voice(_)));
        let kind = if narr { "narration" } else { "speech" };
        *totals.entry(kind).or_insert(0) += 1;
        let judged = index.judge(r, s);
        if let Some((_, tally, ref rests, _, _)) = judged {
            found.extend(rests.iter().filter_map(|id| snap.get(id)));
            if let Some(k) = tally {
                *totals.entry(k).or_insert(0) += 1;
            }
        } else if s.how == Some(SayingHow::Names) {
            *totals.entry("names").or_insert(0) += 1;
            if let Some(t) = s.target.as_deref() {
                name_order.entry(t).or_default().push(&r.id);
            }
        } else if s.how == Some(SayingHow::Likens) {
            *totals.entry("likens").or_insert(0) += 1;
        }
        let (verdict, rests, nr, later) =
            judged.map_or((None, vec![], false, None), |j| (Some(j.0), j.2, j.3, j.4));
        let v = json!({
            "kind": kind, "page": at.page, "verdict": verdict, "rests_on": rests,
            "belief": nr.then_some("not_recorded"), "belief_changes_later": later,
        });
        add_note(&mut notes, &r.id, v);
    }

    let vids_list: Vec<_> = voices.iter().map(|r| &r.id).collect();
    let rv = json!({"knows": word(&knows), "char_id": char_id, "voices": vids_list, "name_order": name_order});
    add_note(&mut notes, &root.id, rv);
    finish(limit, found, notes, totals)
}

/// Every place an `Image` (or descendant) appears in page order, whether it is also explicitly real
/// (`as` a story node, or `evokes` with `props.real: true`), and unlinked pairs of likened targets.
pub(crate) fn image_slice(snap: &Snapshot, target: &str, limit: usize) -> Out {
    let err = || bad("image", "an Image or likened node", target);
    let root = snap.node(target).ok_or_else(err)?;
    let is_img = matches!(root.body, Body::Image(_));
    let used = |(_, s): (&Record, &Saying)| {
        s.how == Some(SayingHow::Likens) && s.liken_as.as_deref() == Some(target)
    };
    if !is_img && !snap.sayings().any(used) {
        return Err(err());
    }

    let (mut family, mut children) = (BTreeSet::from([root.id.as_str()]), Vec::new());
    while let Some((r, _)) = snap.images().find(|(r, i)| {
        !family.contains(r.id.as_str())
            && i.parent_id.as_deref().is_some_and(|p| family.contains(p))
    }) {
        family.insert(&r.id);
        children.push(r);
    }
    children.sort_by_key(|r| &r.id);

    let page_of = |r| Floors::of(r, &snap.records).page;
    let mut items = Vec::new();
    for (r, s) in snap.sayings() {
        if let (Some(SayingHow::Likens), Some(a), Some(t)) =
            (s.how, s.liken_as.as_deref(), s.target.as_deref())
        {
            if family.contains(a) {
                items.push((r, a, t, page_of(r)));
            }
        }
    }
    for (r, e) in snap.edges() {
        if e.rel == Rel::Evokes && family.contains(e.dst.as_str()) {
            let p = page_of(r).or_else(|| snap.get(&e.src).and_then(page_of));
            items.push((r, e.dst.as_str(), e.src.as_str(), p));
        }
    }
    items.sort_by_key(|x| (x.3.unwrap_or(i64::MAX), &x.0.id));

    let (mut notes, mut order, mut found) = (Notes::new(), Vec::new(), vec![root]);
    found.extend(children.iter().copied());
    let mut real = Vec::new();
    if !is_img {
        real.push(json!({"record_id": root.id, "via": root.id}));
    }
    let mut likened: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

    for &(rec, image, tgt, page) in &items {
        order.push(rec.id.as_str());
        found.push(rec);
        found.extend(snap.get(tgt));
        let (kind, is_real) = match &rec.body {
            Body::Saying(_) => {
                likened.entry(tgt).or_default().push(&rec.id);
                ("likens", false)
            }
            Body::Edge(e) if e.flag("real") => {
                real.push(json!({"record_id": tgt, "via": rec.id}));
                ("evokes", true)
            }
            Body::Edge(_) => ("evokes", false),
            _ => unreachable!(),
        };
        let v = json!({"kind": kind, "page": page, "real": is_real.then_some(true), "rests_on": [rec.id.as_str(), tgt, image]});
        add_note(&mut notes, &rec.id, v);
    }

    let links = node_links(snap);
    let keys: Vec<&str> = likened.keys().copied().collect();
    let mut unlinked = Vec::new();
    for (i, &a) in keys.iter().enumerate() {
        for &b in &keys[i + 1..] {
            if !links.get(a).is_some_and(|adj| adj.contains(b)) {
                let rests = dedup(likened[a].iter().chain(&likened[b]).copied().collect());
                unlinked.push(json!({"targets": [a, b], "rests_on": rests}));
            }
        }
    }

    let cids: Vec<_> = children.iter().map(|r| &r.id).collect();
    let rv = json!({"children": cids, "order": order, "is_real_thing": !real.is_empty(), "real_things": real, "unlinked_pairs": unlinked});
    add_note(&mut notes, &root.id, rv);
    let (a, r, u) = (items.len(), real.len(), unlinked.len());
    let t = [
        ("appearances", a),
        ("real_things", r),
        ("unlinked_pairs", u),
    ];
    finish(limit, found, notes, t)
}

/// Everything said about one node in page order: first sight vs first name, unlabelled mentions,
/// likenings, and recognition delay.
pub(crate) fn told_slice(snap: &Snapshot, target: &str, limit: usize) -> Out {
    let root = snap
        .node(target)
        .ok_or_else(|| bad("told", "a node", target))?;
    let mut terms: Vec<_> = root.aliases().iter().map(|s| folded(s)).collect();
    terms.extend(root.label().into_iter().map(folded));
    if let Body::Char(c) = &root.body {
        terms.push(folded(&c.public_name));
    }
    terms.retain(|s| !s.is_empty());

    let sayings = sorted_sayings(snap, |s| s.target.as_deref() == Some(target));
    let mut first_seen: Option<(i64, &str)> = None;
    for r in snap.records.values() {
        let hit = match &r.body {
            Body::Event(ev) => {
                r.id == target
                    || ev.location_id.as_deref() == Some(target)
                    || ev.present_chars().any(|c| c == target)
                    || ev.mentions.iter().any(|m| m == target)
            }
            Body::Edge(e) => e.src == target || e.dst == target,
            Body::Reader(x) => x.target == target && x.exposure != Exposure::Withheld,
            Body::Saying(s) => {
                s.target.as_deref() == Some(target) && s.how != Some(SayingHow::Hides)
            }
            _ => false,
        };
        if let Some(p) = hit.then(|| Floors::of(r, &snap.records).page).flatten() {
            let c = (p, r.id.as_str());
            first_seen = Some(first_seen.map_or(c, |m| m.min(c)));
        }
    }

    let (mut first_named, mut names, mut likens, mut unlab) = (None, 0, 0, 0);
    let (mut angles, mut order, mut notes) =
        (HashMap::<Angle, usize>::new(), Vec::new(), Notes::new());

    for &(r, s, at) in &sayings {
        order.push(r.id.as_str());
        let mut unlabelled = false;
        if s.how != Some(SayingHow::Hides) && !s.words.is_empty() {
            let f = folded(&s.words);
            if terms.is_empty() || terms.iter().any(|t| f.contains(t.as_str())) {
                first_named.get_or_insert((at.page, r.id.as_str()));
            } else {
                unlabelled = true;
                unlab += 1;
            }
        }
        names += usize::from(s.how == Some(SayingHow::Names));
        likens += usize::from(s.how == Some(SayingHow::Likens));
        let mut prev = None;
        if let Some(a) = s.angle {
            let p = angles.entry(a).or_insert(0);
            prev = (*p > 0).then_some(*p);
            *p += 1;
        }
        let start = at.page.or(first_seen.map(|x| x.0));
        let delay = s.recognized_at.and_then(|rec| start.map(|f| rec - f));
        let v = json!({"page": at.page, "unlabelled": unlabelled.then_some(true), "same_angle_before": prev, "pages_until_recognized": delay});
        add_note(&mut notes, &r.id, v);
    }

    let fs = first_seen.map(|(p, id)| json!({"page": p, "record_id": id}));
    let fn_ = first_named.map(|(p, id)| json!({"page": p, "record_id": id}));
    let gap = match (first_seen, first_named) {
        (Some((sp, _)), Some((Some(np), _))) if np >= sp => Some(np - sp),
        _ => None,
    };
    let rv =
        json!({"first_seen": fs, "first_named": fn_, "pages_until_named": gap, "order": order});
    add_note(&mut notes, &root.id, rv);
    let mut found = vec![root];
    found.extend(first_seen.and_then(|(_, id)| snap.get(id)));
    found.extend(sayings.iter().map(|x| x.0));
    let n = sayings.len();
    let t = [
        ("sayings", n),
        ("names", names),
        ("likens", likens),
        ("unlabelled", unlab),
    ];
    finish(limit, found, notes, t)
}
