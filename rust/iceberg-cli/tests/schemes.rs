mod common;
use common::Dir;
use serde_json::json;
use std::fmt::Write;
use std::time::Instant;

const STORY: &str = r#"
:: s [Scheme committed] {"name":"The bell","clock":"story","roles":["keeper"],"steps":[{"name":"cast"},{"name":"ring twice","by":"keeper"},{"name":"bury","optional":true}]}
:: a [Char committed] {"name":"The apprentice"}
:: b [Char committed] {"name":"The widow"}
:: t [Part committed] {"summary":"Market day","from_page":1}
:: first [Event committed] {"summary":"Making the bell","t_page":3,"t_story":1}
:: second [Event committed] {"summary":"The first peal","actors":["a"],"t_page":1,"t_story":2}
:: third [Event committed] {"summary":"The second peal","actors":["a"],"t_page":2,"t_story":3}
plays(a,s,keeper) ^old [committed] {"valid_until_story":3}
plays(b,s,keeper) ^new [committed] {"valid_from_story":3}
plays(first,s,cast) ^cast [committed] {}
plays(second,s,"ring twice") ^peal [committed] {}
plays(third,s,"ring twice") ^again [committed] {}
"#;

#[test]
fn a_role_changes_hands_in_the_middle_of_the_story() {
    let dir = Dir::new(&[("iceberg.toml", ""), ("bell.ikb", STORY)]);
    dir.ikb(&["fmt"]).exits(0);
    dir.ikb(&["check"]).exits(0);
    let result = dir
        .ikb(&["slice", "scheme", "s", "--json", "--limit", "1"])
        .exits(0)
        .json();
    assert_eq!(result["order"], json!(["s"]));
    let line = &result["notes"]["s"]["storylines"][0];
    assert_eq!(line["out_of_place"], json!([]));
    assert_eq!(line["optional_missing"], json!(["bury"]));
    let plays = &line["steps"][1]["plays"];
    assert!(plays[0].get("instead").is_none());
    assert_eq!(plays[1]["instead"], json!(["a"]));
    dir.ikb(&["slice", "scheme", "s"])
        .exits(0)
        .has("a instead of keeper")
        .has("Absent, optional — bury");
    dir.ikb(&["render"])
        .exits(0)
        .has("## Steps and roles\n\n- ");
    dir.ikb(&["slice", "scheme", "s", "--page", "1"]).exits(1);
    dir.ikb(&["slice", "scheme", "s", "--story", "1"]).exits(1);
    let shape = dir.ikb(&["slice", "shape", "--json"]).exits(0).json();
    assert_eq!(shape["notes"]["t"]["steps"][2]["before"], 1);
    let without = |id| dir.ikb(&["slice", "without", id, "--json"]).exits(0).json();
    assert_eq!(without("s")["totals"]["assertions"], 5);
    assert_eq!(without("a")["totals"]["assertions"], 1);
    assert_eq!(
        without("first")["notes"]["first"]["lost_steps"][0]["name"],
        "cast"
    );
    assert!(without("third")["notes"]["third"].is_null());
    assert_eq!(
        without("t")["notes"]["t"]["lost_steps"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn part_spans_order_and_count_against_contained_events() {
    let kb = r#"
:: s [Scheme committed] {"name":"Arc","steps":[{"name":"setup"},{"name":"clash"},{"name":"resolve"}]}
:: ch1 [Part committed] {"summary":"Opening","from_page":1}
:: ch2 [Part committed] {"summary":"Climax","from_page":10}
:: ch3 [Part committed] {"summary":"Aftermath","from_page":20}
:: e:fight [Event committed] {"summary":"The duel","t_page":15}
:: e:after [Event committed] {"summary":"The cleanup","t_page":25}
plays(ch1, s, setup) ^p1 [committed] {}
plays(e:fight, s, clash) ^p2 [committed] {}
plays(ch2, s, resolve) ^p3 [committed] {}
plays(e:fight, s, resolve) ^p4 [committed] {}
plays(e:after, s, resolve) ^p5 [committed] {}
"#;
    let dir = Dir::new(&[("iceberg.toml", ""), ("arc.ikb", kb)]);
    dir.ikb(&["check"]).exits(0);
    // ch2 spans pages 10..20 and holds e:fight at page 15, so resolve on ch2 is not ahead of clash.
    let scheme = dir.ikb(&["slice", "scheme", "s", "--json"]).exits(0).json();
    let line = &scheme["notes"]["s"]["storylines"][0];
    assert_eq!(line["out_of_place"], json!([]));
    assert_eq!(line["ambiguous"], false);
    // Neither ch2 (10..20) nor e:fight (15) finished before the other; both finished before e:after (25).
    let shape = dir.ikb(&["slice", "shape", "--json"]).exits(0).json();
    let steps = |part: &str| shape["notes"][part]["steps"].as_array().unwrap().clone();
    let before_of = |part: &str, name: &str, event: Option<&str>| {
        steps(part)
            .into_iter()
            .find(|s| s["name"] == name && s.get("event").and_then(|v| v.as_str()) == event)
            .unwrap()["before"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(before_of("ch2", "resolve", None), 0);
    assert_eq!(before_of("ch2", "resolve", Some("e:fight")), 0);
    assert_eq!(before_of("ch3", "resolve", Some("e:after")), 2);

    // An event outside and after ch2 playing an earlier step IS out of place.
    let inverted = r#"
:: s [Scheme committed] {"name":"Arc","steps":[{"name":"setup"},{"name":"resolve"}]}
:: ch1 [Part committed] {"summary":"First","from_page":1}
:: ch2 [Part committed] {"summary":"Second","from_page":10}
:: e:late [Event committed] {"summary":"Late setup","t_page":15}
plays(ch1, s, resolve) ^p1 [committed] {}
plays(e:late, s, setup) ^p2 [committed] {}
"#;
    let dir2 = Dir::new(&[("iceberg.toml", ""), ("inv.ikb", inverted)]);
    dir2.ikb(&["check"]).exits(0);
    let inv = dir2
        .ikb(&["slice", "scheme", "s", "--json"])
        .exits(0)
        .json();
    assert_eq!(
        inv["notes"]["s"]["storylines"][0]["out_of_place"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(inv["notes"]["s"]["storylines"][0]["ambiguous"], true);
}

#[test]
fn instead_respects_missing_clocks_group_members_and_non_actor_roles() {
    let kb = r#"
:: s [Scheme committed] {"name":"Raid","roles":["guard","foe","aid","silent"],"steps":[{"name":"watch","by":"guard"},{"name":"strike","by":"foe"},{"name":"help","by":"aid"},{"name":"scheme","by":"silent"}]}
:: c:a [Char committed] {"name":"Ann"}
:: c:b [Char committed] {"name":"Bob"}
:: c:c [Char committed] {"name":"Cat"}
:: c:boss [Char committed] {"name":"Boss"}
:: g:gang [Group committed] {"name":"Gang","leader_id":"c:boss"}
:: g:empty [Group committed] {"name":"Unnamed council"}
:: o:ring [Object committed] {"name":"Ring"}
c:a -member_of-> g:gang ^mem [committed] {"valid_until_story":5}
plays(c:a, s, guard) ^g1 [committed] {"valid_until_story":3}
plays(c:b, s, guard) ^g2 [committed] {"valid_from_page":1}
plays(g:gang, s, foe) ^f1 [committed] {}
plays(o:ring, s, aid) ^a1 [committed] {}
plays(g:empty, s, silent) ^q1 [committed] {}

:: e:missing_story [Event committed] {"summary":"Ann stands watch without story time","actors":["c:a"],"t_page":2}
:: e:outsider [Event committed] {"summary":"Cat stands watch while Bob holds guard","actors":["c:c"],"t_page":2}
:: e:member [Event committed] {"summary":"Ann strikes while in the gang","actors":["c:a"],"t_page":3,"t_story":4}
:: e:leader [Event committed] {"summary":"Boss strikes for the gang","actors":["c:boss"],"t_page":4,"t_story":4}
:: e:ex_member [Event committed] {"summary":"Ann strikes after leaving the gang","actors":["c:a"],"t_page":5,"t_story":5}
:: e:non_member [Event committed] {"summary":"Cat strikes while gang is foe","actors":["c:c"],"t_page":6,"t_story":5,"participants":["c:boss"]}
:: e:ring_help [Event committed] {"summary":"Ann uses the ring","actors":["c:a"],"t_page":7,"t_story":6}
:: e:council [Event committed] {"summary":"Ann acts while memberless group is silent","actors":["c:a"],"t_page":8,"t_story":7}
plays(e:missing_story, s, watch) ^w1 [committed] {}
plays(e:outsider, s, watch) ^w2 [committed] {}
plays(e:member, s, strike) ^st1 [committed] {}
plays(e:leader, s, strike) ^st2 [committed] {}
plays(e:ex_member, s, strike) ^st3 [committed] {}
plays(e:non_member, s, strike) ^st4 [committed] {"reversed":true}
plays(e:ring_help, s, help) ^h1 [committed] {}
plays(e:council, s, scheme) ^sc1 [committed] {}
"#;
    let dir = Dir::new(&[("iceberg.toml", ""), ("raid.ikb", kb)]);
    dir.ikb(&["check"]).exits(0);
    let result = dir.ikb(&["slice", "scheme", "s", "--json"]).exits(0).json();
    let steps = result["notes"]["s"]["storylines"][0]["steps"]
        .as_array()
        .unwrap();
    let instead_of = |step_idx: usize, ev: &str| {
        steps[step_idx]["plays"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["what"] == ev)
            .unwrap()
            .get("instead")
            .cloned()
    };
    // Missing t_story cannot rule out c:a's valid_until_story: 3, even though c:b is active on page 2.
    assert_eq!(instead_of(0, "e:missing_story"), None);
    // c:c never held guard and c:b is proven active on page 2 -> flagged.
    assert_eq!(instead_of(0, "e:outsider"), Some(json!(["c:c"])));
    // Gang member and leader act for g:gang; ex-member and non-member (even with leader as participant / reversed) flag instead.
    assert_eq!(instead_of(1, "e:member"), None);
    assert_eq!(instead_of(1, "e:leader"), None);
    assert_eq!(instead_of(1, "e:ex_member"), Some(json!(["c:a"])));
    assert_eq!(instead_of(1, "e:non_member"), Some(json!(["c:c"])));
    // Object holder and memberless Group holder cannot appear in Event.actors -> leave instead unset.
    assert_eq!(instead_of(2, "e:ring_help"), None);
    assert_eq!(instead_of(3, "e:council"), None);
}

#[test]
fn only_declared_steps_and_roles_can_be_played() {
    let dir = Dir::new(&[("iceberg.toml", "")]);
    for line in [
        r#"plays(a,s,cast) ^oops [committed] {}"#,
        r#"plays(a,s,keeper) ^oops [committed] {"in":"b"}"#,
        r#"plays(a,s,keeper) ^oops [committed] {"reversed":true}"#,
        r#"plays(s,s,cast) ^oops [committed] {}"#,
        r#"plays(first,t,cast) ^oops [committed] {}"#,
        r#":: bad [Scheme committed] {"name":"Sale","steps":[{"name":"buy","by":"seller"}]}"#,
        r#":: bad [Scheme committed] {"name":"Sale","steps":[{"name":"buy"},{"name":"buy"}]}"#,
        r#":: bad [Part committed] {"summary":"Old","function":"chase"}"#,
    ] {
        dir.write("bad.ikb", &format!("{STORY}{line}\n"));
        dir.ikb(&["check"]).exits(2);
    }
    // Wrong kind on Play.what must report REF_WRONG_KIND without a spurious REF_MISSING on name.
    dir.write(
        "bad.ikb",
        &format!("{STORY}plays(s,s,cast) ^oops [committed] {{}}\n"),
    );
    let report = dir.ikb(&["check", "--json"]).exits(2).json();
    let codes: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, vec!["ref-wrong-kind"]);
}

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_records() {
    let mut story = String::from(
        r#":: s [Scheme committed] {"name":"Watch","roles":["guard"],"steps":[{"name":"arrive"},{"name":"leave","by":"guard"}]}
:: c [Char committed] {"name":"Kim"}
plays(c,s,guard) ^guard [committed] {}
:: p [Part committed] {"summary":"The watch","from_page":0}
"#,
    );
    for i in 0..24998 {
        let act = if i % 2 == 0 { "arrive" } else { "leave" };
        writeln!(
            story,
            r#":: e{i} [Event committed] {{"summary":"{act}","actors":["c"],"t_page":{i}}}
plays(e{i},s,{act}) ^p{i} [committed] {{}}"#
        )
        .unwrap();
    }
    assert_eq!(story.lines().count(), 50000);
    let dir = Dir::new(&[("iceberg.toml", ""), ("watch.ikb", &story)]);
    for args in [
        &["check"][..],
        &["slice", "scheme", "s", "--json"],
        &["slice", "shape", "--json"],
        &["slice", "without", "e1", "--json"],
    ] {
        let start = Instant::now();
        let answer = dir.ikb(args).exits(0);
        eprintln!(
            "{args:?} {:?} ({} bytes)",
            start.elapsed(),
            answer.stdout.len()
        );
        if args.contains(&"scheme") {
            let result = answer.json();
            let line = &result["notes"]["s"]["storylines"][0];
            assert_eq!(line["ambiguous"], false);
            assert_eq!(line["steps"][1]["plays"].as_array().unwrap().len(), 12499);
        }
    }
}
