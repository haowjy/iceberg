mod common;
use common::Dir;
use std::fmt::Write;
use std::time::Instant;

#[test]
fn read_the_same_join_at_both_levels() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "outline.ikb",
            r#"
:: one [Part committed] {"summary":"One"}
:: two [Part committed] {"summary":"Two"}
:: a [Part committed] {"parent_id":"one","summary":"A","from_page":1}
:: b [Part committed] {"parent_id":"one","summary":"B","from_page":2}
:: c [Part committed] {"parent_id":"two","summary":"C","from_page":3}
:: rain [Event committed] {"summary":"Rain","t_page":1}
:: mud [Event committed] {"summary":"Mud","t_page":1}
:: slip [Event committed] {"summary":"Fall","t_page":2}
slip -caused_by-> rain + mud ^both [committed] {}
reader_knows(^both, 5, reliable) ^later [committed] {}
reader_knows(^both, 1, misreport) ^wrong [committed] {}
reader_knows(^both, 2, reliable) ^silent [committed] {"exposure":"withheld"}
c -hinders-> b ^bar [committed] {}
slip -enables-> c ^start [committed] {}
"#,
        ),
    ]);
    let shape = |target| {
        dir.ikb(&["slice", "shape", target, "--json"])
            .exits(0)
            .json()
    };
    let joins = &shape("one")["notes"]["b"]["join"]["links"];
    assert_eq!(
        joins,
        &serde_json::json!([{"kind":"why later","edge":"^both","page":5}])
    );
    let notes = &shape("two")["notes"];
    assert_eq!(
        notes["two"]["join"]["links"],
        serde_json::json!([{"kind":"but","edge":"^bar"},{"kind":"because","edge":"^start"}])
    );
    assert!(notes["c"].get("join").is_none());
}

#[test]
fn a_dated_fact_answers_only_the_question_that_asked_for_it() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "questions.ikb",
            r#"
:: ask [Event committed] {"summary":"Who?","t_page":1,"t_story":7}
:: q [Thread committed] {"summary":"Who?","setup_event_id":"ask","closed_by":["key"]}
:: key [Fact committed] {"text":"Jo has the key","valid_from_story":5,"valid_from_page":4}
:: spare [Fact committed] {"text":"It is a copy","valid_from_story":6}
:: silent [Fact committed] {"text":"Jo is missing","valid_from_story":3}
reader_knows(key,2,reliable) ^early [committed] {}
reader_knows(spare,5,reliable) ^late [committed] {}
reader_knows(silent,3,misreport) ^fake [committed] {}
:: now [Event committed] {"summary":"Now","t_page":6,"t_story":7}
:: equal [Thread committed] {"summary":"When?","setup_event_id":"ask","payoff_event_id":"now"}
"#,
        ),
    ]);
    let out = dir.ikb(&["slice", "questions", "--json"]).exits(0).json();
    assert_eq!(out["order"], serde_json::json!(["equal", "q", "spare"]));
    assert!(out["notes"]["equal"].get("kind").is_none());
    assert_eq!(out["notes"]["q"]["kind"], "curiosity");
    assert_eq!(out["notes"]["q"]["answered"], 4);
    assert_eq!(out["notes"]["spare"]["kind"], "surprise");
    let focused = dir
        .ikb(&["slice", "questions", "q", "--limit", "1", "--json"])
        .exits(0)
        .json();
    assert_eq!(focused["order"], serde_json::json!(["q"]));
    assert_eq!(focused["truncated"], false);
}

#[test]
fn a_tale_carries_the_page_of_its_telling_and_keeps_its_own_clock() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "tale.ikb",
            r#"
:: a [Char committed] {"name":"Ada"}
:: frame [Event committed] {"summary":"Story time","t_page":8,"t_story":10,"teller":"a"}
:: once [Event committed] {"summary":"In a tower","frame_id":"frame","t_story":2}
:: trick [Fact committed] {"text":"A flying key","frame_id":"frame","visibility":"common"}
"#,
        ),
    ]);
    let out = dir
        .ikb(&["slice", "tales", "frame", "--json"])
        .exits(0)
        .json();
    assert_eq!(out["notes"]["once"]["page"], 8);
    assert_eq!(out["notes"]["once"]["story"], 2);
    let cut = dir
        .ikb(&["slice", "without", "a", "--json"])
        .exits(0)
        .json();
    assert_eq!(cut["notes"]["frame"]["lost"]["teller"][0], "a");
    assert_eq!(cut["notes"]["trick"]["status"], "falls");
    let page = dir.ikb(&["render"]).exits(0).stdout;
    let (world, tales) = page.split_once("## Inside tales").unwrap();
    assert!(!world.contains("In a tower") && !world.contains("A flying key"));
    assert!(tales.contains("In a tower") && tales.contains("A flying key"));
}

#[test]
fn non_adjacent_joins_flashback_why_later_and_tales_consequences() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "world.ikb",
            r#"
:: v:chron [Voice committed] {"name":"Chronicler","person":"third","tense":"past"}
:: c:mara [Char committed] {"name":"Mara"}
:: c:oren [Char committed] {"name":"Oren"}
:: c:nera [Char committed] {"name":"Nera"}
:: part:act [Part committed] {"summary":"Act","from_page":1}
:: part:box [Part committed] {"summary":"Find box","parent_id":"part:act","from_page":1}
:: part:market [Part committed] {"summary":"Market","parent_id":"part:act","from_page":10}
:: part:parable [Part committed] {"summary":"Parable","parent_id":"part:act","from_page":20}
:: part:open [Part committed] {"summary":"Open box","parent_id":"part:act","from_page":30}
:: part:flash [Part committed] {"summary":"Earlier bribe","parent_id":"part:act","from_page":40}
:: part:unplaced [Part committed] {"summary":"Unplaced draft","parent_id":"part:act"}
:: e:find [Event committed] {"summary":"Mara finds box","t_page":1,"t_story":10,"actors":["c:mara"]}
:: e:market [Event committed] {"summary":"Mara buys oil","t_page":10,"t_story":11,"actors":["c:mara"]}
:: e:parable [Event committed] {"summary":"Chronicler speaks","t_page":20,"t_story":12,"teller":"v:chron"}
:: e:open [Event committed] {"summary":"Mara opens box","t_page":30,"t_story":13,"actors":["c:mara"]}
e:open -caused_by-> e:find ^long_cause [committed] {}
:: e:bribe [Event committed] {"summary":"Earlier bribe","t_page":40,"t_story":5,"actors":["c:nera"]}
e:open -caused_by-> e:bribe ^flash_cause [committed] {}
:: t:undated [Thread committed] {"summary":"Why the seal?"}
:: e:interview [Event committed] {"summary":"Nera gives statement","t_page":25,"t_story":12,"teller":"c:nera","observers":["c:oren"]}
:: e:lie [Event committed] {"summary":"A stranger did it","frame_id":"e:interview","t_page":25,"t_story":5,"true_in_story":false}
:: f:slip [Fact committed] {"text":"Nera knew the cracked bell","visibility":"secret"}
says(c:nera, f:slip, names) ^slip_say [committed] {"event_id":"e:interview","words":"The bell cracked at five."}
believes(c:oren, f:slip, knows_true) ^caught [committed] {"acquisition":"inferred","delivery_id":"^slip_say"}
:: e:arrest [Event committed] {"summary":"Oren arrests Nera","t_page":35,"t_story":14,"actors":["c:oren","c:nera"]}
e:arrest -caused_by-> ^caught ^from_slip [committed] {}
"#,
        ),
    ]);
    dir.ikb(&["check"]).exits(0);

    // Non-adjacent cause (3 scenes back) + flashback cause revealed on a later page; Voice teller excluded from shared.people.
    let shape = dir
        .ikb(&["slice", "shape", "part:act", "--json"])
        .exits(0)
        .json();
    let open_links = shape["notes"]["part:open"]["join"]["links"]
        .as_array()
        .unwrap();
    assert!(open_links.iter().any(|l| {
        l["kind"] == "because" && l["edge"] == "^long_cause" && l["from"] == "part:box"
    }));
    assert!(open_links.iter().any(|l| {
        l["kind"] == "why later"
            && l["edge"] == "^flash_cause"
            && l["page"] == 40
            && l["from"] == "part:flash"
    }));
    let shared_people = shape["notes"]["part:open"]["join"]["shared"]["people"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    assert!(!shared_people.iter().any(|p| p == "v:chron"));

    // Explicitly queried undated Thread still returns itself instead of disappearing.
    let q = dir
        .ikb(&["slice", "questions", "t:undated", "--json"])
        .exits(0)
        .json();
    assert_eq!(q["order"], serde_json::json!(["t:undated"]));

    // Tales slice includes delivery_id-linked beliefs and direct consequences.
    let tale = dir
        .ikb(&["slice", "tales", "e:interview", "--json"])
        .exits(0)
        .json();
    assert!(tale["notes"]["^caught"].is_object());
    assert_eq!(
        tale["notes"]["e:arrest"]["because_of"],
        serde_json::json!(["^caught"])
    );
}

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_records() {
    let mut story = String::new();
    for i in 0..5000 {
        let next = i + 1;
        writeln!(
            story,
            r#":: c{i} [Char committed] {{"name":"Kit"}}
:: p{i} [Part committed] {{"summary":"Day","from_page":{i}}}
:: e{i} [Event committed] {{"summary":"Flood","t_page":{i},"t_story":{i},"actors":["c{i}"]}}
:: a{i} [Event committed] {{"summary":"Rescue","t_page":{next},"t_story":{next}}}
:: q{i} [Thread committed] {{"summary":"Who gets out?","setup_event_id":"e{i}","payoff_event_id":"a{i}"}}
a{i} -caused_by-> e{i} ^why{i} [committed] {{}}
reader_knows(^why{i}, 5001, reliable) ^later{i} [committed] {{}}
:: yarn{i} [Event committed] {{"summary":"The escape","teller":"c{i}","t_page":{i}}}
:: f{i} [Event committed] {{"summary":"A swim","frame_id":"yarn{i}","t_page":{i}}}
:: g{i} [Event committed] {{"summary":"Dry land","frame_id":"yarn{i}","t_page":{next}}}"#
        ).unwrap();
    }
    assert_eq!(story.lines().count(), 50000);
    let dir = Dir::new(&[("iceberg.toml", ""), ("book.ikb", &story)]);
    for args in [
        &["check"][..],
        &["slice", "shape", "--json"],
        &["slice", "questions", "--json"],
        &["slice", "questions", "q4999", "--json"],
        &["slice", "tales", "--json"],
        &["slice", "tales", "yarn4999", "--json"],
        &["slice", "without", "yarn4999", "--json"],
    ] {
        let start = Instant::now();
        let out = dir.ikb(args).exits(0);
        eprintln!("{args:?} {:?}", start.elapsed());
        if args[0] == "slice" {
            assert!(!out.json()["notes"].as_object().unwrap().is_empty());
        }
    }
}
