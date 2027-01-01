//! Compare the bounded answers with full transitive closure and repeated rescans.
use iceberg_core::*;
use proptest::prelude::*;
use serde_json::json;
use std::collections::BTreeSet;
use std::fmt::Write;

const N: usize = 6;

proptest! {
    #[test]
    fn small_stories(
        links in prop::collection::vec((0..N, 0..N, any::<bool>(), prop::option::of(0..N)), 0..24),
        roots in prop::collection::vec(prop::collection::vec(0..N, 1..4), 1..7),
        removed in prop::collection::btree_set(0..N, 1..N),
        cast in any::<[bool; N]>(),
    ) {
        let mut story = String::from(":: part [Part committed] {\"summary\":\"Cut\",\"from_page\":1}\n");
        story.push_str(":: c [Char committed] {\"name\":\"C\",\"valid_from_page\":1}\n");
        let mut reasons = vec![Vec::new(); N];
        let mut ends = vec![BTreeSet::new(); N];
        for (i, present) in cast.iter().enumerate() {
            let page = usize::from(removed.contains(&i));
            let actors = if *present { r#"["c"]"# } else { "[]" };
            writeln!(story, r#":: e{i} [Event committed] {{"summary":"E","t_page":{page},"actors":{actors}}}"#).unwrap();
        }
        for (i, &(a, b, end, other)) in links.iter().enumerate() {
            let other = other.filter(|&c| !end && c != b);
            let rel = if end {
                ends[a].insert(b);
                ends[b].insert(a);
                "foreshadows"
            } else {
                reasons[a].push((b, other));
                "depends_on"
            };
            let dst = match other {
                Some(c) => format!("e{b} + e{c}"),
                None => format!("e{b}"),
            };
            writeln!(story, "e{a} -{rel}-> {dst} ^l{i} [committed] {{}}").unwrap();
        }
        for (i, sites) in roots.iter().enumerate() {
            let on: Vec<_> = sites.iter().map(|s| format!("e{s}")).collect();
            writeln!(story, r#":: p{i} [Problem committed] {{"text":"P","on":{}}}"#, json!(on)).unwrap();
        }
        let parsed = parse_dsl_files(&[("story.ikb".into(), story)]);
        assert!(parsed.errors.is_empty());
        let run = |slice, id| run_slice(&parsed.maps, slice, id, &Default::default()).unwrap();
        let costs = run(Slice::Without, Some("part"));
        let mut gone = removed.clone();
        loop {
            let old = gone.len();
            for i in 0..N {
                if (!reasons[i].is_empty() && reasons[i].iter().all(|(b,c)| gone.contains(b) || c.is_some_and(|c| gone.contains(&c))))
                    || (ends[i].len() > 1 && ends[i].is_subset(&gone)) {
                    gone.insert(i);
                }
            }
            if old == gone.len() { break; }
        }
        for i in 0..N {
            let status = if removed.contains(&i) { None }
                else if gone.contains(&i) { Some("falls") }
                else if reasons[i].iter().any(|(b,c)| gone.contains(b) || c.is_some_and(|c| gone.contains(&c))) { Some("shaken") }
                else if cast[i] || !ends[i].is_disjoint(&gone) { Some("left_hanging") }
                else { None };
            let actual = costs.notes.get(&format!("e{i}")).and_then(|n| n["status"].as_str());
            prop_assert_eq!(actual, status);
        }
        prop_assert_eq!(costs.totals["assertions"], links.iter()
            .filter(|(a,b,end,c)| gone.contains(a) || gone.contains(b) || (!end && c.is_some_and(|c| c != *b && gone.contains(&c)))).count());

        // Reachability includes zero steps. Compare sets explicitly, collapsing
        // mutually reachable records only when checking the representative.
        let mut reach = [[false; N]; N];
        for i in 0..N {
            reach[i][i] = true;
            for &j in &ends[i] { reach[i][j] = true; }
            for &(b,c) in &reasons[i] {
                reach[i][b] = true;
                if let Some(c) = c { reach[i][c] = true; }
            }
        }
        for k in 0..N {
            for i in 0..N {
                for j in 0..N {
                    reach[i][j] |= reach[i][k] && reach[k][j];
                }
            }
        }
        let hits: Vec<Vec<_>> = (0..N).map(|i| roots.iter().enumerate()
            .filter(|(_, sites)| sites.iter().any(|&s| reach[s][i]))
            .map(|(j, _)| format!("p{j}")).collect()).collect();
        let report = run(Slice::Problems, None);
        for i in 0..N {
            let nearest = !hits[i].is_empty() && !(0..N).any(|j|
                reach[j][i] && !reach[i][j] && hits[j] == hits[i]);
            let rows: Vec<_> = (0..N).filter(|&j| reach[i][j] && reach[j][i])
                .filter_map(|j| report.notes.get(&format!("e{j}"))).collect();
            prop_assert_eq!(rows.len(), usize::from(nearest));
            if nearest { prop_assert_eq!(&rows[0]["explains"], &json!(hits[i])); }
        }
    }
}
