mod common;
use common::Dir;
use std::fmt::Write;
use std::time::Instant;

#[test]
fn what_was_shown_before_the_turn() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#"
:: who [Fact committed] {"text":"The gatekeeper is May"}
:: bell [Fact committed] {"text":"A bicycle bell","valid_from_page":3}
:: may [Char committed] {"name":"May"}
:: alarm [Event committed] {"summary":"The dogs bark","t_page":4}
:: wrong [Expectation committed] {"target":"who","text":"Paul","outcome":"overturned","because_of":["alarm"],"valid_from_page":2}
:: right [Expectation committed] {"target":"who","valid_from_page":5}
reader_knows(who, 1, reliable) ^secret [committed] {"exposure":"withheld"}
reader_knows(who, 2, misreport) ^lie [committed] {}
reader_knows(who, 6, reliable) ^turn [committed] {}
reader_knows(bell, 2, reliable) ^clue [committed] {"exposure":"buried"}
who -payoff_for-> bell ^hint [committed] {}
:: late [Event committed] {"summary":"May waves","t_page":7}
late -foreshadows-> who ^after [committed] {}
believes(may, who, suspects) ^suspect [committed] {"acquisition":"assumed"}
believes(may, who, knows_true) ^lens [committed] {"modality":"lens","acquisition":"assumed"}
alarm -needs-> who ^need [committed] {}
"#,
        ),
    ]);
    let result = dir
        .ikb(&["slice", "expectations", "who", "--json"])
        .exits(0)
        .json();
    assert_eq!(
        result["order"],
        serde_json::json!(["who", "^hint", "wrong", "right", "^turn", "bell", "alarm"])
    );
    assert_eq!(result["notes"]["^hint"]["page"], 3);
    assert_eq!(result["notes"]["wrong"]["page"], 4);
    assert_eq!(result["notes"]["wrong"]["outcome"], "overturned");
    assert_eq!(result["notes"]["right"]["outcome"], "confirmed");
    let by_exp = dir
        .ikb(&["slice", "expectations", "wrong", "--json"])
        .exits(0)
        .json();
    assert_eq!(by_exp["notes"]["wrong"]["outcome"], "overturned");
    assert_eq!(by_exp["notes"]["^turn"]["turn"], "who");
    let need = dir
        .ikb(&["slice", "needs", "alarm", "--json"])
        .exits(0)
        .json();
    assert_eq!(need["notes"]["^need"]["explained"], 6);
    assert_eq!(need["notes"]["^need"]["told_by_then"], false);
    let limited = dir
        .ikb(&["slice", "expectations", "who", "--limit", "2", "--json"])
        .exits(0)
        .json();
    assert_eq!(limited["order"], serde_json::json!(["who", "^hint"]));
    assert_eq!(limited["truncated"], true);
    assert!(limited["notes"].get("wrong").is_none());
}

#[test]
fn dates_redaction_and_removing_a_cue() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#"
:: sal [Char committed] {"name":"Sal"}
:: w [Want committed] {"owner":"sal","text":"SECRET","content_rating":"mature","valid_from_story":3,"valid_until_story":5}
:: a [Event committed] {"summary":"She waits","t_page":1}
:: b [Event committed] {"summary":"She leaves","t_page":2}
:: x [Expectation committed] {"target":"b","text":"SECRET","outcome":"overturned","because_of":["a","sal"],"content_rating":"mature"}
a -costs-> w ^price [committed] {"props":{"price":"SECRET"},"content_rating":"mature"}
b -ends-> w ^end [committed] {}
"#,
        ),
    ]);
    dir.ikb(&["check"]).exits(0);
    let turn = dir
        .ikb(&["slice", "expectations", "b", "--json"])
        .exits(0)
        .json();
    assert_eq!(turn["notes"]["b"]["page"], 2);
    dir.ikb(&["slice", "wants", "w", "--json"])
        .exits(0)
        .has("SECRET");
    for (slice, id) in [("wants", "w"), ("expectations", "b"), ("needs", "a")] {
        dir.ikb(&[
            "slice",
            slice,
            id,
            "--max-content-rating",
            "general",
            "--json",
        ])
        .exits(0)
        .lacks("SECRET");
        dir.ikb(&["slice", slice, id, "--page", "2"]).exits(1);
        dir.ikb(&["slice", slice, id, "--mode", "pov", "--pov", "sal"])
            .exits(1)
            .has("author mode only");
    }
    let loss = dir
        .ikb(&["slice", "without", "a", "--json"])
        .exits(0)
        .json();
    assert_eq!(loss["notes"]["x"]["status"], "shaken");
    assert_eq!(loss["notes"]["x"]["remaining"], serde_json::json!(["sal"]));
    assert_eq!(loss["totals"]["assertions"], 1);
    for (story, visible) in [("2", false), ("3", true), ("5", false)] {
        let result = dir
            .ikb(&[
                "find", "SECRET", "--kind", "Want", "--story", story, "--json",
            ])
            .exits(0);
        assert_eq!(result.stdout.contains("SECRET"), visible);
    }
}

#[test]
fn group_for_evolution_and_out_of_order_knowledge() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#"
:: g:guild [Group committed] {"name":"Salt Guild"}
:: c:mira [Char committed] {"name":"Mira"}
:: c:tom [Char committed] {"name":"Tom"}
:: c:uncle [Char committed] {"name":"Uncle"}
:: c:reporter [Char committed] {"name":"Reporter"}
:: w:monopoly [Want committed] {"owner":"g:guild","aim":"keep","text":"Harbor toll monopoly","valid_from_page":1}
:: w:free_tom [Want committed] {"owner":"c:mira","for":"c:tom","aim":"escape","text":"Clear Tom's guild debt","visibility":"secret","valid_from_page":1,"valid_until_page":20}
:: w:ruin [Want committed] {"owner":"c:mira","from":"w:free_tom","text":"Destroy the Salt Guild","valid_from_page":20}
:: w:approval [Want committed] {"owner":"c:mira","text":"Win her uncle's approval","valid_from_page":1}
believes(c:mira, w:approval, unaware) ^blind [committed] {"acquisition":"initial","valid_from_story":1}
w:ruin -opposes-> w:monopoly ^clash [committed] {}
:: e:flashfwd [Event committed] {"summary":"Years later, Reporter hears the whole tale","t_page":2,"t_story":50,"actors":["c:reporter"]}
:: e:cry [Event committed] {"summary":"Tom weeps over the debt ledger","t_page":5,"t_story":4,"actors":["c:tom","c:mira"]}
:: e:refusal [Event committed] {"summary":"Tom says he wants to inherit the guild","t_page":20,"t_story":8,"actors":["c:tom","c:mira"]}
e:refusal -ends-> w:free_tom ^ended [committed] {}
:: e:bribe [Event committed] {"summary":"Flashback: Uncle pays Tom's debt for spying","t_page":45,"t_story":1,"staging_mode":"flashback","actors":["c:uncle","c:tom"]}
:: e:confront [Event committed] {"summary":"Mira catches Tom with the seal","t_page":45,"t_story":10,"actors":["c:mira","c:tom"]}
:: f:spy [Fact committed] {"text":"Tom is spying for Uncle","visibility":"secret"}
f:spy -about-> e:bribe ^ab_bribe [committed] {}
f:spy -about-> e:confront ^ab_conf [committed] {}
f:spy -about-> e:flashfwd ^ab_ff [committed] {}
:: f:ink [Fact committed] {"text":"Fresh guild wax on Tom's cuff"}
reader_knows(f:ink, 12, ambiguous) ^r_ink [committed] {"exposure":"buried"}
f:ink -foreshadows-> f:spy ^hint_ink [committed] {}
:: x:tom [Expectation committed] {"target":"f:spy","text":"Tom is a trapped debtor","outcome":"overturned","because_of":["e:cry"]}
reader_knows(f:spy, 45, reliable) ^turn [committed] {"valid_from_story":10}
believes(c:uncle, f:spy, knows_true) ^b_uncle [committed] {"acquisition":"observed","source_event":"e:bribe"}
believes(c:mira, f:spy, knows_true) ^b_mira [committed] {"acquisition":"observed","source_event":"e:confront"}
believes(c:reporter, f:spy, knows_true) ^b_rep [committed] {"acquisition":"observed","source_event":"e:flashfwd"}
"#,
        ),
    ]);
    dir.ikb(&["check"]).exits(0);

    // Group wants and beneficiary lookup
    let guild = dir
        .ikb(&["slice", "wants", "g:guild", "--json"])
        .exits(0)
        .json();
    assert_eq!(guild["notes"]["w:monopoly"]["owner"], "g:guild");
    assert_eq!(
        guild["notes"]["^clash"]["opponents"],
        serde_json::json!(["c:mira", "g:guild"])
    );
    let tom = dir
        .ikb(&["slice", "wants", "c:tom", "--json"])
        .exits(0)
        .json();
    assert_eq!(tom["notes"]["w:free_tom"]["for"], "c:tom");

    // Want evolution via `from`, plus `without` propagation through `for` and `from`
    let arc = dir
        .ikb(&["slice", "wants", "w:free_tom", "--json"])
        .exits(0)
        .json();
    assert_eq!(
        arc["order"],
        serde_json::json!(["w:free_tom", "w:ruin", "^ended", "^clash", "w:monopoly"])
    );
    assert_eq!(arc["notes"]["w:ruin"]["from"], "w:free_tom");
    let no_tom = dir
        .ikb(&["slice", "without", "c:tom", "--json"])
        .exits(0)
        .json();
    assert_eq!(no_tom["notes"]["w:free_tom"]["status"], "falls");
    assert_eq!(no_tom["notes"]["w:ruin"]["status"], "falls");

    // Unconscious want surfaces via Belief
    let mira = dir
        .ikb(&["slice", "wants", "c:mira", "--json"])
        .exits(0)
        .json();
    assert_eq!(mira["notes"]["^blind"]["state"], "unaware");
    assert_eq!(mira["notes"]["w:free_tom"]["visibility"], "secret");

    // Out-of-order twist: Uncle (story 1, flashback on page 45) knew before the turn (story 10);
    // Mira (story 10, at turn) and Reporter (story 50, flash-forward on page 2) did not.
    let exp = dir
        .ikb(&["slice", "expectations", "f:spy", "--json"])
        .exits(0)
        .json();
    assert!(exp["notes"].get("^b_uncle").is_some());
    assert!(exp["notes"].get("^b_mira").is_none());
    assert!(exp["notes"].get("^b_rep").is_none());
    assert_eq!(exp["notes"]["^hint_ink"]["exposure"], "buried");
}

#[test]
fn person_unsettled_needs_and_tentative_safety() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#"
:: c:claire [Char committed] {"name":"Claire"}
:: c:june [Char committed] {"name":"June"}
:: e:helps [Event committed] {"summary":"Claire lends her coat","t_page":2}
:: e:betrays [Event committed] {"summary":"Claire pockets the deed","t_page":14}
:: e:tent_cue [Event tentative] {"summary":"Draft cue","t_page":99}
:: f:term [Fact committed] {"text":"Halocline lock"}
:: f:tent_term [Fact tentative] {"text":"Draft term"}
reader_knows(c:claire, 1, reliable) ^intro [committed] {}
:: x:open [Expectation committed] {"target":"c:claire","text":"She will turn out to be good","because_of":["e:helps","e:tent_cue"]}
:: x:turn [Expectation committed] {"target":"c:june","text":"June will never yield","outcome":"overturned","because_of":["e:helps"]}
e:betrays -payoff_for-> x:turn ^turn_june [committed] {}
:: p:intro [Part committed] {"summary":"Intro","from_page":1}
:: p:body [Part committed] {"summary":"Body","from_page":5}
says(c:claire, f:term, names) ^s_mention [committed] {"t_page":1,"words":"Halocline lock"}
p:body -needs-> f:term ^need_term [committed] {}
p:body -needs-> e:helps ^need_ev [committed] {}
p:body -needs-> f:tent_term ^need_tent [committed] {}
reader_knows(f:term, 4, reliable) ^r_term [committed] {"exposure":"prominent"}
"#,
        ),
    ]);

    // Expectation about a person stays open even though reader_knows(c:claire, 1) exists,
    // and tentative cue e:tent_cue (page 99) does not taint page without --include-tentative.
    let open = dir
        .ikb(&["slice", "expectations", "c:claire", "--json"])
        .exits(0)
        .json();
    assert_eq!(open["notes"]["x:open"]["outcome"], "open");
    assert_eq!(open["notes"]["x:open"]["page"], 2);
    assert!(open["notes"].get("^intro").is_none());

    // With --include-tentative, the tentative cue moves x:open's page to 99.
    let open_tent = dir
        .ikb(&[
            "slice",
            "expectations",
            "c:claire",
            "--include-tentative",
            "--json",
        ])
        .exits(0)
        .json();
    assert_eq!(open_tent["notes"]["x:open"]["page"], 99);

    // Person expectation settled via payoff_for
    let settled = dir
        .ikb(&["slice", "expectations", "c:june", "--json"])
        .exits(0)
        .json();
    assert_eq!(settled["notes"]["x:turn"]["outcome"], "overturned");
    assert_eq!(settled["notes"]["e:betrays"]["turn"], "c:june");
    assert_eq!(settled["notes"]["e:betrays"]["page"], 14);

    // Whole-book expectations and needs
    let all_exp = dir
        .ikb(&["slice", "expectations", "--json"])
        .exits(0)
        .json();
    assert_eq!(all_exp["order"], serde_json::json!(["x:open", "x:turn"]));

    // Needs: Saying counts for first_use, Event counts as explained on its own page,
    // and tentative target ^need_tent is omitted without --include-tentative.
    let all_needs = dir.ikb(&["slice", "needs", "--json"]).exits(0).json();
    assert!(all_needs["notes"].get("^need_tent").is_none());
    assert_eq!(all_needs["notes"]["^need_term"]["first_use"], 1);
    assert_eq!(all_needs["notes"]["^need_term"]["explained"], 4);
    assert_eq!(all_needs["notes"]["^need_term"]["told_by_then"], true);
    assert_eq!(all_needs["notes"]["^need_ev"]["explained"], 2);
    assert_eq!(all_needs["notes"]["^need_ev"]["told_by_then"], true);

    // Removing a needed term affects the passage in `without`
    let no_term = dir
        .ikb(&["slice", "without", "f:term", "--json"])
        .exits(0)
        .json();
    assert_eq!(no_term["notes"]["p:body"]["status"], "shaken");
}

#[test]
fn voice_unconscious_want_and_dangling_safety() {
    // Voice with knows=own warns when speaking of an unconscious want or another's secret want.
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#"
:: c:mira [Char committed] {"name":"Mira"}
:: v:mira [Voice committed] {"name":"Mira","char_id":"c:mira","person":"first","tense":"past"}
:: w:approval [Want committed] {"owner":"c:mira","text":"Win her uncle's approval","valid_from_story":1}
believes(c:mira, w:approval, unaware) ^blind [committed] {"acquisition":"initial","valid_from_story":1}
says(v:mira, w:approval, asserts) ^slip [committed] {"t_page":2,"t_story":2,"words":"I only want his praise."}
:: f:alibi [Fact committed] {"text":"Tom was at the docks"}
reader_knows(f:alibi, 4, reliable) ^r_alibi [committed] {}
:: x:docks [Expectation committed] {"target":"f:alibi","text":"Tom is innocent","because_of":["f:alibi"]}
"#,
        ),
    ]);
    let checked = dir.ikb(&["check", "--json"]).exits(0).json();
    assert!(checked["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w["code"] == "voice-out-of-knowledge" && w["subject_id"] == "^slip"));
    let exp = dir
        .ikb(&["slice", "expectations", "f:alibi", "--json"])
        .exits(0)
        .json();
    assert_eq!(exp["notes"]["x:docks"]["page"], 4);

    // Dangling refs and from-cycles never panic in slices.
    let broken = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#"
:: c:a [Char committed] {"name":"A"}
:: w1 [Want committed] {"owner":"c:a","from":"w2","text":"One"}
:: w2 [Want committed] {"owner":"c:a","from":"w1","text":"Two"}
:: w3 [Want committed] {"owner":"c:missing","for":"c:missing","from":"w:missing","text":"Three"}
:: x:broken [Expectation committed] {"target":"f:missing","text":"Guess","because_of":["e:missing"]}
"#,
        ),
    ]);
    broken.ikb(&["check"]).exits(2);
    let cyc = broken
        .ikb(&["slice", "wants", "w1", "--json"])
        .exits(0)
        .json();
    assert_eq!(cyc["order"], serde_json::json!(["w1", "w2"]));
    broken.ikb(&["slice", "wants", "w3", "--json"]).exits(0);
    broken
        .ikb(&["slice", "expectations", "x:broken", "--json"])
        .exits(0);
}

#[test]
fn secret_want_denied_expected_and_revealed() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story.ikb",
            r#"
:: bo [Char committed] {"name":"Bo"}
:: ann [Char committed] {"name":"Ann"}
:: v:bo [Voice committed] {"name":"Bo","char_id":"bo","person":"first","tense":"past"}
:: v:ann [Voice committed] {"name":"Ann","char_id":"ann","person":"first","tense":"past"}
:: lamp [Want committed] {"owner":"bo","text":"The keeper's job","visibility":"secret","valid_from_story":1}
says(bo, lamp, denies) ^deny [committed] {"t_page":2,"t_story":2,"words":"I'm only here on holiday."}
says(v:bo, lamp, asserts) ^own_thought [committed] {"t_page":3,"t_story":3,"words":"I came for the lamp."}
says(v:ann, lamp, asserts) ^ann_leak [committed] {"t_page":4,"t_story":4,"words":"He wants the keeper's job."}
:: holiday [Expectation committed] {"target":"lamp","text":"He is only here on holiday","outcome":"overturned","because_of":["^deny"]}
:: job_guess [Expectation committed] {"target":"lamp","because_of":["^own_thought"]}
reader_knows(lamp, 10, reliable) ^reveal [committed] {"valid_from_story":10}
believes(ann, lamp, knows_true) ^ann_learns [committed] {"acquisition":"told_by","valid_from_page":10,"valid_from_story":10}
"#,
        ),
    ]);
    // Bo's own knows=own voice can speak of his secret want without warning; Ann's cannot.
    let checked = dir.ikb(&["check", "--json"]).exits(0).json();
    let voice_warns: Vec<_> = checked["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["code"] == "voice-out-of-knowledge")
        .map(|w| w["subject_id"].as_str().unwrap())
        .collect();
    assert_eq!(voice_warns, vec!["^ann_leak"]);

    // `wants` shows Bo's denial judged as a lie and Ann's later belief.
    let wants = dir
        .ikb(&["slice", "wants", "lamp", "--json"])
        .exits(0)
        .json();
    assert_eq!(wants["notes"]["^deny"]["verdict"], "lie");
    assert_eq!(wants["notes"]["^deny"]["how"], "denies");
    assert_eq!(wants["notes"]["^ann_learns"]["state"], "knows_true");

    // `voice` judges Bo's denial of his own want a lie without an extra belief.
    let voice = dir.ikb(&["slice", "voice", "bo", "--json"]).exits(0).json();
    assert_eq!(voice["notes"]["^deny"]["verdict"], "lie");

    // `expectations` accepts a Want as target, finds its reader_knows reveal, and filters later beliefs.
    let exp = dir
        .ikb(&["slice", "expectations", "lamp", "--json"])
        .exits(0)
        .json();
    assert_eq!(exp["notes"]["holiday"]["outcome"], "overturned");
    assert_eq!(exp["notes"]["holiday"]["page"], 2);
    assert_eq!(exp["notes"]["job_guess"]["outcome"], "confirmed");
    assert_eq!(exp["notes"]["^reveal"]["turn"], "lamp");
    assert_eq!(exp["notes"]["^reveal"]["page"], 10);
    assert!(exp["notes"].get("^ann_learns").is_none());
}

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_records() {
    let mut story = String::new();
    for i in 0..5000 {
        writeln!(
            story,
            r#":: c{i} [Char committed] {{"name":"Lee"}}
:: w{i} [Want committed] {{"owner":"c{i}","text":"The house"}}
:: e{i} [Event committed] {{"summary":"Auction","t_page":{i}}}
:: f{i} [Fact committed] {{"text":"The bank owns it"}}
:: x{i} [Expectation committed] {{"target":"f{i}","because_of":["e{i}"]}}
e{i} -needs-> f{i} ^need{i} [committed] {{}}
e{i} -grants-> w{i} ^grant{i} [committed] {{}}
e{i} -caused_by-> w{i} ^cause{i} [committed] {{}}
e{i} -foreshadows-> f{i} ^hint{i} [committed] {{}}
reader_knows(f{i}, 5001, reliable) ^turn{i} [committed] {{}}"#
        )
        .unwrap();
    }
    assert_eq!(story.lines().count(), 50000);
    let dir = Dir::new(&[("iceberg.toml", ""), ("story.ikb", &story)]);
    for args in [
        &["check"][..],
        &["slice", "wants", "--json"],
        &["slice", "wants", "w4999", "--json"],
        &["slice", "expectations", "f4999", "--json"],
        &["slice", "needs", "e4999", "--json"],
        &["slice", "without", "w4999", "--json"],
    ] {
        let start = Instant::now();
        let result = dir.ikb(args).exits(0);
        eprintln!("{args:?} {:?}", start.elapsed());
        if args[0] == "slice" {
            assert!(!result.json()["notes"].as_object().unwrap().is_empty());
        }
    }
}
