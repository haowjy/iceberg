//! An author's reading of the steps and roles in each storyline.
use super::*;
use crate::knowledge::applies;
use crate::parts::Layout;
use crate::schema::*;
use crate::slices::bounded;
use serde_json::{json, Value};

type Span = (i64, i64);

fn dates(r: &Record, layout: &Layout) -> Option<(Option<Span>, Option<Span>)> {
    match &r.body {
        Body::Part(_) => Some((
            layout
                .stretches
                .get(r.id.as_str())
                .map(|&(from, until)| (from, until.map_or(i64::MAX, |u| u.saturating_sub(1)))),
            None,
        )),
        Body::Event(e) => Some((e.t_page.map(|p| (p, p)), e.t_story.map(|s| (s, s)))),
        _ => None,
    }
}

/// Count uses on strictly earlier pages, separately for each step of each storyline.
pub(crate) fn earlier_steps<'a>(
    snap: &'a Snapshot,
    layout: &Layout<'a>,
) -> HashMap<&'a str, Vec<Value>> {
    let mut uses = BTreeMap::<_, Vec<_>>::new();
    for (_, p) in snap.plays() {
        let Some(r) = snap.get(&p.what) else { continue };
        let Some((Some((start, end)), _)) = dates(r, layout) else {
            continue;
        };
        uses.entry((&p.scheme, &p.storyline, &p.name))
            .or_default()
            .push((start, end, r.id.as_str()));
    }
    let mut notes = HashMap::<_, Vec<_>>::new();
    for ((scheme, line, name), mut sites) in uses {
        sites.sort_unstable();
        sites.dedup();
        let mut ends: Vec<i64> = sites.iter().map(|&(_, end, _)| end).collect();
        ends.sort_unstable();
        for (start, _, id) in sites {
            let before = ends.partition_point(|&end| end < start);
            let mut note = json!({"scheme":scheme,"name":name,"before":before});
            if line.is_some() {
                note["in"] = json!(line);
            }
            let owner = if layout.parts.contains_key(id) {
                id
            } else {
                let Some(part) = layout.innermost_at(start) else {
                    continue;
                };
                note["event"] = json!(id);
                part
            };
            notes.entry(owner).or_default().push(note);
        }
    }
    notes
}

fn merge_spans(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable();
    let mut merged: Vec<Span> = Vec::new();
    for (a, b) in spans {
        if let Some(last) = merged.last_mut() {
            if a <= last.1 {
                last.1 = last.1.max(b);
                continue;
            }
        }
        merged.push((a, b));
    }
    merged
}

fn earliest(spans: &[Span], after: i64) -> Option<i64> {
    let at = spans.partition_point(|&(_, b)| b < after);
    spans.get(at).map(|&(a, _)| a.max(after))
}

fn latest(spans: &[Span], before: i64) -> Option<i64> {
    let at = spans
        .partition_point(|&(a, _)| a <= before)
        .checked_sub(1)?;
    Some(spans[at].1.min(before))
}

/// Choose at most one point inside one dated span per step so as many steps as possible
/// appear in non-decreasing time order. A choice of *step* among optimal chains makes the
/// omission set ambiguous; repeated dates alone don't.
fn order(step_spans: Vec<Vec<Span>>) -> (BTreeSet<usize>, bool) {
    let u: Vec<Vec<Span>> = step_spans.into_iter().map(merge_spans).collect();
    let n = u.len();
    let mut pref = vec![Vec::new(); n + 1];
    pref[0] = vec![i64::MIN];
    for i in 0..n {
        let mut next = pref[i].clone();
        for (k, &after) in pref[i].iter().enumerate() {
            if let Some(t) = earliest(&u[i], after) {
                if k + 1 == next.len() {
                    next.push(t);
                } else {
                    next[k + 1] = next[k + 1].min(t);
                }
            }
        }
        pref[i + 1] = next;
    }
    let mut suff = vec![Vec::new(); n + 1];
    suff[n] = vec![i64::MAX];
    for i in (0..n).rev() {
        let mut prev = suff[i + 1].clone();
        for (k, &before) in suff[i + 1].iter().enumerate() {
            if let Some(t) = latest(&u[i], before) {
                if k + 1 == prev.len() {
                    prev.push(t);
                } else {
                    prev[k + 1] = prev[k + 1].max(t);
                }
            }
        }
        suff[i] = prev;
    }
    let best = pref[n].len() - 1;
    let mut possible = 0;
    for i in 0..n {
        let fits = (0..pref[i].len().min(best)).any(|k| {
            let need = best - 1 - k;
            suff[i + 1]
                .get(need)
                .is_some_and(|&limit| earliest(&u[i], pref[i][k]).is_some_and(|t| t <= limit))
        });
        if fits {
            possible += 1;
        }
    }
    let mut out = BTreeSet::new();
    let mut cur = i64::MIN;
    let mut kept = 0;
    for i in 0..n {
        if u[i].is_empty() {
            continue;
        }
        let takes = kept < best
            && suff[i + 1].get(best - 1 - kept).is_some_and(|&limit| {
                earliest(&u[i], cur).is_some_and(|t| {
                    if t <= limit {
                        cur = t;
                        kept += 1;
                        true
                    } else {
                        false
                    }
                })
            });
        if !takes {
            out.insert(i);
        }
    }
    (out, possible > best)
}

type Cast<'a> = BTreeMap<&'a str, BTreeMap<&'a str, Vec<&'a Record>>>;
type Roster<'a> = HashMap<&'a str, Vec<(&'a str, Option<&'a Record>)>>;

fn fits(start: Option<i64>, end: Option<i64>, at: Option<i64>) -> bool {
    at.is_none_or(|t| start.is_none_or(|a| a <= t) && end.is_none_or(|b| t < b))
}

fn active(r: &Record, e: &Event) -> bool {
    applies(r.valid_from_page, r.valid_until_page, e.t_page)
        && applies(r.valid_from_story, r.valid_until_story, e.t_story)
}

fn possible(r: &Record, e: &Event) -> bool {
    fits(r.valid_from_page, r.valid_until_page, e.t_page)
        && fits(r.valid_from_story, r.valid_until_story, e.t_story)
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

    /// Missing casting, timing, or membership information can't establish a different actor.
    fn other_actor(&self, snap: &Snapshot, members: &Roster, role: &str, e: &Event) -> bool {
        let Some(holders) = self.cast.get(role) else {
            return false;
        };
        if e.actors.is_empty() {
            return false;
        }
        let mut proven = false;
        for (&id, rs) in holders {
            if !rs.iter().any(|r| possible(r, e)) {
                continue;
            }
            match snap.get(id).map(|r| &r.body) {
                Some(Body::Char(_)) => {
                    if e.actors.iter().any(|a| a == id) {
                        return false;
                    }
                    if rs.iter().any(|r| active(r, e)) {
                        proven = true;
                    }
                }
                Some(Body::Group(_)) => {
                    let Some(roster) = members.get(id) else {
                        return false;
                    };
                    if e.actors.iter().any(|a| {
                        roster
                            .iter()
                            .any(|&(m, edge)| m == a && edge.is_none_or(|r| possible(r, e)))
                    }) {
                        return false;
                    }
                    if rs.iter().any(|r| active(r, e)) {
                        proven = true;
                    }
                }
                _ => return false,
            }
        }
        proven
    }

    fn describe(
        &self,
        snap: &Snapshot,
        members: &Roster,
        scheme: &Scheme,
        layout: &Layout,
        line: Option<&str>,
    ) -> Value {
        let mut steps = Vec::new();
        let mut missing = Vec::new();
        let mut optional_missing = Vec::new();
        let mut repeated = Vec::new();
        let mut step_spans = vec![Vec::new(); scheme.steps.len()];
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
                if let Some(span) = at {
                    step_spans[i].push(span);
                }
                let mut site = json!({"what":p.what});
                if let Some((from, _)) = page {
                    site["page"] = json!(from);
                }
                if let Some((from, _)) = story {
                    site["story"] = json!(from);
                }
                if p.implied {
                    site["implied"] = json!(true);
                }
                if p.reversed {
                    site["reversed"] = json!(true);
                }
                if let (Body::Event(e), Some(role)) = (&r.body, &step.by) {
                    if self.other_actor(snap, members, role, e) {
                        site["instead"] = json!(e.actors);
                    }
                }
                plays.push((
                    (
                        at.is_none(),
                        at.map(|s| s.0),
                        page.map(|s| s.0),
                        story.map(|s| s.0),
                        &p.what,
                    ),
                    site,
                ));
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
        let (out, ambiguous) = order(step_spans);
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
    let mut has_group = false;
    for (record, p) in snap.plays().filter(|(_, p)| p.scheme == id) {
        let Some(player) = snap.get(&p.what) else {
            continue;
        };
        let line = lines.entry(p.storyline.as_deref()).or_default();
        if matches!(player.body, Body::Event(_) | Body::Part(_)) {
            line.acts.entry(&p.name).or_default().push((player, p));
        } else {
            if matches!(player.body, Body::Group(_)) {
                has_group = true;
            }
            line.cast
                .entry(&p.name)
                .or_default()
                .entry(&p.what)
                .or_default()
                .push(record);
        }
    }
    let mut members: Roster = HashMap::new();
    if has_group {
        for (r, e) in snap.edges().filter(|(_, e)| e.rel == Rel::MemberOf) {
            members
                .entry(e.dst.as_str())
                .or_default()
                .push((e.src.as_str(), Some(r)));
        }
        for r in snap.nodes() {
            if let Body::Group(g) = &r.body {
                if let Some(leader) = g.leader_id.as_deref() {
                    members
                        .entry(r.id.as_str())
                        .or_default()
                        .push((leader, None));
                }
            }
        }
    }
    if lines.is_empty() {
        lines.entry(None).or_default();
    }
    let readings: Vec<_> = lines
        .into_iter()
        .map(|(name, l)| l.describe(snap, &members, s, &layout, name))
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
    // Every string of six point acts drawn from four steps.
    for mut code in 0..4usize.pow(6) {
        let acts: Vec<_> = (0..6)
            .map(|_| {
                let i = code % 4;
                code /= 4;
                i
            })
            .collect();
        let mut step_spans = vec![Vec::new(); 4];
        for (t, &i) in acts.iter().enumerate() {
            step_spans[i].push((t as i64, t as i64));
        }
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
        let (out, tied) = order(step_spans);
        let kept: Vec<_> = (0..4)
            .filter(|i| acts.contains(i) && !out.contains(i))
            .collect();
        assert!(choices.contains(&kept), "{acts:?}");
        assert_eq!(tied, choices.len() > 1, "{acts:?}");
    }
    // Every combination of four steps, each absent or spanning a closed interval in 0..=3.
    let mut domains: Vec<Vec<Span>> = vec![vec![]];
    for a in 0..=3 {
        for b in a..=3 {
            domains.push(vec![(a, b)]);
        }
    }
    let m = domains.len();
    for mut code in 0..m.pow(4) {
        let spans: Vec<_> = (0..4)
            .map(|_| {
                let d = domains[code % m].clone();
                code /= m;
                d
            })
            .collect();
        let mut choices = Vec::new();
        for bits in 0..16 {
            let wanted: Vec<_> = (0..4).filter(|i| bits & (1 << i) != 0).collect();
            let mut cur = i64::MIN;
            let fits = wanted.iter().all(|&i| {
                let Some(&(a, b)) = spans[i].first() else {
                    return false;
                };
                if b < cur {
                    return false;
                }
                cur = cur.max(a);
                true
            });
            if fits {
                choices.push(wanted);
            }
        }
        let best = choices.iter().map(Vec::len).max().unwrap();
        choices.retain(|v| v.len() == best);
        let (out, tied) = order(spans.clone());
        let kept: Vec<_> = (0..4)
            .filter(|&i| !spans[i].is_empty() && !out.contains(&i))
            .collect();
        assert!(choices.contains(&kept), "{spans:?}");
        assert_eq!(tied, choices.len() > 1, "{spans:?}");
    }
}
