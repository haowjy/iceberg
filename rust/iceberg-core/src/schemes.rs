//! An author's reading of the steps and roles in each storyline.
use super::*;
use crate::knowledge::applies;
use crate::parts::Layout;
use crate::schema::*;
use crate::slices::bounded;
use serde_json::{json, Value};
use std::cmp::Reverse;

fn dates(r: &Record, layout: &Layout) -> Option<(Option<i64>, Option<i64>)> {
    match &r.body {
        Body::Part(_) => Some((layout.stretches.get(r.id.as_str()).map(|s| s.0), None)),
        Body::Event(e) => Some((e.t_page, e.t_story)),
        _ => None,
    }
}

/// Count uses on earlier pages, separately for each step of each storyline.
pub(crate) fn earlier_steps<'a>(
    snap: &'a Snapshot,
    layout: &Layout<'a>,
) -> HashMap<&'a str, Vec<Value>> {
    let mut uses = BTreeMap::<_, Vec<_>>::new();
    for (_, p) in snap.plays() {
        let Some(r) = snap.get(&p.what) else { continue };
        let Some((Some(page), _)) = dates(r, layout) else {
            continue;
        };
        uses.entry((&p.scheme, &p.storyline, &p.name))
            .or_default()
            .push((page, r.id.as_str()));
    }
    let mut notes = HashMap::<_, Vec<_>>::new();
    for ((scheme, line, name), mut sites) in uses {
        sites.sort_unstable();
        sites.dedup();
        let mut before = 0;
        for group in sites.chunk_by(|a, b| a.0 == b.0) {
            for &(page, id) in group {
                let mut note = json!({"scheme":scheme,"name":name,"before":before});
                if line.is_some() {
                    note["in"] = json!(line);
                }
                let owner = if layout.parts.contains_key(id) {
                    id
                } else {
                    let Some(part) = layout.innermost_at(page) else {
                        continue;
                    };
                    note["event"] = json!(id);
                    part
                };
                notes.entry(owner).or_default().push(note);
            }
            before += group.len();
        }
    }
    notes
}

/// Length of the longest strictly increasing subsequence ending at each entry.
fn lengths<T: Ord>(indices: impl Iterator<Item = T>) -> Vec<usize> {
    let mut tails = Vec::new();
    indices
        .map(|i| {
            let at = tails.partition_point(|t| *t < i);
            if at == tails.len() {
                tails.push(i)
            } else {
                tails[at] = i
            }
            at + 1
        })
        .collect()
}

/// In time order (step order breaks ties), a strictly increasing sequence of step
/// indices uses each step at most once. An occurrence fits a longest sequence iff
/// its longest prefix and suffix meet at the optimum. A choice of *step* at any
/// rank means a different minimum set of omissions. Repeated dates alone don't.
fn order(indices: &[usize]) -> (BTreeSet<usize>, bool) {
    let prefix = lengths(indices.iter());
    let suffix = lengths(indices.iter().rev().map(Reverse));
    let best = prefix.iter().copied().max().unwrap_or(0);
    let mut possible = HashSet::new();
    let mut next = usize::MAX;
    let mut rank = best;
    let mut out: BTreeSet<_> = indices.iter().copied().collect();
    for ((&i, n), m) in indices.iter().zip(prefix).rev().zip(suffix) {
        if n + m != best + 1 {
            continue;
        }
        possible.insert(i);
        if n == rank && i < next {
            next = i;
            rank -= 1;
            out.remove(&i);
        }
    }
    (out, possible.len() > best)
}

type Cast<'a> = BTreeMap<&'a str, BTreeMap<&'a str, Vec<&'a Record>>>;

fn active(r: &Record, e: &Event) -> bool {
    applies(r.valid_from_page, r.valid_until_page, e.t_page)
        && applies(r.valid_from_story, r.valid_until_story, e.t_story)
}

#[derive(Default)]
struct Line<'a> {
    cast: Cast<'a>,
    acts: HashMap<&'a str, Vec<(&'a Record, &'a Play)>>,
}

impl Line<'_> {
    fn cast(&self, scheme: &Scheme) -> Value {
        let mut multiple = BTreeMap::<_, Vec<_>>::new();
        let mut roles = BTreeMap::new();
        let mut vacant = Vec::new();
        for role in &scheme.roles {
            let Some(holders) = self.cast.get(role.as_str()) else {
                vacant.push(role);
                continue;
            };
            let mut players = Vec::new();
            for (&id, assignments) in holders {
                multiple.entry(id).or_default().push(role);
                for r in assignments {
                    let mut player = json!({"what":id});
                    for (key, date) in [
                        ("from_page", r.valid_from_page),
                        ("until_page", r.valid_until_page),
                        ("from_story", r.valid_from_story),
                        ("until_story", r.valid_until_story),
                    ] {
                        if let Some(t) = date {
                            player[key] = json!(t);
                        }
                    }
                    if matches!(&r.body, Body::Play(p) if p.implied) {
                        player["implied"] = json!(true);
                    }
                    players.push(player);
                }
            }
            roles.insert(role, players);
        }
        multiple.retain(|_, roles| roles.len() > 1);
        json!({"roles":roles,"vacant":vacant,"multiple_roles":multiple})
    }

    /// Missing casting or timing information can't establish a different actor.
    fn other_actor(&self, role: &str, e: &Event) -> bool {
        let Some(holders) = self.cast.get(role) else {
            return false;
        };
        !e.actors.is_empty()
            && !e.actors.iter().any(|actor| {
                holders
                    .get(actor.as_str())
                    .is_some_and(|rs| rs.iter().any(|r| active(r, e)))
            })
            && holders.values().flatten().any(|r| active(r, e))
    }

    fn describe(&self, scheme: &Scheme, layout: &Layout, line: Option<&str>) -> Value {
        let mut steps = Vec::new();
        let mut missing = Vec::new();
        let mut optional_missing = Vec::new();
        let mut repeated = Vec::new();
        let mut sequence = Vec::new();
        for (i, step) in scheme.steps.iter().enumerate() {
            let mut plays = Vec::new();
            for &(r, p) in self.acts.get(step.name.as_str()).into_iter().flatten() {
                let Some((page, story)) = dates(r, layout) else {
                    continue;
                };
                let at = match scheme.clock {
                    Clock::Page => page,
                    Clock::Story => story,
                    Clock::None => None,
                };
                if let Some(at) = at {
                    sequence.push((at, i));
                }
                let mut site = json!({"what":p.what});
                if let Some(t) = page {
                    site["page"] = json!(t);
                }
                if let Some(t) = story {
                    site["story"] = json!(t);
                }
                if p.implied {
                    site["implied"] = json!(true);
                }
                if p.reversed {
                    site["reversed"] = json!(true);
                }
                if let (Body::Event(e), Some(role)) = (&r.body, &step.by) {
                    if self.other_actor(role, e) {
                        site["instead"] = json!(e.actors);
                    }
                }
                plays.push(((at.is_none(), at, page, story, &p.what), site));
            }
            if plays.is_empty() {
                if step.optional {
                    optional_missing.push(&step.name)
                } else {
                    missing.push(&step.name)
                }
            } else if plays.len() > 1 {
                repeated.push(&step.name);
            }
            plays.sort_by_key(|x| x.0);
            let mut row = json!({"name":step.name});
            row["plays"] = Value::Array(plays.into_iter().map(|x| x.1).collect());
            if let Some(by) = &step.by {
                row["by"] = json!(by);
            }
            steps.push(row);
        }
        sequence.sort_unstable();
        let (out, ambiguous) = order(&sequence.into_iter().map(|(_, i)| i).collect::<Vec<_>>());
        let out: Vec<_> = out.into_iter().map(|i| &scheme.steps[i].name).collect();
        let mut reading = self.cast(scheme);
        reading["in"] = json!(line);
        reading["steps"] = Value::Array(steps);
        reading["missing"] = json!(missing);
        reading["optional_missing"] = json!(optional_missing);
        reading["repeated"] = json!(repeated);
        reading["out_of_place"] = json!(out);
        reading["ambiguous"] = json!(ambiguous);
        reading
    }
}

pub(crate) fn scheme_slice(
    snap: &Snapshot,
    id: &str,
    limit: usize,
) -> Result<SliceResult, ProjectionError> {
    let Some(
        r @ Record {
            body: Body::Scheme(s),
            ..
        },
    ) = snap.get(id)
    else {
        return Err(ProjectionError::Invalid(format!(
            "slice 'scheme' needs a Scheme in this view, not {id}"
        )));
    };
    let layout = Layout::new(snap.parts().map(|(r, p)| (r.id.as_str(), p)));
    let mut lines = BTreeMap::<_, Line>::new();
    for (record, p) in snap.plays().filter(|(_, p)| p.scheme == id) {
        let Some(player) = snap.get(&p.what) else {
            continue;
        };
        let line = lines.entry(p.storyline.as_deref()).or_default();
        if matches!(player.body, Body::Event(_) | Body::Part(_)) {
            line.acts.entry(&p.name).or_default().push((player, p));
        } else {
            line.cast
                .entry(&p.name)
                .or_default()
                .entry(&p.what)
                .or_default()
                .push(record);
        }
    }
    if lines.is_empty() {
        lines.entry(None).or_default();
    }
    let readings: Vec<_> = lines
        .into_iter()
        .map(|(name, l)| l.describe(s, &layout, name))
        .collect();
    let mut result = bounded(limit, [r]);
    let note = result.notes.entry(id.into()).or_default();
    note.insert("name".into(), json!(s.name));
    note.insert("clock".into(), json!(s.clock));
    note.insert("storylines".into(), Value::Array(readings));
    Ok(result)
}

#[test]
fn omissions_match_an_exhaustive_search_including_ties() {
    // Every string of six acts drawn from four steps. Enumerate all subsets of
    // the four steps and check whether the string contains each in order.
    for mut code in 0..4usize.pow(6) {
        let acts: Vec<_> = (0..6)
            .map(|_| {
                let i = code % 4;
                code /= 4;
                i
            })
            .collect();
        let mut choices = Vec::new();
        for bits in 0..16 {
            let mut tail = acts.iter();
            let wanted: Vec<_> = (0..4).filter(|i| bits & (1 << i) != 0).collect();
            if wanted.iter().all(|i| tail.any(|j| j == i)) {
                choices.push(wanted);
            }
        }
        let best = choices.iter().map(Vec::len).max().unwrap();
        choices.retain(|v| v.len() == best);
        let (out, tied) = order(&acts);
        let kept: Vec<_> = (0..4)
            .filter(|i| acts.contains(i) && !out.contains(i))
            .collect();
        assert!(choices.contains(&kept), "{acts:?}");
        assert_eq!(tied, choices.len() > 1, "{acts:?}");
    }
}
