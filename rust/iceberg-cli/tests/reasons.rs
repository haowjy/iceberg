mod common;

use common::Dir;
use std::fmt::Write;
use std::time::Instant;

#[test]
#[ignore = "time the release binary with --ignored --nocapture"]
fn fifty_thousand_records() {
    let mut story = String::new();
    for n in 0..5_000 {
        writeln!(
            story,
            r#":: a{n} [Fact committed] {{"text":"The key"}}
:: b{n} [Fact committed] {{"text":"An empty hour"}}
:: c{n} [Fact committed] {{"text":"He escaped"}}
:: d{n} [Char committed] {{"name":"Fry"}}
:: e{n} [Fact committed] {{"text":"A faulty clock"}}
c{n} -depends_on-> a{n} ^step{n} [committed] {{"props":{{"and":["b{n}"],"ground":"Only before noon"}}}}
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
