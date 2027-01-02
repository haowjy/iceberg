mod common;

use common::Dir;
use serde_json::json;
use std::fmt::Write;
use std::time::Instant;

#[test]
fn a_change_crosses_each_parallel_once_and_stops() {
    let chapter = "<!-- ikb\n:: a [Event committed] {\"summary\":\"Arrival\"}\n-->\nShe came.\n";
    let links = r#":: b [Fact committed] {"text":"At home"}
:: c [Fact committed] {"text":"Away"}
:: d [Fact committed] {"text":"Consequence"}
:: par:one [Parallel committed] {"sides":["a","b"]}
:: par:again [Parallel committed] {"sides":["b","a"]}
:: par:next [Parallel committed] {"sides":["b","c"]}
d -depends_on-> b ^cause [committed] {}
"#;
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("book.md", chapter),
        ("story.ikb", links),
    ]);
    dir.commit();
    for slice in ["without", "trace_forward", "trace_back"] {
        let result = dir.ikb(&["slice", slice, "a", "--json"]).exits(0).json();
        assert_eq!(result["order"], json!(["a", "b"]));
    }
    let check = || {
        let answer = dir.ikb(&["check", "--json"]).exits(0).json();
        assert_eq!(answer["warning_count"], 0);
        assert_eq!(answer["edit_notes"].as_array().unwrap().len(), 1);
        assert_eq!(answer["edit_notes"][0]["counterparts"], json!(["b"]));
        dir.ikb(&["check"]).exits(0).has("answers b");
    };
    dir.edit("book.md", "She came.", "She came late.");
    check();
    dir.edit("book.md", "Arrival", "Late arrival");
    check();
    dir.write("book.md", "");
    dir.write(
        "story.ikb",
        &links
            .replace(
                ":: par:one [Parallel committed] {\"sides\":[\"a\",\"b\"]}\n",
                "",
            )
            .replace(
                ":: par:again [Parallel committed] {\"sides\":[\"b\",\"a\"]}\n",
                "",
            ),
    );
    check();
}

#[test]
fn gaps_on_either_side_and_only_character_speech() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#":: a [Char committed] {"name":"Ann"}
:: b [Char committed] {"name":"Bo"}
:: c [Voice committed] {"name":"Clerk"}
:: clé [Object committed] {"name":"Key"}
:: par:foils [Parallel committed] {"sides":["a","b","c"],"through":["cle\u0301"],"measure":"cle\u0301"}
:: par:only [Parallel committed] {"in":"par:foils","sides":{"b":"cle\u0301"},"unspoken":true}
says(a, par:only, hides) ^silence [committed] {"words":"Well, then."}
says(c, par:only, asserts) ^narration [committed] {"words":"Only Bo held the key."}
"#,
        ),
    ]);
    dir.ikb(&["fmt"]).exits(0);
    dir.ikb(&["check"]).exits(0);
    let result = dir
        .ikb(&["slice", "parallels", "par:foils", "--json"])
        .exits(0)
        .json();
    assert_eq!(result["notes"]["par:foils"]["unmatched"], json!(["clé"]));
    assert_eq!(result["notes"]["par:only"]["missing_on"], json!(["a", "c"]));
    assert_eq!(result["notes"]["par:only"]["said_anyway"], false);
    assert_eq!(result["notes"]["par:only"]["spoken"], json!([]));
    let short = dir
        .ikb(&["slice", "parallels", "b", "--limit", "2", "--json"])
        .exits(0)
        .json();
    assert_eq!(short["order"], json!(["b", "par:foils"]));
    assert_eq!(short["truncated"], true);
    assert!(short["notes"].get("par:only").is_none());
    dir.ikb(&["slice", "parallels", "b", "--page", "1"])
        .exits(1);
    dir.ikb(&["slice", "parallels", "b", "--mode", "pov", "--pov", "b"])
        .exits(1);
}

#[test]
fn broken_comparisons_get_record_diagnostics_even_during_edits() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#":: a [Fact committed] {"text":"Account"}
:: b [Fact committed] {"text":"Bill"}
:: par:audit [Parallel committed] {"sides":["a","b"]}
"#,
        ),
    ]);
    dir.commit();
    for line in [
        r#":: par:extra [Parallel committed] {"sides":["a","b"],"match":"maybe"}"#,
        r#":: par:extra [Parallel committed] {"sides":["a","b"],"measure":"gone"}"#,
        r#":: par:extra [Parallel committed] {"sides":["a","b"],"through":["gone"]}"#,
        r#":: par:extra [Parallel committed] {"in":"a","sides":{"a":"a","b":"b"}}"#,
        r#":: par:extra [Parallel committed] {"in":"par:audit","sides":{"gone":"a"}}"#,
    ] {
        dir.write("extra.ikb", &format!("{line}\n"));
        let answer = dir.ikb(&["check", "--json"]).exits(2).json();
        assert_eq!(answer["diagnostics"][0]["file"], "extra.ikb");
        assert_eq!(answer["diagnostics"][0]["line"], 1);
        assert_eq!(answer["diagnostics"][0]["rule_id"], "R1_DANGLING_REF");
    }
    // Cycle in `in` is caught by R2_CAUSAL_CYCLE.
    dir.write(
        "extra.ikb",
        ":: par:c1 [Parallel committed] {\"in\":\"par:c2\",\"sides\":{\"a\":\"a\",\"b\":\"b\"}}\n\
         :: par:c2 [Parallel committed] {\"in\":\"par:c1\",\"sides\":{\"a\":\"a\",\"b\":\"b\"}}\n",
    );
    let cyc = dir.ikb(&["check", "--json"]).exits(2).json();
    assert_eq!(cyc["diagnostics"][0]["code"], "parallel-in-cycle");
    // Self-side, nesting inside a 1-piece row, and mismatched shape are caught.
    for line in [
        r#":: par:self [Parallel committed] {"sides":["par:self","a"]}"#,
        r#":: par:mapped [Parallel committed] {"sides":{"a":"b"}}"#,
        r#":: par:list_in [Parallel committed] {"in":"par:audit","sides":["a","b"]}"#,
        r#":: par:one [Parallel committed] {"in":"par:audit","sides":{"a":"a"}}
:: par:under_one [Parallel committed] {"in":"par:one","sides":{"a":"b"}}"#,
    ] {
        dir.write("extra.ikb", &format!("{line}\n"));
        dir.ikb(&["check", "--json"]).exits(2);
    }
}

#[test]
fn story_one_salt_play_shared_piece_and_nested_comparisons() {
    let dir = Dir::new(&[
        ("iceberg.toml", "pack = \"fiction\"\n"),
        (
            "salt_play.ikb",
            r#":: part:play [Part committed] {"summary":"The Salt King on stage","level":"frame","from_page":1}
:: part:troupe [Part committed] {"summary":"The troupe's mutiny during the siege","level":"plot","from_page":1}
:: c:vera [Char committed] {"name":"Vera"}
:: c:tomas [Char committed] {"name":"Tomas"}
:: c:nina [Char committed] {"name":"Nina"}
:: e:play_oath [Event committed] {"summary":"King swears equal shares of salt","t_page":2}
:: e:troupe_oath [Event committed] {"summary":"Vera swears equal pay","t_page":6}
:: e:play_theft [Event committed] {"summary":"Steward skims the salt barrel","t_page":5}
:: e:troupe_bribe [Event committed] {"summary":"Tomas takes the mayor's silver","t_page":1}
:: e:stage_trial [Event committed] {"summary":"Onstage trial turns into real accusation","t_page":9,"actors":["c:vera","c:tomas","c:nina"]}
:: e:play_flood [Event committed] {"summary":"Sea breaks the dike in Act Three","t_page":12}
says(c:tomas, e:play_theft, asserts) ^s_steward [committed] {"t_page":5,"words":"Half a scoop keeps the lamp lit."}
says(c:tomas, e:troupe_bribe, asserts) ^s_tomas [committed] {"t_page":7,"words":"A wagon out of town saves us all."}
:: par:mirror [Parallel committed] {"sides":["part:play","part:troupe"],"through":["e:stage_trial"]}
:: par:oaths [Parallel committed] {"in":"par:mirror","sides":{"part:play":"e:play_oath","part:troupe":"e:troupe_oath"},"match":"same"}
:: par:skimming [Parallel committed] {"in":"par:mirror","sides":{"part:play":"e:play_theft","part:troupe":"e:troupe_bribe"},"match":"changed","ground":"Salt stolen for survival vs silver taken for safe passage","unspoken":true}
:: par:climax [Parallel committed] {"in":"par:mirror","sides":{"part:play":"e:stage_trial","part:troupe":"e:stage_trial"},"match":"same","ground":"The onstage trial becomes the real mutiny"}
:: par:flood [Parallel committed] {"in":"par:mirror","sides":{"part:play":"e:play_flood"},"ground":"Only the play ends in a flood"}
:: par:excuses [Parallel committed] {"in":"par:skimming","sides":{"e:play_theft":"^s_steward","e:troupe_bribe":"^s_tomas"},"match":"same","ground":"Both call theft a mercy"}
says(c:nina, par:skimming, asserts) ^nina_blurts [committed] {"event_id":"e:stage_trial","words":"You are playing the steward for real!"}
"#,
        ),
    ]);
    dir.commit();
    dir.ikb(&["check"]).exits(0);

    // Top-level query shows inverted order, shared piece not unmatched, unmatched flood, and nested par:excuses.
    let top = dir
        .ikb(&["slice", "parallels", "part:play", "--json"])
        .exits(0)
        .json();
    assert_eq!(top["notes"]["par:mirror"]["order_matches"], false);
    assert_eq!(
        top["notes"]["par:mirror"]["unmatched"],
        json!(["e:play_flood"])
    );
    assert_eq!(
        top["notes"]["par:flood"]["missing_on"],
        json!(["part:troupe"])
    );
    assert!(top["notes"]["par:climax"].get("missing_on").is_none());
    assert_eq!(top["notes"]["par:skimming"]["said_anyway"], true);
    assert!(top["order"]
        .as_array()
        .unwrap()
        .contains(&json!("par:excuses")));

    // Querying the shared `through` record also finds par:mirror, and editing e:stage_trial does not self-flag.
    let via_through = dir
        .ikb(&["slice", "parallels", "e:stage_trial", "--json"])
        .exits(0)
        .json();
    assert!(via_through["order"]
        .as_array()
        .unwrap()
        .contains(&json!("par:mirror")));
    dir.edit("salt_play.ikb", "real accusation", "public reckoning");
    let check = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(check["edit_notes"], json!([]));
}

#[test]
fn story_two_four_witnesses_gaps_and_piece_in_two_comparisons() {
    let dir = Dir::new(&[
        ("iceberg.toml", "pack = \"fiction\"\n"),
        (
            "bridge.ikb",
            r#":: c:mason [Char committed] {"name":"Mason"}
:: c:guard [Char committed] {"name":"Guard"}
:: c:clerk [Char committed] {"name":"Clerk"}
:: c:child [Char committed] {"name":"Child"}
:: f:report [Fact committed] {"text":"The west rope was sawn half through"}
:: e:old_collapse [Event committed] {"summary":"Old timber bridge fell ten years back","t_page":1}
:: e:collapse [Event committed] {"summary":"New stone bridge drops at dusk","t_page":2}
says(c:mason, f:report, denies) ^s_old_lamp [committed] {"t_page":1,"words":"It was a gale last time too."}
says(c:mason, f:report, denies) ^s_mason_lamp [committed] {"t_page":3,"words":"The wind took the lantern."}
says(c:guard, f:report, denies) ^s_guard_lamp [committed] {"t_page":4,"words":"Squall blew the post dark."}
says(c:clerk, f:report, denies) ^s_clerk_lamp [committed] {"t_page":5,"words":"Storm snapped the chain."}
says(c:child, f:report, asserts) ^s_child_lamp [committed] {"t_page":6,"words":"A man sawed the rope under the lamp."}
says(c:guard, e:collapse, asserts) ^s_guard_coat [committed] {"t_page":7,"words":"A red coat stood by the pier."}
says(c:child, e:collapse, asserts) ^s_child_coat [committed] {"t_page":8,"words":"He wore a red coat."}
says(c:mason, e:collapse, asserts) ^s_mason_crack [committed] {"t_page":9,"words":"The keystone had a hairline crack."}
:: par:witnesses [Parallel committed] {"sides":["c:mason","c:guard","c:clerk","c:child"],"measure":"f:report","through":["e:collapse"]}
:: par:lamps [Parallel committed] {"in":"par:witnesses","sides":{"c:mason":"^s_mason_lamp","c:guard":"^s_guard_lamp","c:clerk":"^s_clerk_lamp","c:child":"^s_child_lamp"},"match":"changed","ground":"Three blame wind; child saw the rope cut"}
:: par:coat [Parallel committed] {"in":"par:witnesses","sides":{"c:guard":"^s_guard_coat","c:child":"^s_child_coat"},"match":"same","unspoken":true}
:: par:crack [Parallel committed] {"in":"par:witnesses","sides":{"c:mason":"^s_mason_crack"}}
:: par:inquiries [Parallel committed] {"sides":["e:old_collapse","e:collapse"]}
:: par:repeat_excuse [Parallel committed] {"in":"par:inquiries","sides":{"e:old_collapse":"^s_old_lamp","e:collapse":"^s_mason_lamp"},"match":"same","ground":"Same wind excuse ten years apart"}
"#,
        ),
    ]);
    dir.ikb(&["check"]).exits(0);

    // Querying by measure finds par:witnesses with deterministic gaps in side order.
    let by_measure = dir
        .ikb(&["slice", "parallels", "f:report", "--json"])
        .exits(0)
        .json();
    assert_eq!(by_measure["notes"]["par:witnesses"]["order_matches"], true);
    assert_eq!(
        by_measure["notes"]["par:witnesses"]["unmatched"],
        json!(["^s_mason_crack"])
    );
    assert_eq!(
        by_measure["notes"]["par:coat"]["missing_on"],
        json!(["c:mason", "c:clerk"])
    );
    assert_eq!(
        by_measure["notes"]["par:crack"]["missing_on"],
        json!(["c:guard", "c:clerk", "c:child"])
    );

    // Querying a piece in two comparisons returns both comparisons.
    let both = dir
        .ikb(&["slice", "parallels", "^s_mason_lamp", "--json"])
        .exits(0)
        .json();
    let order = both["order"].as_array().unwrap();
    assert!(order.contains(&json!("par:witnesses")));
    assert!(order.contains(&json!("par:inquiries")));
}

#[test]
fn story_three_tentative_ring_and_editing_both_halves() {
    let dir = Dir::new(&[
        ("iceberg.toml", "pack = \"fiction\"\n"),
        (
            "ch4.md",
            r#"<!-- ikb
:: t:heist [Thread committed] {"summary":"Safe-cracking in the study"}
:: t:tea [Thread committed] {"summary":"Marriage proposal in the parlor"}
:: p:manor [Place committed] {"name":"Orchard Manor"}
:: f:thin_wall [Fact committed] {"text":"The wall between study and parlor carries sound"}
:: c:host [Char committed] {"name":"Host"}
:: v:nar [Voice committed] {"name":"Narrator"}
:: e:heist_latch [Event committed] {"summary":"Pick the back latch","t_page":401}
-->
She slipped the tension wrench into the back latch.

<!-- ikb
:: e:tea_knock [Event committed] {"summary":"Knock at the front door","t_page":402}
:: e:heist_dial [Event committed] {"summary":"Listen to tumblers click","t_page":403}
:: e:tea_pause [Event committed] {"summary":"Wait for her answer","t_page":404}
:: e:heist_snag [Event committed] {"summary":"Wrench snaps","t_page":405}
:: e:tea_yes [Event committed] {"summary":"She takes the ring","t_page":406}
:: e:heist_empty [Event tentative] {"summary":"Safe swings open empty","t_page":407}
:: par:crosscut [Parallel committed] {"sides":["t:heist","t:tea"],"through":["p:manor","f:thin_wall"]}
:: par:entry [Parallel committed] {"in":"par:crosscut","sides":{"t:heist":"e:heist_latch","t:tea":"e:tea_knock"},"match":"opposite"}
:: par:listen [Parallel committed] {"in":"par:crosscut","sides":{"t:heist":"e:heist_dial","t:tea":"e:tea_pause"},"match":"same","unspoken":true}
:: par:snag [Parallel committed] {"in":"par:crosscut","sides":{"t:heist":"e:heist_snag"}}
:: par:outcome [Parallel tentative] {"in":"par:crosscut","sides":{"t:heist":"e:heist_empty","t:tea":"e:tea_yes"},"match":"opposite"}
says(v:nar, par:listen, asserts) ^nar_note [committed] {"words":"Both held their breath."}
says(c:host, par:listen, hides) ^host_hides [committed] {"words":"More tea?"}
:: c:a [Char committed] {"name":"A"}
:: c:b [Char committed] {"name":"B"}
:: c:c [Char committed] {"name":"C"}
:: c:d [Char committed] {"name":"D"}
:: par:ring1 [Parallel committed] {"sides":["c:a","c:b"]}
:: par:ring2 [Parallel committed] {"sides":["c:b","c:c"]}
:: par:ring3 [Parallel committed] {"sides":["c:c","c:a"]}
:: par:tail [Parallel committed] {"sides":["c:b","c:d"]}
-->
He knocked twice at the front door.
"#,
        ),
    ]);
    dir.commit();
    dir.ikb(&["check"]).exits(0);

    // Tentative row appears only with --include-tentative; narration and hides do not trip unspoken.
    let canon = dir
        .ikb(&["slice", "parallels", "t:heist", "--json"])
        .exits(0)
        .json();
    assert!(!canon["order"]
        .as_array()
        .unwrap()
        .contains(&json!("par:outcome")));
    assert_eq!(canon["notes"]["par:listen"]["said_anyway"], false);
    let with_tent = dir
        .ikb(&[
            "slice",
            "parallels",
            "t:heist",
            "--include-tentative",
            "--json",
        ])
        .exits(0)
        .json();
    assert!(with_tent["order"]
        .as_array()
        .unwrap()
        .contains(&json!("par:outcome")));

    // Ring of comparisons: editing c:a crosses once to c:b and c:c, never to c:d.
    dir.edit("ch4.md", "\"name\":\"A\"", "\"name\":\"Alpha\"");
    let ring = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(ring["edit_notes"].as_array().unwrap().len(), 1);
    assert_eq!(ring["edit_notes"][0]["counterparts"], json!(["c:b", "c:c"]));

    // Editing both halves at once (c:a and c:b) stops each from flagging the other.
    dir.edit("ch4.md", "\"name\":\"B\"", "\"name\":\"Beta\"");
    let both = dir.ikb(&["check", "--json"]).exits(0).json();
    let notes = both["edit_notes"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["counterparts"], json!(["c:c"]));
    assert_eq!(notes[1]["counterparts"], json!(["c:c", "c:d"]));

    // Editing both halves of a 2-way pair clears the counterpart note entirely.
    dir.edit("ch4.md", "Pick the back latch", "Force the back latch");
    dir.edit(
        "ch4.md",
        "Knock at the front door",
        "Ring at the front door",
    );
    let pair = dir.ikb(&["check", "--json"]).exits(0).json();
    let pair_notes = pair["edit_notes"].as_array().unwrap();
    assert!(pair_notes.iter().all(
        |n| n["records"] != json!(["e:heist_latch"]) && n["records"] != json!(["e:tea_knock"])
    ));
}

#[test]
fn alignment_catches_inversion_behind_a_tie_and_rejects_disjoint_sides() {
    let dir = Dir::new(&[
        ("iceberg.toml", "pack = \"core\"\n"),
        (
            "order.ikb",
            r#":: s1 [Fact committed] {"text":"Side 1"}
:: s2 [Fact committed] {"text":"Side 2"}
:: s3 [Fact committed] {"text":"Side 3"}
:: s4 [Fact committed] {"text":"Side 4"}
:: a1 [Event committed] {"summary":"A1","t_page":1}
:: a2 [Event committed] {"summary":"A2","t_page":1}
:: a3 [Event committed] {"summary":"A3","t_page":5}
:: b3 [Event committed] {"summary":"B3","t_page":2}
:: b1 [Event committed] {"summary":"B1","t_page":4}
:: par:tied [Parallel committed] {"sides":["s1","s2"]}
:: par:r1 [Parallel committed] {"in":"par:tied","sides":{"s1":"a1","s2":"b1"}}
:: par:r2 [Parallel committed] {"in":"par:tied","sides":{"s1":"a2","s2":"a2"}}
:: par:r3 [Parallel committed] {"in":"par:tied","sides":{"s1":"a3","s2":"b3"}}
:: s5 [Fact committed] {"text":"Side 5"}
:: s6 [Fact committed] {"text":"Side 6"}
:: c1 [Event committed] {"summary":"C1","t_page":1}
:: c2 [Event committed] {"summary":"C2","t_page":2}
:: d1 [Event committed] {"summary":"D1","t_page":3}
:: d2 [Event committed] {"summary":"D2","t_page":4}
:: e1 [Event committed] {"summary":"E1","t_page":5}
:: f1 [Event committed] {"summary":"F1","t_page":6}
:: g1 [Event committed] {"summary":"G1","t_page":7}
:: h1 [Event committed] {"summary":"H1","t_page":8}
:: par:disjoint [Parallel committed] {"sides":["s1","s2","s3","s4","s5","s6"]}
:: par:d1 [Parallel committed] {"in":"par:disjoint","sides":{"s1":"c1","s3":"e1"}}
:: par:d2 [Parallel committed] {"in":"par:disjoint","sides":{"s1":"c2","s4":"f1"}}
:: par:d3 [Parallel committed] {"in":"par:disjoint","sides":{"s2":"d1","s5":"g1"}}
:: par:d4 [Parallel committed] {"in":"par:disjoint","sides":{"s2":"d2","s6":"h1"}}
"#,
        ),
    ]);
    dir.ikb(&["check"]).exits(0);
    // Side 1 has r1 == r2 < r3, while Side 2 has r3 < r1 -> strict inversion despite the tie!
    let tied = dir
        .ikb(&["slice", "parallels", "par:tied", "--json"])
        .exits(0)
        .json();
    assert_eq!(tied["notes"]["par:tied"]["order_matches"], false);
    // s1 compares {d1, d2} and s2 compares {d3, d4} with no ties and no shared rows -> unknown, not true.
    let disjoint = dir
        .ikb(&["slice", "parallels", "par:disjoint", "--json"])
        .exits(0)
        .json();
    assert_eq!(
        disjoint["notes"]["par:disjoint"]["order_matches"],
        json!(null)
    );
}

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_records() {
    let mut book = String::new();
    for n in 0..5000 {
        writeln!(book,r#":: a{n} [Char committed] {{"name":"Mae"}}
:: b{n} [Char committed] {{"name":"Jo"}}
:: x{n} [Event committed] {{"summary":"Ask","t_page":1}}
:: y{n} [Event committed] {{"summary":"Ask","t_page":4}}
:: p{n} [Event committed] {{"summary":"Pay","t_page":2}}
:: q{n} [Event committed] {{"summary":"Flee","t_page":5}}
:: par:pair{n} [Parallel committed] {{"sides":["a{n}","b{n}"]}}
:: par:first{n} [Parallel committed] {{"in":"par:pair{n}","sides":{{"a{n}":"x{n}","b{n}":"y{n}"}},"match":"same"}}
:: par:last{n} [Parallel committed] {{"in":"par:pair{n}","sides":{{"a{n}":"p{n}","b{n}":"q{n}"}},"match":"opposite","unspoken":true}}
says(a{n}, par:last{n}, asserts) ^line{n} [committed] {{}}"#).unwrap();
    }
    assert_eq!(book.lines().count(), 50_000);
    let dir = Dir::new(&[("iceberg.toml", ""), ("book.ikb", &book)]);
    dir.commit();
    dir.edit(
        "book.ikb",
        "\"summary\":\"Pay\",\"t_page\":2}\n:: q0 ",
        "\"summary\":\"Pay up\",\"t_page\":2}\n:: q0 ",
    );
    for args in [
        &["check", "--no-base", "--json"][..],
        &["check", "--json"],
        &["slice", "parallels", "a0", "--json"],
        &["slice", "without", "p0", "--json"],
        &["slice", "trace_forward", "p0", "--json"],
    ] {
        let start = Instant::now();
        let answer = dir.ikb(args).exits(0);
        eprintln!("{args:?} {:?}", start.elapsed());
        let report = answer.json();
        match args[1] {
            "parallels" => assert_eq!(report["notes"]["par:last0"]["said_anyway"], true),
            "without" | "trace_forward" => assert_eq!(report["order"], json!(["p0", "q0"])),
            "--json" => assert_eq!(report["edit_notes"][0]["counterparts"], json!(["q0"])),
            _ => assert_eq!(report["warning_count"], 0),
        }
    }
}
