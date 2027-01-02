//! Author-only slices over voices, images and what is told of a node.
use super::*;
use crate::knowledge::{HoldingKind, TellingIndex};
use crate::projections::{folded, node_links};
use crate::schema::*;
use crate::slices::{bounded, Notes, SliceResult};
use serde_json::{json, Value};
use unicode_segmentation::UnicodeSegmentation;

fn add_note(notes: &mut Notes, id: &str, value: Value) {
    let Value::Object(mut fields) = value else {
        unreachable!()
    };
    fields.retain(|_, v| match v {
        Value::Null => false,
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => true,
    });
    if !fields.is_empty() {
        notes.insert(id.into(), fields);
    }
}

struct Line<'a> {
    record: &'a Record,
    saying: &'a Saying,
    at: Floors,
}

fn sorted_sayings(snap: &Snapshot, keep: impl Fn(&Saying) -> bool) -> Vec<Line<'_>> {
    let mut lines: Vec<_> = snap
        .sayings()
        .filter(|(_, s)| keep(s))
        .map(|(record, saying)| Line {
            record,
            saying,
            at: Floors::of(record, &snap.records),
        })
        .collect();
    lines.sort_by_key(|line| {
        let at = line.at;
        (
            at.page.is_none(),
            at.page,
            at.story.is_none(),
            at.story,
            &line.record.id,
        )
    });
    lines
}

fn bad(slice: &str, want: &str, target: &str) -> ProjectionError {
    ProjectionError::Invalid(format!("slice '{slice}' needs {want}, not {target}"))
}

fn finish(
    limit: usize,
    found: Vec<&Record>,
    notes: Notes,
    totals: impl Into<BTreeMap<&'static str, usize>>,
) -> SliceResult {
    SliceResult {
        totals: totals.into(),
        ..bounded(limit, found).with_notes(notes)
    }
}

/// A Voice gives its narration. A Char also gives direct speech and all their tellings.
pub(crate) fn voice_slice(
    snap: &Snapshot,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let err = || bad("voice", "a Voice or Char", target);
    let root = snap.get(target).ok_or_else(err)?;
    let (knows, char_id) = match &root.body {
        Body::Voice(v) => (v.effective_knows(), v.char_id.as_deref()),
        Body::Char(_) => (VoiceKnows::Own, None),
        _ => return Err(err()),
    };
    let voices: BTreeSet<_> = snap
        .voices()
        .filter(|(_, v)| v.char_id.as_deref() == Some(target))
        .map(|(r, _)| r.id.as_str())
        .collect();
    let lines = sorted_sayings(snap, |s| {
        s.speaker == target || voices.contains(s.speaker.as_str())
    });
    let index = TellingIndex::new(snap.records.values());
    let mut totals = BTreeMap::from([
        ("sayings", lines.len()),
        ("speech", 0),
        ("narration", 0),
        ("lies", 0),
        ("mistakes", 0),
        ("hidden_though_known", 0),
        ("unknown_belief", 0),
        ("names", 0),
        ("likens", 0),
    ]);
    let mut notes = Notes::new();
    let mut found = vec![root];
    let mut name_order: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    found.extend(lines.iter().map(|line| line.record));
    for Line { record, saying, at } in lines {
        let kind = if matches!(
            snap.get(&saying.speaker).map(|r| &r.body),
            Some(Body::Voice(_))
        ) {
            "narration"
        } else {
            "speech"
        };
        *totals.entry(kind).or_default() += 1;
        let mut note = json!({"kind": kind, "page": at.page});
        if let Some(verdict) = index.judge(record, saying) {
            let holding = verdict.holding;
            if let Some(key) = verdict.tally {
                *totals.entry(key).or_default() += 1;
            }
            found.extend(holding.rests_on.iter().filter_map(|id| snap.get(id)));
            note["verdict"] = json!(verdict.label);
            note["rests_on"] = json!(holding.rests_on);
            note["belief_changes_later"] = json!(holding.later_belief);
            if holding.kind == HoldingKind::NotRecorded {
                note["belief"] = json!("not_recorded");
            }
        } else if saying.how == Some(SayingHow::Names) {
            *totals.entry("names").or_default() += 1;
            if let Some(t) = saying.target.as_deref() {
                name_order.entry(t).or_default().push(&record.id);
            }
        } else if saying.how == Some(SayingHow::Likens) {
            *totals.entry("likens").or_default() += 1;
        }
        add_note(&mut notes, &record.id, note);
    }
    found.extend(voices.iter().filter_map(|id| snap.get(id)));
    add_note(
        &mut notes,
        &root.id,
        json!({
            "knows": knows, "char_id": char_id, "voices": voices, "name_order": name_order,
        }),
    );
    Ok(finish(limit, found, notes, totals))
}

struct Appearance<'a> {
    record: &'a Record,
    image: &'a str,
    target: &'a str,
    kind: &'static str,
    page: Option<i64>,
}

/// Every use of an Image or its descendants, including literal appearances.
pub(crate) fn image_slice(
    snap: &Snapshot,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let err = || bad("image", "an Image or likened node", target);
    let root = snap.node(target).ok_or_else(err)?;
    let is_image = matches!(root.body, Body::Image(_));
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for (r, image) in snap.images() {
        if let Some(parent) = &image.parent_id {
            children.entry(parent).or_default().push(&r.id);
        }
    }
    let mut family = BTreeSet::new();
    let mut pending = vec![target];
    while let Some(id) = pending.pop() {
        if family.insert(id) {
            pending.extend(children.remove(id).unwrap_or_default());
        }
    }

    let mut items = Vec::new();
    for (record, s) in snap.sayings() {
        let Some(subject) = s.target.as_deref() else {
            continue;
        };
        let (image, kind) = match s.liken_as.as_deref() {
            Some(image) if family.contains(image) => (image, "likens"),
            _ if is_image && family.contains(subject) && s.how != Some(SayingHow::Hides) => {
                (subject, "mention")
            }
            _ => continue,
        };
        items.push(Appearance {
            record,
            image,
            target: subject,
            kind,
            page: Floors::of(record, &snap.records).page,
        });
    }
    if !is_image && items.is_empty() {
        return Err(err());
    }
    let mut shown = HashMap::new();
    for (_, x, page) in snap.disclosures() {
        let first = shown.entry(x.target.as_str()).or_insert(page);
        *first = page.min(*first);
    }
    for (record, e) in snap.edges() {
        if e.rel == Rel::Evokes && family.contains(e.dst.first()) {
            items.push(Appearance {
                record,
                image: e.dst.first(),
                target: &e.src,
                kind: "evokes",
                page: Floors::of(record, &snap.records)
                    .page
                    .or_else(|| shown.get(e.src.as_str()).copied()),
            });
        }
    }
    items.sort_by_key(|item| (item.page.is_none(), item.page, &item.record.id));

    let mut notes = Notes::new();
    let mut found = vec![root];
    let mut real = Vec::new();
    if !root.is_author_only() {
        real.push(json!({"record_id": root.id, "via": root.id}));
    }
    let mut likened: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut order = Vec::new();
    found.extend(items.iter().map(|item| item.record));
    for item in items {
        let id = item.record.id.as_str();
        order.push(id);
        found.extend(snap.get(item.target));
        if item.kind == "likens" {
            likened.entry(item.target).or_default().push(id);
        }
        let literal = matches!(&item.record.body, Body::Edge(e) if e.flag("real"));
        if literal {
            real.push(json!({"record_id": item.target, "via": id}));
        }
        add_note(
            &mut notes,
            id,
            json!({
                "kind": item.kind, "page": item.page, "real": literal.then_some(true),
                "rests_on": [id, item.target, item.image],
            }),
        );
    }
    family.remove(target);
    found.extend(family.iter().filter_map(|id| snap.get(id)));

    // Count all missing links without allocating a quadratic result for a recurring image.
    let links = node_links(snap);
    let linked = likened
        .keys()
        .map(|&a| {
            links
                .get(a)
                .into_iter()
                .flatten()
                .filter(|&&b| a < b && likened.contains_key(b))
                .count()
        })
        .sum::<usize>();
    let n = likened.len();
    let missing = n.saturating_mul(n.saturating_sub(1)) / 2 - linked;
    let mut pairs = Vec::new();
    let keys: Vec<_> = likened.keys().copied().collect();
    'pairs: for (i, &a) in keys.iter().enumerate() {
        for &b in &keys[i + 1..] {
            if !links.get(a).is_some_and(|adj| adj.contains(b)) {
                let rests: Vec<_> = likened[a].iter().chain(&likened[b]).collect();
                pairs.push(json!({"targets": [a, b], "rests_on": rests}));
                if pairs.len() == limit {
                    break 'pairs;
                }
            }
        }
    }
    let totals = [
        ("appearances", order.len()),
        ("real_things", real.len()),
        ("unlinked_pairs", missing),
    ];
    add_note(
        &mut notes,
        &root.id,
        json!({
            "children": family, "order": order, "is_real_thing": !real.is_empty(),
            "real_things": real, "unlinked_pairs": pairs,
        }),
    );
    let mut result = finish(limit, found, notes, totals);
    result.truncated |= pairs.len() < missing;
    Ok(result)
}

// A name can be a phrase. Don't find Ann in "annual".
fn contains_name(words: &str, names: &[String]) -> bool {
    let boundaries: HashSet<_> = words
        .split_word_bound_indices()
        .map(|(i, _)| i)
        .chain([words.len()])
        .collect();
    names.iter().any(|name| {
        words.match_indices(name).any(|(start, _)| {
            let end = start + name.len();
            let possessive = ["'s", "’s"].iter().any(|suffix| {
                words[end..].starts_with(suffix) && boundaries.contains(&(end + suffix.len()))
            });
            boundaries.contains(&start) && (boundaries.contains(&end) || possessive)
        })
    })
}

/// Everything said about one node in page order: first sight vs first name, unlabelled mentions,
/// likenings, and recognition delay.
pub(crate) fn told_slice(
    snap: &Snapshot,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let root = snap
        .node(target)
        .ok_or_else(|| bad("told", "a node", target))?;
    let mut terms: Vec<_> = root.aliases().iter().map(|s| folded(s)).collect();
    terms.extend(root.label().into_iter().map(folded));
    if let Body::Char(c) = &root.body {
        terms.push(folded(&c.public_name));
    }
    terms.retain(|s| !s.is_empty());

    let about =
        |s: &Saying| s.target.as_deref() == Some(target) || s.liken_as.as_deref() == Some(target);
    let sayings = sorted_sayings(snap, about);
    let mut first_seen: Option<(i64, &str)> = None;
    for r in snap.records.values() {
        let hit = match &r.body {
            Body::Event(ev) => {
                r.id == target
                    || ev.location_id.as_deref() == Some(target)
                    || ev.present_chars().any(|c| c == target)
                    || ev.mentions.iter().any(|m| m == target)
            }
            Body::Edge(e) => e.src == target || e.dst.contains(target),
            Body::Reader(x) => x.target == target && x.exposure != Exposure::Withheld,
            Body::Saying(s) => about(s) && s.how != Some(SayingHow::Hides),
            _ => false,
        };
        if let Some(p) = hit.then(|| Floors::of(r, &snap.records).page).flatten() {
            let c = (p, r.id.as_str());
            first_seen = Some(first_seen.map_or(c, |m| m.min(c)));
        }
    }

    let mut first_named = None;
    let mut names = 0;
    let mut likens = 0;
    let mut unlabelled_count = 0;
    let mut angles = HashMap::<Angle, usize>::new();
    let mut order = Vec::new();
    let mut notes = Notes::new();

    for Line {
        record: r,
        saying: s,
        at,
    } in &sayings
    {
        order.push(r.id.as_str());
        let mut unlabelled = false;
        if s.how != Some(SayingHow::Hides) && !s.words.trim().is_empty() {
            if contains_name(&folded(&s.words), &terms) {
                first_named.get_or_insert((at.page, r.id.as_str()));
            } else {
                unlabelled = true;
                unlabelled_count += 1;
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
        let delay = s
            .recognized_at
            .zip(at.page)
            .filter(|(recognized, page)| recognized >= page)
            .map(|(recognized, page)| recognized.abs_diff(page));
        add_note(
            &mut notes,
            &r.id,
            json!({
                "page": at.page, "unlabelled": unlabelled.then_some(true),
                "same_angle_before": prev, "pages_until_recognized": delay,
            }),
        );
    }

    let seen = first_seen.map(|(p, id)| json!({"page": p, "record_id": id}));
    let named = first_named.map(|(p, id)| json!({"page": p, "record_id": id}));
    let gap = match (first_seen, first_named) {
        (Some((sp, _)), Some((Some(np), _))) if np >= sp => Some(np.abs_diff(sp)),
        _ => None,
    };
    add_note(
        &mut notes,
        &root.id,
        json!({
            "first_seen": seen, "first_named": named, "pages_until_named": gap, "order": order,
        }),
    );
    let mut found = vec![root];
    found.extend(first_seen.and_then(|(_, id)| snap.get(id)));
    found.extend(sayings.iter().map(|line| line.record));
    let totals = [
        ("sayings", sayings.len()),
        ("names", names),
        ("likens", likens),
        ("unlabelled", unlabelled_count),
    ];
    Ok(finish(limit, found, notes, totals))
}
