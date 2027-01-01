//! Author-only slices over voices, images, and what is told of a record.
//!
//! These are findings, not errors, and never scores. Every finding names the records it rests on.
use super::*;
use crate::projections::{folded, node_links};
use crate::schema::*;
use crate::slices::{bounded, Notes, SliceResult};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone)]
enum StoryTruth<'a> {
    True(Vec<&'a str>),
    False(Vec<&'a str>),
    Undetermined,
}

fn is_non_canon_fact(r: &Record) -> bool {
    matches!(
        r.body,
        Body::Fact(Fact {
            role: Some(
                FactRole::Claim
                    | FactRole::Alibi
                    | FactRole::RedHerring
                    | FactRole::HotNote
                    | FactRole::Tombstone
            ),
            ..
        })
    )
}

fn story_truth<'a>(snap: &'a Snapshot, target_id: &'a str) -> StoryTruth<'a> {
    let Some(target) = snap.get(target_id) else {
        return StoryTruth::Undetermined;
    };
    let mut refuters: Vec<(&'a str, &'a str)> = snap
        .edges()
        .filter(|(er, e)| {
            e.rel == Rel::Refutes
                && e.dst == target_id
                && er.canon_status == Status::Committed
                && snap.get(&e.src).is_some_and(|src| {
                    src.canon_status == Status::Committed && !is_non_canon_fact(src)
                })
        })
        .map(|(er, e)| (er.id.as_str(), e.src.as_str()))
        .collect();
    refuters.sort_unstable();
    if let Some((edge_id, src_id)) = refuters.first() {
        return StoryTruth::False(vec![target_id, edge_id, src_id]);
    }
    match &target.body {
        Body::Fact(Fact {
            role: Some(FactRole::Tombstone),
            ..
        }) => StoryTruth::False(vec![target_id]),
        Body::Fact(_) if is_non_canon_fact(target) => StoryTruth::Undetermined,
        Body::Fact(_) => StoryTruth::True(vec![target_id]),
        Body::Event(ev) if ev.staging_mode != StagingMode::Dream => {
            StoryTruth::True(vec![target_id])
        }
        _ => StoryTruth::Undetermined,
    }
}

fn sorted_sayings(
    snap: &Snapshot,
    pred: impl Fn(&Record, &Saying) -> bool,
) -> Vec<(&Record, &Saying, Floors)> {
    let mut items: Vec<_> = snap
        .sayings()
        .filter(|(r, s)| pred(r, s))
        .map(|(r, s)| (r, s, Floors::of(r, &snap.records)))
        .collect();
    items.sort_by_key(|(r, _, at)| {
        (
            at.page.is_none(),
            at.page,
            at.story.is_none(),
            at.story,
            &r.id,
        )
    });
    items
}

fn dedup_ids(mut ids: Vec<&str>) -> Vec<&str> {
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(*id));
    ids
}

/// What a voice (or character speaking in their own voice) says: lies, mistakes, withholdings,
/// forms of address in page order, and comparisons.
pub(crate) fn voice_slice(
    snap: &Snapshot,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let Some(root) = snap.get(target) else {
        return Err(ProjectionError::Invalid(format!(
            "slice 'voice' reads a Voice or Char, and {target} is not one in this view"
        )));
    };
    let (char_id, knows) = match &root.body {
        Body::Voice(v) => (v.char_id.as_deref(), v.effective_knows()),
        Body::Char(_) => (Some(root.id.as_str()), VoiceKnows::Own),
        _ => {
            return Err(ProjectionError::Invalid(format!(
                "slice 'voice' reads a Voice or Char, and {target} is not one in this view"
            )));
        }
    };

    let mut beliefs_by_target: HashMap<&str, Vec<(&Record, &Belief, Floors)>> = HashMap::new();
    if let Some(holder) = char_id {
        for (r, b) in snap.beliefs() {
            if b.holder == holder && b.modality == Modality::Factual {
                beliefs_by_target
                    .entry(b.target.as_str())
                    .or_default()
                    .push((r, b, Floors::of(r, &snap.records)));
            }
        }
    }

    let sayings = sorted_sayings(snap, |_, s| s.speaker == target);
    let mut notes = Notes::new();
    let mut lies = Vec::new();
    let mut mistakes = Vec::new();
    let mut hidden_though_known = Vec::new();
    let mut unknown_belief = Vec::new();
    let mut names_by_target: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut likens = Vec::new();
    let mut colored_sayings = Vec::new();
    let mut supporting: Vec<&Record> = Vec::new();

    for &(r, s, at) in &sayings {
        let mut s_note = Map::new();
        s_note.insert("how".into(), json!(word(&s.how)));
        s_note.insert("target".into(), json!(s.target));
        if let Some(page) = at.page {
            s_note.insert("page".into(), json!(page));
        }
        if let Some(cb) = &s.colored_by {
            s_note.insert("colored_by".into(), json!(cb));
            colored_sayings.push(json!({
                "saying_id": r.id,
                "target": s.target,
                "colored_by": cb,
                "page": at.page,
            }));
        }
        if let Some(angle) = s.angle {
            s_note.insert("angle".into(), json!(word(&angle)));
        }
        if let Some(rec) = s.recognized_at {
            s_note.insert("recognized_at".into(), json!(rec));
        }

        let truth = story_truth(snap, &s.target);
        let belief = beliefs_by_target
            .get(s.target.as_str())
            .and_then(|list| {
                list.iter()
                    .filter(|(_, _, bat)| {
                        !matches!((bat.story, at.story), (Some(bt), Some(st)) if bt > st)
                    })
                    .max_by_key(|(br, _, bat)| (bat.story, bat.page, &br.id))
            })
            .copied();

        match s.how {
            SayingHow::Asserts => {
                let (verdict, rests_on): (&str, Vec<&str>) = match (belief, &truth) {
                    (Some((br, b, _)), _) if b.epistemic_state == Epistemic::BelievesFalse => {
                        ("lie", vec![br.id.as_str(), s.target.as_str()])
                    }
                    (None, StoryTruth::False(tids)) if knows == VoiceKnows::Everything => {
                        let mut v = vec![root.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("lie", v)
                    }
                    (Some((br, b, _)), StoryTruth::False(tids))
                        if b.epistemic_state == Epistemic::KnowsTrue =>
                    {
                        let mut v = vec![br.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("mistake", v)
                    }
                    (Some((br, b, _)), _) if b.epistemic_state == Epistemic::Misremembers => {
                        ("mistake", vec![br.id.as_str(), s.target.as_str()])
                    }
                    (Some((br, b, _)), StoryTruth::True(tids))
                        if b.epistemic_state == Epistemic::KnowsTrue =>
                    {
                        let mut v = vec![br.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("matches_belief", v)
                    }
                    (None, StoryTruth::True(tids)) if knows == VoiceKnows::Everything => {
                        let mut v = vec![root.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("matches_belief", v)
                    }
                    (Some((br, _, _)), _) => ("unknown", vec![br.id.as_str()]),
                    (None, _) => ("unknown", vec![]),
                };
                let rests_on = dedup_ids(rests_on);
                s_note.insert("verdict".into(), json!(verdict));
                if !rests_on.is_empty() {
                    s_note.insert("rests_on".into(), json!(rests_on));
                } else {
                    s_note.insert("belief".into(), json!("not_recorded"));
                }
                for &id in &rests_on {
                    if let Some(rec) = snap.get(id) {
                        supporting.push(rec);
                    }
                }
                let entry = json!({
                    "saying_id": r.id,
                    "target": s.target,
                    "page": at.page,
                    "rests_on": rests_on,
                });
                match verdict {
                    "lie" => lies.push(entry),
                    "mistake" => mistakes.push(entry),
                    "unknown" => unknown_belief.push(json!({
                        "saying_id": r.id,
                        "target": s.target,
                        "how": "asserts",
                        "page": at.page,
                        "belief": if belief.is_none() { "not_recorded" } else { "inconclusive" },
                    })),
                    _ => {}
                }
            }
            SayingHow::Denies => {
                let (verdict, rests_on): (&str, Vec<&str>) = match (belief, &truth) {
                    (Some((br, b, _)), StoryTruth::True(tids) | StoryTruth::False(tids))
                        if b.epistemic_state == Epistemic::KnowsTrue =>
                    {
                        let mut v = vec![br.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("lie", v)
                    }
                    (Some((br, b, _)), StoryTruth::Undetermined)
                        if b.epistemic_state == Epistemic::KnowsTrue =>
                    {
                        ("lie", vec![br.id.as_str(), s.target.as_str()])
                    }
                    (None, StoryTruth::True(tids)) if knows == VoiceKnows::Everything => {
                        let mut v = vec![root.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("lie", v)
                    }
                    (Some((br, b, _)), StoryTruth::True(tids))
                        if b.epistemic_state == Epistemic::BelievesFalse =>
                    {
                        let mut v = vec![br.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("mistake", v)
                    }
                    (Some((br, b, _)), _) if b.epistemic_state == Epistemic::Misremembers => {
                        ("mistake", vec![br.id.as_str(), s.target.as_str()])
                    }
                    (Some((br, b, _)), StoryTruth::False(tids))
                        if b.epistemic_state == Epistemic::BelievesFalse =>
                    {
                        let mut v = vec![br.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("matches_belief", v)
                    }
                    (None, StoryTruth::False(tids)) if knows == VoiceKnows::Everything => {
                        let mut v = vec![root.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("matches_belief", v)
                    }
                    (Some((br, _, _)), _) => ("unknown", vec![br.id.as_str()]),
                    (None, _) => ("unknown", vec![]),
                };
                let rests_on = dedup_ids(rests_on);
                s_note.insert("verdict".into(), json!(verdict));
                if !rests_on.is_empty() {
                    s_note.insert("rests_on".into(), json!(rests_on));
                } else {
                    s_note.insert("belief".into(), json!("not_recorded"));
                }
                for &id in &rests_on {
                    if let Some(rec) = snap.get(id) {
                        supporting.push(rec);
                    }
                }
                let entry = json!({
                    "saying_id": r.id,
                    "target": s.target,
                    "page": at.page,
                    "rests_on": rests_on,
                });
                match verdict {
                    "lie" => lies.push(entry),
                    "mistake" => mistakes.push(entry),
                    "unknown" => unknown_belief.push(json!({
                        "saying_id": r.id,
                        "target": s.target,
                        "how": "denies",
                        "page": at.page,
                        "belief": if belief.is_none() { "not_recorded" } else { "inconclusive" },
                    })),
                    _ => {}
                }
            }
            SayingHow::Hides => {
                let (verdict, rests_on): (&str, Vec<&str>) = match (belief, &truth) {
                    (Some((br, b, _)), _) if b.epistemic_state == Epistemic::KnowsTrue => (
                        "hidden_though_known",
                        vec![br.id.as_str(), s.target.as_str()],
                    ),
                    (None, StoryTruth::True(tids)) if knows == VoiceKnows::Everything => {
                        let mut v = vec![root.id.as_str()];
                        v.extend(tids.iter().copied());
                        ("hidden_though_known", v)
                    }
                    (Some((br, b, _)), _) if b.epistemic_state == Epistemic::Unaware => {
                        ("unaware", vec![br.id.as_str(), s.target.as_str()])
                    }
                    (Some((br, _, _)), _) => ("unknown", vec![br.id.as_str()]),
                    (None, _) => ("unknown", vec![]),
                };
                let rests_on = dedup_ids(rests_on);
                s_note.insert("verdict".into(), json!(verdict));
                if !rests_on.is_empty() {
                    s_note.insert("rests_on".into(), json!(rests_on));
                } else {
                    s_note.insert("belief".into(), json!("not_recorded"));
                }
                for &id in &rests_on {
                    if let Some(rec) = snap.get(id) {
                        supporting.push(rec);
                    }
                }
                if verdict == "hidden_though_known" {
                    hidden_though_known.push(json!({
                        "saying_id": r.id,
                        "target": s.target,
                        "page": at.page,
                        "rests_on": rests_on,
                    }));
                } else if verdict == "unknown" {
                    unknown_belief.push(json!({
                        "saying_id": r.id,
                        "target": s.target,
                        "how": "hides",
                        "page": at.page,
                        "belief": if belief.is_none() { "not_recorded" } else { "inconclusive" },
                    }));
                }
            }
            SayingHow::Names => {
                s_note.insert("words".into(), json!(s.words));
                names_by_target
                    .entry(s.target.as_str())
                    .or_default()
                    .push(json!({
                        "saying_id": r.id,
                        "page": at.page,
                        "words": s.words,
                    }));
            }
            SayingHow::Likens => {
                if let Some(a) = &s.liken_as {
                    s_note.insert("as".into(), json!(a));
                }
                if let Some(form) = s.form {
                    s_note.insert("form".into(), json!(word(&form)));
                }
                if !s.ground.is_empty() {
                    s_note.insert("ground".into(), json!(s.ground));
                }
                likens.push(json!({
                    "saying_id": r.id,
                    "target": s.target,
                    "as": s.liken_as,
                    "form": s.form.map(|f| word(&f)),
                    "ground": s.ground,
                    "words": s.words,
                    "page": at.page,
                }));
            }
            SayingHow::Asks | SayingHow::Promises => {}
        }
        notes.insert(r.id.clone(), s_note);
    }

    let mut summary = Map::new();
    summary.insert("knows".into(), json!(word(&knows)));
    if let Some(c) = char_id {
        summary.insert("char_id".into(), json!(c));
    }
    if !lies.is_empty() {
        summary.insert("lies".into(), json!(lies));
    }
    if !mistakes.is_empty() {
        summary.insert("mistakes".into(), json!(mistakes));
    }
    if !hidden_though_known.is_empty() {
        summary.insert("hidden_though_known".into(), json!(hidden_though_known));
    }
    if !unknown_belief.is_empty() {
        summary.insert("unknown_belief".into(), json!(unknown_belief));
    }
    if !names_by_target.is_empty() {
        summary.insert("names".into(), json!(names_by_target));
    }
    if !likens.is_empty() {
        summary.insert("likens".into(), json!(likens));
    }
    if !colored_sayings.is_empty() {
        summary.insert("colored_sayings".into(), json!(colored_sayings));
    }
    notes.insert(root.id.clone(), summary);

    let totals = BTreeMap::from([
        ("sayings", sayings.len()),
        ("lies", lies.len()),
        ("mistakes", mistakes.len()),
        ("hidden_though_known", hidden_though_known.len()),
        ("unknown_belief", unknown_belief.len()),
        (
            "names",
            names_by_target.values().map(Vec::len).sum::<usize>(),
        ),
        ("likens", likens.len()),
    ]);
    let found = std::iter::once(root)
        .chain(sayings.iter().map(|(r, _, _)| *r))
        .chain(supporting);
    Ok(SliceResult {
        totals,
        ..bounded(limit, found).with_notes(notes)
    })
}

/// Every place an image (or one nested inside it) appears, in page order, with target and ground;
/// whether it is also a real thing in the story; and unlinked pairs of targets likened to it.
pub(crate) fn image_slice(
    snap: &Snapshot,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let Some(root) = snap.node(target) else {
        return Err(ProjectionError::Invalid(format!(
            "slice 'image' reads an Image (or a node used in 'as'), and {target} is not in this view"
        )));
    };
    let is_image = matches!(root.body, Body::Image(_));
    let used_as_liken = snap
        .sayings()
        .any(|(_, s)| s.how == SayingHow::Likens && s.liken_as.as_deref() == Some(target));
    if !is_image && !used_as_liken {
        return Err(ProjectionError::Invalid(format!(
            "slice 'image' reads an Image (or a node likened to in a Saying), and {target} is neither"
        )));
    }

    // Collect `target` and every descendant `Image` via `parent_id`.
    let mut children_by_parent: HashMap<&str, Vec<&Record>> = HashMap::new();
    for (r, img) in snap.images() {
        if let Some(parent) = img.parent_id.as_deref() {
            children_by_parent.entry(parent).or_default().push(r);
        }
    }
    let mut family: BTreeSet<&str> = BTreeSet::from([root.id.as_str()]);
    let mut child_records: Vec<&Record> = Vec::new();
    let mut queue = vec![root.id.as_str()];
    while let Some(cur) = queue.pop() {
        if let Some(kids) = children_by_parent.get(cur) {
            for &kid in kids {
                if family.insert(kid.id.as_str()) {
                    child_records.push(kid);
                    queue.push(kid.id.as_str());
                }
            }
        }
    }
    child_records.sort_by_key(|r| &r.id);

    enum Kind<'a> {
        Likens(&'a Saying),
        Evokes(&'a Edge),
    }
    struct Appearance<'a> {
        rec: &'a Record,
        kind: Kind<'a>,
        image: &'a str,
        target: &'a str,
        page: Option<i64>,
    }

    let mut items: Vec<Appearance<'_>> = Vec::new();
    for (r, s) in snap.sayings() {
        if s.how == SayingHow::Likens {
            if let Some(img) = s.liken_as.as_deref().filter(|a| family.contains(a)) {
                items.push(Appearance {
                    rec: r,
                    kind: Kind::Likens(s),
                    image: img,
                    target: s.target.as_str(),
                    page: Floors::of(r, &snap.records).page,
                });
            }
        }
    }
    for (r, e) in snap.edges() {
        if e.rel == Rel::Evokes && family.contains(e.dst.as_str()) {
            let page = Floors::of(r, &snap.records).page.or_else(|| {
                snap.get(&e.src)
                    .and_then(|src| Floors::of(src, &snap.records).page)
            });
            items.push(Appearance {
                rec: r,
                kind: Kind::Evokes(e),
                image: e.dst.as_str(),
                target: e.src.as_str(),
                page,
            });
        }
    }
    items.sort_by_key(|a| (a.page.is_none(), a.page, &a.rec.id));

    let mut notes = Notes::new();
    let mut appearances_summary = Vec::new();
    let mut real_things = Vec::new();
    let mut likened_targets: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut extra_nodes: Vec<&Record> = Vec::new();

    if !is_image {
        real_things.push(json!({
            "record_id": root.id,
            "kind": root.kind(),
            "via": root.id,
            "page": Floors::of(root, &snap.records).page,
        }));
    }

    for item in &items {
        let mut note = Map::new();
        note.insert("image".into(), json!(item.image));
        note.insert("target".into(), json!(item.target));
        if let Some(page) = item.page {
            note.insert("page".into(), json!(page));
        }
        if let Some(tnode) = snap.get(item.target) {
            extra_nodes.push(tnode);
        }
        match item.kind {
            Kind::Likens(s) => {
                note.insert("kind".into(), json!("likens"));
                note.insert("speaker".into(), json!(s.speaker));
                if let Some(form) = s.form {
                    note.insert("form".into(), json!(word(&form)));
                }
                if !s.ground.is_empty() {
                    note.insert("ground".into(), json!(s.ground));
                }
                if !s.words.is_empty() {
                    note.insert("words".into(), json!(s.words));
                }
                note.insert(
                    "rests_on".into(),
                    json!([item.rec.id, item.target, item.image]),
                );
                likened_targets
                    .entry(item.target)
                    .or_default()
                    .push(item.rec.id.as_str());
                appearances_summary.push(json!({
                    "record_id": item.rec.id,
                    "kind": "likens",
                    "image": item.image,
                    "target": item.target,
                    "speaker": s.speaker,
                    "form": s.form.map(|f| word(&f)),
                    "ground": s.ground,
                    "page": item.page,
                }));
            }
            Kind::Evokes(e) => {
                note.insert("kind".into(), json!("evokes"));
                let ground = e
                    .props
                    .get("ground")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !ground.is_empty() {
                    note.insert("ground".into(), json!(ground));
                }
                note.insert(
                    "rests_on".into(),
                    json!([item.rec.id, item.target, item.image]),
                );
                if let Some(src) = snap.get(item.target) {
                    if matches!(
                        src.body,
                        Body::Char(_)
                            | Body::Place(_)
                            | Body::Object(_)
                            | Body::Event(_)
                            | Body::Group(_)
                            | Body::Fact(_)
                            | Body::Thread(_)
                    ) {
                        real_things.push(json!({
                            "record_id": src.id,
                            "kind": src.kind(),
                            "via": item.rec.id,
                            "page": item.page,
                        }));
                    }
                }
                appearances_summary.push(json!({
                    "record_id": item.rec.id,
                    "kind": "evokes",
                    "image": item.image,
                    "target": item.target,
                    "ground": ground,
                    "page": item.page,
                }));
            }
        }
        notes.insert(item.rec.id.clone(), note);
    }

    // Quiet links: pairs of targets likened to this image family that no record links directly.
    let links = node_links(snap);
    let keys: Vec<&str> = likened_targets.keys().copied().collect();
    let mut unlinked_pairs = Vec::new();
    for (i, &a) in keys.iter().enumerate() {
        for &b in &keys[i + 1..] {
            let linked = links.get(a).is_some_and(|adj| adj.contains(b));
            if !linked {
                let mut rests_on = Vec::new();
                rests_on.extend(likened_targets[a].iter().copied());
                rests_on.extend(likened_targets[b].iter().copied());
                unlinked_pairs.push(json!({
                    "targets": [a, b],
                    "rests_on": dedup_ids(rests_on),
                }));
            }
        }
    }

    let mut summary = Map::new();
    if !child_records.is_empty() {
        summary.insert(
            "children".into(),
            json!(child_records.iter().map(|r| &r.id).collect::<Vec<_>>()),
        );
    }
    summary.insert("appearances".into(), json!(appearances_summary));
    summary.insert("is_real_thing".into(), json!(!real_things.is_empty()));
    if !real_things.is_empty() {
        summary.insert("real_things".into(), json!(real_things));
    }
    if !unlinked_pairs.is_empty() {
        summary.insert("unlinked_pairs".into(), json!(unlinked_pairs));
    }
    notes.insert(root.id.clone(), summary);

    let totals = BTreeMap::from([
        ("appearances", items.len()),
        ("real_things", real_things.len()),
        ("unlinked_pairs", unlinked_pairs.len()),
    ]);
    let found = std::iter::once(root)
        .chain(child_records)
        .chain(items.iter().map(|a| a.rec))
        .chain(extra_nodes);
    Ok(SliceResult {
        totals,
        ..bounded(limit, found).with_notes(notes)
    })
}

/// Everything said about one record, by whom, in page order: naming, likening, first sight vs
/// first name, unlabelled mentions, and recognition delay.
pub(crate) fn told_slice(
    snap: &Snapshot,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let Some(root) = snap.node(target) else {
        return Err(ProjectionError::Invalid(format!(
            "slice 'told' reads a node, and {target} is not one in this view"
        )));
    };

    let mut terms: Vec<String> = Vec::new();
    if let Some(label) = root.label() {
        if !label.trim().is_empty() {
            terms.push(folded(label));
        }
    }
    if let Body::Char(c) = &root.body {
        if !c.public_name.trim().is_empty() {
            terms.push(folded(&c.public_name));
        }
    }
    for alias in root.aliases() {
        if !alias.trim().is_empty() {
            terms.push(folded(alias));
        }
    }
    let holds_name = |words: &str| {
        if terms.is_empty() {
            return true;
        }
        let w = folded(words);
        terms.iter().any(|t| w.contains(t.as_str()))
    };

    let sayings = sorted_sayings(snap, |_, s| s.target == target);

    // First page where `target` appears on the page.
    let mut seen_candidates: Vec<(i64, &str)> = Vec::new();
    if let Body::Event(ev) = &root.body {
        if let Some(p) = ev.t_page {
            seen_candidates.push((p, root.id.as_str()));
        }
    }
    for (r, ev) in snap.events() {
        if let Some(p) = ev.t_page {
            let involves = ev.present_chars().any(|c| c == target)
                || ev.location_id.as_deref() == Some(target)
                || ev.mentions.iter().any(|m| m == target);
            if involves {
                seen_candidates.push((p, r.id.as_str()));
            }
        }
    }
    for (r, e) in snap.edges() {
        if e.src == target || e.dst == target {
            if let Some(p) = Floors::of(r, &snap.records).page {
                seen_candidates.push((p, r.id.as_str()));
            }
        }
    }
    for (r, x) in snap.reader_assertions() {
        if x.target == target && x.exposure != Exposure::Withheld {
            if let Some(p) = x.revealed_at_page {
                seen_candidates.push((p, r.id.as_str()));
            }
        }
    }
    for &(r, s, at) in &sayings {
        if s.how != SayingHow::Hides {
            if let Some(p) = at.page {
                seen_candidates.push((p, r.id.as_str()));
            }
        }
    }
    seen_candidates.sort_unstable();
    let first_seen = seen_candidates.first().copied();

    let mut first_named: Option<(Option<i64>, &str, &str)> = None;
    let mut names = Vec::new();
    let mut likens = Vec::new();
    let mut unlabelled = Vec::new();
    let mut recognition = Vec::new();
    let mut all_sayings = Vec::new();
    let mut angle_counts: HashMap<Angle, usize> = HashMap::new();
    let mut notes = Notes::new();

    for &(r, s, at) in &sayings {
        let mut s_note = Map::new();
        s_note.insert("speaker".into(), json!(s.speaker));
        s_note.insert("how".into(), json!(word(&s.how)));
        if let Some(page) = at.page {
            s_note.insert("page".into(), json!(page));
        }
        if !s.words.is_empty() {
            s_note.insert("words".into(), json!(s.words));
        }
        if let Some(cb) = &s.colored_by {
            s_note.insert("colored_by".into(), json!(cb));
        }
        let is_unlabelled =
            s.how != SayingHow::Hides && !s.words.is_empty() && !holds_name(&s.words);
        if is_unlabelled {
            s_note.insert("unlabelled".into(), json!(true));
            unlabelled.push(json!({
                "saying_id": r.id,
                "speaker": s.speaker,
                "how": word(&s.how),
                "page": at.page,
                "words": s.words,
                "angle": s.angle.map(|a| word(&a)),
            }));
        }
        if first_named.is_none()
            && s.how != SayingHow::Hides
            && !s.words.is_empty()
            && holds_name(&s.words)
        {
            first_named = Some((at.page, r.id.as_str(), s.words.as_str()));
        }
        if s.how == SayingHow::Names {
            names.push(json!({
                "saying_id": r.id,
                "speaker": s.speaker,
                "page": at.page,
                "words": s.words,
            }));
        }
        if s.how == SayingHow::Likens {
            if let Some(a) = &s.liken_as {
                s_note.insert("as".into(), json!(a));
            }
            if let Some(form) = s.form {
                s_note.insert("form".into(), json!(word(&form)));
            }
            if !s.ground.is_empty() {
                s_note.insert("ground".into(), json!(s.ground));
            }
            likens.push(json!({
                "saying_id": r.id,
                "speaker": s.speaker,
                "page": at.page,
                "as": s.liken_as,
                "form": s.form.map(|f| word(&f)),
                "ground": s.ground,
                "words": s.words,
            }));
        }
        if s.angle.is_some() || s.recognized_at.is_some() {
            if let Some(angle) = s.angle {
                s_note.insert("angle".into(), json!(word(&angle)));
                let prev = angle_counts.entry(angle).or_insert(0);
                if *prev > 0 {
                    s_note.insert("same_angle_before".into(), json!(*prev));
                }
                *prev += 1;
            }
            let from_page = at.page.or_else(|| first_seen.map(|(p, _)| p));
            let delay = match (from_page, s.recognized_at) {
                (Some(from), Some(rec)) => Some(rec - from),
                _ => None,
            };
            if let Some(rec) = s.recognized_at {
                s_note.insert("recognized_at".into(), json!(rec));
            }
            if let Some(d) = delay {
                s_note.insert("pages_until_recognized".into(), json!(d));
            }
            recognition.push(json!({
                "saying_id": r.id,
                "speaker": s.speaker,
                "angle": s.angle.map(|a| word(&a)),
                "from_page": from_page,
                "recognized_at": s.recognized_at,
                "pages_until_recognized": delay,
            }));
        }
        all_sayings.push(json!({
            "saying_id": r.id,
            "speaker": s.speaker,
            "how": word(&s.how),
            "page": at.page,
            "words": s.words,
        }));
        notes.insert(r.id.clone(), s_note);
    }

    let mut summary = Map::new();
    if let Some((page, rec_id)) = first_seen {
        summary.insert(
            "first_seen".into(),
            json!({"page": page, "record_id": rec_id}),
        );
    }
    if let Some((page, rec_id, words)) = first_named {
        summary.insert(
            "first_named".into(),
            json!({"page": page, "record_id": rec_id, "words": words}),
        );
        if let (Some((seen_p, _)), Some(named_p)) = (first_seen, page) {
            if named_p >= seen_p {
                summary.insert("pages_until_named".into(), json!(named_p - seen_p));
            }
        }
    }
    if !all_sayings.is_empty() {
        summary.insert("sayings".into(), json!(all_sayings));
    }
    if !names.is_empty() {
        summary.insert("names".into(), json!(names));
    }
    if !likens.is_empty() {
        summary.insert("likens".into(), json!(likens));
    }
    if !unlabelled.is_empty() {
        summary.insert("unlabelled".into(), json!(unlabelled));
    }
    if !recognition.is_empty() {
        summary.insert("recognition".into(), json!(recognition));
    }
    notes.insert(root.id.clone(), summary);

    let totals = BTreeMap::from([
        ("sayings", sayings.len()),
        ("names", names.len()),
        ("likens", likens.len()),
        ("unlabelled", unlabelled.len()),
    ]);
    let seen_rec = first_seen
        .and_then(|(_, id)| snap.get(id))
        .filter(|r| r.id != root.id);
    let found = std::iter::once(root)
        .chain(seen_rec)
        .chain(sayings.iter().map(|(r, _, _)| *r));
    Ok(SliceResult {
        totals,
        ..bounded(limit, found).with_notes(notes)
    })
}
