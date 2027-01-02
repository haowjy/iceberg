//! Ages, from the ones a story states and the length of its year.
use crate::codes::{AGE_CLASH, AGE_UNCHECKED};
use crate::schema::*;
use crate::*;

/// Someone was born after the first story time and by the second. Each comes with the Event that says so.
type Birth<'a> = [(i64, &'a str); 2];

#[derive(Default)]
pub(crate) struct Ages<'a> {
    year: i64,
    births: BTreeMap<&'a str, Birth<'a>>,
}

impl<'a> Ages<'a> {
    pub(crate) fn of(records: impl IntoIterator<Item = &'a Record>) -> Self {
        Self::read(records, None)
    }

    pub(crate) fn check(records: impl IntoIterator<Item = &'a Record>, report: &mut Report) {
        Self::read(records, Some(report));
    }

    /// The earliest Event sets what the later ones are held to. A tale keeps its own clock, so its ages are left out.
    fn read(
        records: impl IntoIterator<Item = &'a Record>,
        mut report: Option<&mut Report>,
    ) -> Self {
        let (mut year, mut stated) = (None, Vec::new());
        for r in records {
            match &r.body {
                Body::Constraint(c) => {
                    if let Some(length) = c.year {
                        year = year.max(Some((r.id.as_str(), i64::from(length.get()))));
                    }
                }
                Body::Event(e) if r.frame_id.is_none() && !e.ages.is_empty() => {
                    stated.push((e.t_story, r.id.as_str(), &e.ages));
                }
                _ => {}
            }
        }
        stated.sort_unstable_by_key(|(at, id, _)| (*at, *id));
        let mut ages = Self {
            year: year.map_or(0, |(_, length)| length),
            ..Default::default()
        };
        for (at, id, people) in stated {
            let (Some(at), true) = (at, ages.year > 0) else {
                if let Some(report) = report.as_deref_mut() {
                    report.emit(
                        AGE_UNCHECKED,
                        id,
                        "ages",
                        &[],
                        "These ages can't be checked",
                        format!("Give {id} a t_story, and one Constraint a year: how many steps of story time it lasts"),
                    );
                }
                continue;
            };
            for (who, &age) in people {
                let by = at.saturating_sub(ages.year.saturating_mul(age.into()));
                let after = by.saturating_sub(ages.year);
                let known = ages.births.get(who.as_str()).copied();
                let [a, b] = known.unwrap_or([(after, id), (by, id)]);
                let born = [a.max((after, id)), if by < b.0 { (by, id) } else { b }];
                if born[0].0 < born[1].0 {
                    ages.births.insert(who, born);
                } else if let Some(report) = report.as_deref_mut() {
                    let other = if after >= b.0 { b.1 } else { a.1 };
                    let now = ages.at(who, at).unwrap_or_else(|| "not born yet".into());
                    report.emit(
                        AGE_CLASH,
                        id,
                        "ages",
                        &[other, who],
                        format!("{who} is {age} here, but {other} makes them {now}"),
                        format!("Correct the age or t_story on {id} or {other}, then any prose that gives it"),
                    );
                }
            }
        }
        ages
    }

    /// How old someone is, as `13`, or `13 or 14` when what is stated allows both.
    pub(crate) fn at(&self, who: &str, story: i64) -> Option<String> {
        let [(after, _), (by, _)] = self.births.get(who)?;
        if story < *by {
            return None;
        }
        let youngest = story.saturating_sub(*by) / self.year;
        let oldest = (story.saturating_sub(*after) - 1) / self.year;
        Some(if youngest == oldest {
            youngest.to_string()
        } else {
            format!("{youngest} or {oldest}")
        })
    }
}

/// How old the character of a view is at its story cutoff, from what the view itself shows.
pub fn own_age(view: &Snapshot, key: &ProjectionKey) -> Option<String> {
    if key.inside.is_some() {
        return None;
    }
    let who = dsl::nfc(key.pov_char_id.as_deref()?);
    Ages::of(view.records.values()).at(&who, key.as_of_story?)
}
