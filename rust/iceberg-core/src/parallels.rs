//! Parallels and foils: aligned correspondences, page order, gaps, and spoken lines.
use super::*;
use crate::graph::Dag;
use crate::schema::*;
use crate::slices::{bounded, Notes};
use serde_json::{json, Value};
use std::collections::VecDeque;

type Row<'a> = (&'a Record, &'a Parallel);

fn alignment<'a>(rows: &[Row<'a>], dates: &Dates, note: &mut serde_json::Map<String, Value>) {
    let mut pages = BTreeMap::<&'a str, Vec<(i64, &'a str, bool)>>::new();
    let mut unmatched = BTreeSet::new();
    let mut unplaced = BTreeSet::new();
    let mut unknown = false;
    for (r, row) in rows {
        let Some(map) = row.sides.by_side() else {
            continue;
        };
        let paired = map.len() > 1;
        for (side, piece) in map {
            if !paired {
                unmatched.insert(piece.as_str());
            }
            if let Some(page) = dates.get(piece.as_str()).and_then(|at| at.page) {
                pages
                    .entry(side.as_str())
                    .or_default()
                    .push((page, r.id.as_str(), paired));
            } else {
                unplaced.insert(piece.as_str());
                unknown |= paired;
            }
        }
    }
    // Can one ordering respect the page order on every side, even with different gaps or ties?
    let mut order = Dag::default();
    let mut dated = Vec::<HashSet<&str>>::new();
    let mut page_order = BTreeMap::new();
    for (side, mut entries) in pages {
        entries.sort_unstable();
        page_order.insert(side, entries.iter().map(|e| e.1).collect::<Vec<_>>());
        entries.retain(|e| e.2);
        dated.push(entries.iter().map(|e| e.1).collect());
        let same_page: Vec<_> = entries.chunk_by(|a, b| a.0 == b.0).collect();
        unknown |= same_page.iter().any(|g| g.len() > 1);
        for pair in same_page.windows(2) {
            for &(_, earlier, _) in pair[0] {
                for &(_, later, _) in pair[1] {
                    order.add(earlier, later);
                }
            }
        }
    }
    let comparable = dated
        .iter()
        .enumerate()
        .any(|(i, a)| dated[..i].iter().any(|b| a.intersection(b).count() > 1));
    let matches = if order.consistent() {
        (comparable && !unknown).then_some(true)
    } else {
        Some(false)
    };
    note.insert("page_order".into(), json!(page_order));
    note.insert("order_matches".into(), json!(matches));
    note.insert("unmatched".into(), json!(unmatched));
    note.insert("unplaced".into(), json!(unplaced));
}

pub(crate) fn read(
    snap: &Snapshot,
    dates: &Dates,
    target: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let root = snap.get(target).ok_or_else(|| {
        ProjectionError::Invalid(format!(
            "slice 'parallels' needs a record in this view, not {target}"
        ))
    })?;
    let mut children = HashMap::<&str, Vec<Row>>::new();
    for (r, p) in snap.parallels() {
        if let Some(parent) = p.parent.as_deref() {
            children.entry(parent).or_default().push((r, p));
        }
    }
    let hit = |(r, p): &Row| {
        r.id == target
            || p.sides.pieces().any(|id| id == target)
            || p.through.iter().any(|id| id == target)
            || p.measure.as_deref() == Some(target)
    };
    let mut direct = BTreeSet::new();
    let mut parents = BTreeSet::new();
    for row @ (r, p) in snap.parallels() {
        if hit(&row) {
            if let Some(parent) = p.parent.as_deref() {
                parents.insert(parent);
            }
            if p.parent.is_none() || children.contains_key(r.id.as_str()) {
                direct.insert(r.id.as_str());
            }
        }
    }
    let mut queue: VecDeque<&str> = direct.into_iter().chain(parents).collect();
    let mut visited = HashSet::new();
    let mut speech = HashMap::<&str, Vec<&Record>>::new();
    for (r, s) in snap.sayings() {
        if s.how != Some(SayingHow::Hides)
            && matches!(snap.get(&s.speaker).map(|r| &r.body), Some(Body::Char(_)))
        {
            if let Some(id) = s.target.as_deref() {
                speech.entry(id).or_default().push(r);
            }
        }
    }
    let mut notes = Notes::new();
    let mut found = vec![root];
    let mut context = Vec::new();
    while let Some(group) = queue.pop_front() {
        if !visited.insert(group) {
            continue;
        }
        let Some(header) = snap.get(group) else {
            continue;
        };
        let Body::Parallel(parent) = &header.body else {
            continue;
        };
        let parent_sides = parent.sides.distinct_pieces();
        let mut pieces = children.get(group).cloned().unwrap_or_default();
        if !pieces.is_empty() {
            alignment(&pieces, dates, notes.entry(group.into()).or_default());
        }
        pieces.sort_by_key(|row| !hit(row));
        for (i, (r, p)) in std::iter::once((header, parent)).chain(pieces).enumerate() {
            found.push(r);
            let note = notes.entry(r.id.clone()).or_default();
            if i > 0 {
                if let Some(map) = p.sides.by_side() {
                    let gaps: Vec<_> = parent_sides
                        .iter()
                        .copied()
                        .filter(|&side| !map.contains_key(side))
                        .collect();
                    if !gaps.is_empty() {
                        note.insert("missing_on".into(), json!(gaps));
                    }
                }
                if children.contains_key(r.id.as_str()) {
                    queue.push_back(r.id.as_str());
                }
            }
            let spoken = speech
                .get(r.id.as_str())
                .map(Vec::as_slice)
                .unwrap_or_default();
            note.insert(
                "spoken".into(),
                json!(spoken.iter().map(|r| &r.id).collect::<Vec<_>>()),
            );
            if p.unspoken {
                note.insert("said_anyway".into(), json!(!spoken.is_empty()));
            }
            context.extend_from_slice(spoken);
            context.extend(
                p.sides
                    .pieces()
                    .chain(p.refs().map(|(_, id)| id))
                    .filter_map(|id| snap.get(id)),
            );
        }
    }
    Ok(bounded(limit, found.into_iter().chain(context)).with_notes(notes))
}

impl Snapshot {
    /// What each touched record answers across a parallel, unless that was touched or is gone.
    pub fn counterparts<'a>(
        &'a self,
        touched: &BTreeSet<&str>,
        after: &Snapshot,
    ) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
        let mut out = BTreeMap::<_, BTreeSet<_>>::new();
        for (_, p) in self.parallels() {
            let (edited, rest): (Vec<_>, Vec<_>) =
                p.sides.pieces().partition(|id| touched.contains(id));
            for id in edited {
                for &other in rest.iter().filter(|id| after.get(id).is_some()) {
                    out.entry(id).or_default().insert(other);
                }
            }
        }
        out
    }
}
