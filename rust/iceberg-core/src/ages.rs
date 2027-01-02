//! Ages, from the ones a story states and the length of its year.
use crate::codes::{AGE_CLASH, AGE_UNCHECKED};
use crate::schema::*;
use crate::*;

/// Someone was born after the first story time and by the second. Each comes with the Event that says so.
type Birth<'a> = [(i128, &'a str); 2];

#[derive(Default)]
pub(crate) struct Ages<'a> {
    /// The rule that gives the year, and its length.
    year: Option<(&'a str, i128)>,
    births: BTreeMap<&'a str, Birth<'a>>,
}

impl<'a> Ages<'a> {
    pub(crate) fn of(records: impl IntoIterator<Item = &'a Record>) -> Self {
        Self::read(records, None)
    }

    pub(crate) fn check(records: impl IntoIterator<Item = &'a Record>, report: &mut Report) {
        Self::read(records, Some(report));
    }

    /// The earliest Event sets what the later ones are held to. A tale keeps its own clock, so it is left out.
    fn read(
        records: impl IntoIterator<Item = &'a Record>,
        mut report: Option<&mut Report>,
    ) -> Self {
        let (mut years, mut stated) = (Vec::new(), Vec::new());
        for r in records.into_iter().filter(|r| r.frame_id.is_none()) {
            match &r.body {
                Body::Constraint(Constraint {
                    year: Some(length), ..
                }) => years.push((r.id.as_str(), i128::from(length.get()))),
                Body::Event(e) if !e.ages.is_empty() => {
                    stated.push((e.t_story, r.id.as_str(), &e.ages));
                }
                _ => {}
            }
        }
        years.sort_unstable();
        stated.sort_unstable_by_key(|(at, id, _)| (*at, *id));
        let mut emit = |code, id, field, witnesses: &[&str], message: String, advice: String| {
            if let Some(report) = report.as_deref_mut() {
                report.emit(code, id, field, witnesses, message, advice);
            }
        };
        let mut ages = Self {
            year: years.first().copied(),
            ..Default::default()
        };
        if let [(first, _), (second, _), ..] = years[..] {
            emit(
                AGE_UNCHECKED,
                second,
                "year",
                &[first],
                "Two rules say how long a year is".into(),
                format!("Keep the year on {first} or {second}"),
            );
        }
        for (at, id, people) in stated {
            let (Some(at), Some((calendar, year))) = (at, ages.year) else {
                emit(
                    AGE_UNCHECKED,
                    id,
                    "ages",
                    &[],
                    "These ages can't be checked".into(),
                    format!("Give {id} a t_story, and one Constraint a year: how many steps of story time it lasts"),
                );
                continue;
            };
            for (who, &age) in people {
                let by = i128::from(at) - year * i128::from(age);
                let after = by - year;
                let [a, b] = *ages.births.entry(who).or_insert([(after, id), (by, id)]);
                if after < b.0 && a.0 < by {
                    let born = [
                        if after > a.0 { (after, id) } else { a },
                        if by < b.0 { (by, id) } else { b },
                    ];
                    ages.births.insert(who, born);
                    continue;
                }
                let now = ages.at(who, at).unwrap_or_else(|| "not born yet".into());
                let mut others = vec![a.1, b.1];
                others.dedup();
                emit(
                    AGE_CLASH,
                    id,
                    "ages",
                    &[&others[..], &[who, calendar]].concat(),
                    format!(
                        "{who} is {age} here, but by {} they are {now}",
                        others.join(" and ")
                    ),
                    format!(
                        "Correct the age or t_story on {id} or {}, then any prose that gives it",
                        others.join(" or ")
                    ),
                );
            }
        }
        ages
    }

    /// How old someone is, as `13`, or `13 or 14` when what is stated allows both.
    pub(crate) fn at(&self, who: &str, story: i64) -> Option<String> {
        let ([(after, _), (by, _)], (_, year)) = (self.births.get(who)?, self.year?);
        let story = i128::from(story);
        if story < *by {
            return None;
        }
        let youngest = (story - by) / year;
        let oldest = (story - after - 1) / year;
        Some(if youngest == oldest {
            youngest.to_string()
        } else {
            format!("{youngest} or {oldest}")
        })
    }
}

/// How old the character of a view is at its story cutoff, from what the view itself shows.
pub fn own_age(view: &Snapshot, key: &ProjectionKey) -> Option<String> {
    let story = key.as_of_story.filter(|_| key.inside.is_none())?;
    let who = dsl::nfc(key.pov_char_id.as_deref()?);
    Ages::of(view.records.values()).at(&who, story)
}
