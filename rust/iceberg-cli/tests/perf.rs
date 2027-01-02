//! Ignored 50k-record timing benchmarks consolidated in one integration binary.
//! Run with: `cargo test --release --manifest-path rust/Cargo.toml --test perf -- --ignored --nocapture`
mod common;
use common::Dir;
use serde_json::json;
use std::fmt::Write;
use std::time::Instant;

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_reasons() {
    let mut story = String::new();
    for n in 0..5_000 {
        writeln!(
            story,
            r#":: a{n} [Fact committed] {{"text":"The key"}}
:: b{n} [Fact committed] {{"text":"An empty hour"}}
:: c{n} [Fact committed] {{"text":"He escaped"}}
:: d{n} [Char committed] {{"name":"Fry"}}
:: e{n} [Fact committed] {{"text":"A faulty clock"}}
c{n} -depends_on-> a{n} + b{n} ^step{n} [committed] {{"props":{{"ground":"Only before noon"}}}}
e{n} -counts_against-> ^step{n} ^doubt{n} [committed] {{}}
says(d{n},^step{n},denies) ^no{n} [committed] {{}}
:: p{n} [Problem committed] {{"text":"How?","on":["c{n}"]}}
:: q{n} [Problem committed] {{"text":"When?","on":["b{n}"]}}"#
        )
        .unwrap();
    }
    assert_eq!(story.lines().count(), 50_000);
    let dir = Dir::new(&[("iceberg.toml", ""), ("escape.ikb", &story)]);
    for args in [
        &["check"][..],
        &["slice", "without", "b0", "--json"],
        &["slice", "problems", "--json"],
        &["slice", "trace_back", "c0", "--json"],
        &["slice", "trace_forward", "b0", "--json"],
    ] {
        let start = Instant::now();
        let answer = dir.ikb(args).exits(0);
        eprintln!("{args:?} {:?}", start.elapsed());
        match args.get(1) {
            Some(&"without") => assert_eq!(answer.json()["notes"]["c0"]["status"], "falls"),
            Some(&"problems") => assert_eq!(answer.json()["totals"]["shared_causes"], 5000),
            Some(_) => assert!(answer.stdout.contains("^doubt0")),
            None => {}
        }
    }
}

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_schemes() {
    let mut story = String::from(
        r#":: s [Scheme committed] {"name":"Watch","roles":["guard"],"steps":[{"name":"arrive"},{"name":"leave","by":"guard"}]}
:: c [Char committed] {"name":"Kim"}
plays(c,s,guard) ^guard [committed] {}
:: p [Part committed] {"summary":"The watch","from_page":0}
"#,
    );
    for i in 0..24_998 {
        let act = if i % 2 == 0 { "arrive" } else { "leave" };
        writeln!(
            story,
            r#":: e{i} [Event committed] {{"summary":"{act}","actors":["c"],"t_page":{i}}}
plays(e{i},s,{act}) ^p{i} [committed] {{}}"#
        )
        .unwrap();
    }
    assert_eq!(story.lines().count(), 50_000);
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
            assert_eq!(line["steps"][1]["plays"].as_array().unwrap().len(), 12_499);
        }
    }
}

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_reading() {
    let mut story = String::new();
    for i in 0..5_000 {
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
    assert_eq!(story.lines().count(), 50_000);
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

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_parallels() {
    let mut book = String::new();
    for n in 0..5_000 {
        writeln!(book, r#":: a{n} [Char committed] {{"name":"Mae"}}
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
            "without" => assert_eq!(report["order"], json!(["p0", "q0", "^line0", "par:last0"])),
            "trace_forward" => assert_eq!(report["order"], json!(["p0", "q0"])),
            "--json" => assert_eq!(report["edit_notes"][0]["counterparts"], json!(["q0"])),
            _ => assert_eq!(report["warning_count"], 0),
        }
    }
}

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_joins() {
    let mut story = String::new();
    for i in 0..5_000 {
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
        )
        .unwrap();
    }
    assert_eq!(story.lines().count(), 50_000);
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
