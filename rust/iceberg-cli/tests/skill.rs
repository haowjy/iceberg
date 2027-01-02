//! The guide that `ikb skill show` prints: its commands run, its examples check, and every repair in errors.md works.
mod common;
use common::Dir;
use iceberg_core::{CODES, ERRORS_MD, SCHEMA_MD};
use std::collections::{BTreeMap, BTreeSet};

const MAIN: &str = include_str!("../skills/SKILL.md");
const ERRORS: &str = ERRORS_MD;
const SCHEMA: &str = SCHEMA_MD;

fn blocks<'a>(text: &'a str, lang: &str) -> Vec<&'a str> {
    let tag = format!("```{lang}");
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(pos) = rest.find(&tag) {
        let after = &rest[pos + tag.len()..];
        let body_start = if let Some(s) = after.strip_prefix("\r\n") {
            s
        } else if let Some(s) = after.strip_prefix('\n') {
            s
        } else {
            rest = after;
            continue;
        };
        let (body, tail) = body_start.split_once("```").unwrap();
        out.push(body);
        rest = tail;
    }
    out
}

/// The text under each `##` heading of errors.md, by rule.
fn sections() -> BTreeMap<&'static str, &'static str> {
    let parts = ERRORS.split("\n## ").skip(1);
    parts
        .map(|part| part.split_once('\n').unwrap())
        .map(|(title, body)| (title.trim().trim_matches('`'), body))
        .collect()
}

#[test]
fn every_rule_and_code_has_an_entry_and_no_other() {
    let mut rules: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for code in CODES {
        rules.entry(code.rule).or_default().insert(code.code);
    }
    let sections = sections();
    assert_eq!(
        sections.keys().collect::<Vec<_>>(),
        rules.keys().collect::<Vec<_>>()
    );
    for (rule, codes) in rules {
        for code in codes {
            assert!(
                sections[rule].contains(&format!("`{code}`")),
                "{rule} does not name {code}"
            );
        }
    }
}

const MURDER: &str =
    r#":: e:murder [Event committed] {"summary":"Bo dies","t_story":4,"kills":["c:bo"]}"#;
const RITE: &str = r#":: k:blood [Constraint committed] {"name":"Blood price","statement":"Magic costs","layer":"diegetic","rigor":"hard","cost_or_consequence":"The caster loses something"}
:: e:rite [Event committed] {"summary":"Ann casts","actors":["c:ann"],"t_page":9}
"#;

/// Each rule, the committed lines, and the edit that breaks the rule.
fn breaks() -> Vec<(&'static str, String, &'static str)> {
    let given = [
        (
            "R1_DANGLING_REF",
            "",
            "c:bo -located_at-> p:attic ^bo_at [committed] {}",
        ),
        (
            "R6_EPISTEMIC_LEAK",
            "",
            r#"believes(c:ann, f:poison, knows_true) ^knows [committed] {"acquisition":"told_by"}"#,
        ),
        (
            "E1_TRUST_VIOLATION",
            "",
            r#":: f:cook [Fact committed] {"text":"The cook knew","provenance":"author_stated"}"#,
        ),
        (
            "R5_DEAD_ACTOR_ACTING",
            MURDER,
            r#":: e:wake [Event committed] {"summary":"The wake","t_story":5,"actors":["c:ann","c:bo"]}"#,
        ),
        (
            "R3_TEMPORAL_PARADOX",
            r#":: e:brew [Event committed] {"summary":"Bo brews the poison","t_story":5}"#,
            "e:toast -caused_by-> e:brew ^cause [committed] {}",
        ),
        (
            "R4_SPATIAL_CYCLE_AND_MULTI_LOC",
            "",
            r#"c:ann -located_at-> p:cellar ^ann_down [committed] {"valid_from_story":3}"#,
        ),
        (
            "R8_DUPLICATE_UNIQUE_CUSTODY",
            r#":: o:cup [Object committed] {"name":"Silver cup","unique":true}
c:bo -holds-> o:cup ^bo_cup [committed] {}"#,
            "c:ann -holds-> o:cup ^ann_cup [committed] {}",
        ),
        (
            "R7_STALE_DEPENDENCY",
            r#":: f:fear [Fact committed] {"text":"The guests fear the wine"}
f:fear -depends_on-> f:poison ^rests [committed] {}"#,
            r#":: f:clean [Fact committed] {"text":"The wine was clean","visibility":"secret","supersedes":"f:poison"}"#,
        ),
        (
            "R7_REOPENABLE_BRANCH",
            r#":: f:alibi [Fact committed] {"text":"Bo was away"}
:: t:wine [Thread committed] {"summary":"Who did it?","status":"blocked","closed_by":["f:alibi"]}"#,
            r#":: f:alibi [Fact rejected] {"text":"Bo was away","disposition_reason":"He lied"}"#,
        ),
        (
            "R7_UNRESOLVED_CONTRADICTION",
            r#":: f:clean_wine [Fact committed] {"text":"The wine was never poisoned"}"#,
            "f:clean_wine -refutes-> f:poison ^contradicts [committed] {}",
        ),
        (
            "R2_CAUSAL_CYCLE",
            r#":: e:brew [Event committed] {"summary":"Bo brews the poison"}
e:brew -caused_by-> e:toast ^back [committed] {}"#,
            "e:toast -caused_by-> e:brew ^cause [committed] {}",
        ),
        (
            "E4_KIND_IMMUTABILITY",
            r#":: bell [Object committed] {"name":"Bell"}"#,
            r#":: bell [Char committed] {"name":"Bell"}"#,
        ),
        (
            "E3_INVALID_INTERVAL",
            "",
            r#":: f:cold [Fact committed] {"text":"Cold","valid_from_story":5,"valid_until_story":2}"#,
        ),
        (
            "E2_INVALID_SPAN",
            "",
            r#":: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"spans":[{"doc_id":"ch01.md"}]}"#,
        ),
        (
            "R11_SPAN_QUOTE",
            "",
            r#":: e:toast [Event committed] {"summary":"Bo proposes a toast","t_page":3,"t_story":3,"spans":[{"doc_id":"ch01.md","quote":"Bo dropped the cup."}]}"#,
        ),
        (
            "F1_HARD_CONSTRAINT_BREACH",
            RITE,
            "e:rite -violates-> k:blood ^breaks [committed] {}",
        ),
        (
            "R10_INVARIANT_RETCON",
            "",
            r#":: f:born [Fact committed] {"text":"Ann was born at sea","mutability":"invariant"}"#,
        ),
        (
            "R10_DECAY_CHECK",
            r#":: f:drunk [Fact committed] {"text":"Bo is drunk","mutability":"evolving","valid_from_story":1,"decay_after_story":2}
f:drunk -about-> c:bo ^of_bo [committed] {}"#,
            r#":: e:dawn [Event committed] {"summary":"Bo rows home","t_story":9,"actors":["c:bo"]}"#,
        ),
        (
            "F2_EXCLUSIVE_CONTROL_CONFLICT",
            r#"c:bo -controls-> p:cellar ^bo_runs [committed] {"props":{"exclusive":true}}"#,
            r#"c:ann -controls-> p:cellar ^ann_runs [committed] {"props":{"exclusive":true}}"#,
        ),
        (
            "F3_DEAD_LEADER_OR_DISSOLVED_GROUP",
            r#":: g:guild [Group committed] {"name":"Vintners","leader_id":"c:bo"}"#,
            MURDER,
        ),
        (
            "R9_DUPLICATE_SUCCESSOR",
            r#":: f:bo_did_it [Fact committed] {"text":"Bo did it, for money","supersedes":"f:poison"}"#,
            r#":: f:cook_did_it [Fact committed] {"text":"The cook poisoned the wine","supersedes":"f:poison"}"#,
        ),
        (
            "R9_SUPERSESSION_CYCLE",
            r#":: f:first [Fact committed] {"text":"Early draft"}
:: f:second [Fact committed] {"text":"Later draft","supersedes":"f:first"}"#,
            r#":: f:first [Fact committed] {"text":"Early draft","supersedes":"f:second"}"#,
        ),
        (
            "R12_VOICE_KNOWLEDGE",
            r#":: v:nar [Voice committed] {"name":"Ann's telling","char_id":"c:ann"}"#,
            r#"says(v:nar, f:poison, asserts) ^nar_says [committed] {"words":"He poisoned the wine."}"#,
        ),
        (
            "R13_PART_PERSPECTIVE",
            r#":: part:ch1 [Part committed] {"summary":"The toast","from_page":3,"seen_by":"c:ann"}"#,
            r#":: e:alone [Event committed] {"summary":"Bo pours the wine","t_page":4,"actors":["c:bo"]}"#,
        ),
        (
            "R14_AGES",
            "",
            r#":: e:birthday [Event committed] {"summary":"Ann turns nine","t_story":2,"ages":{"c:ann":9}}"#,
        ),
    ];
    let mut breaks: Vec<_> = given
        .into_iter()
        .map(|(rule, setup, edit)| (rule, setup.to_string(), edit))
        .collect();
    breaks.push((
        "F4_UNFORESHADOWED_WAIVER",
        format!("{RITE}{}", r#":: f:loophole [Fact committed] {"text":"Royal blood is exempt"}"#),
        r#"e:rite -violates-> k:blood ^breaks [committed] {"props":{"waiver_ref":"f:loophole","cost_paid":true,"cost_note":"Her voice"}}"#,
    ));
    breaks
}

fn id(line: &str) -> Option<&str> {
    let mut words = line.split(' ');
    match line.strip_prefix(":: ") {
        Some(node) => node.split(' ').next(),
        None => words
            .find(|word| word.starts_with('^'))
            .filter(|_| !line.starts_with('#')),
    }
}

/// Put each line in place of the line with the same ID, or add it.
fn put(dir: &Dir, lines: &str) {
    let mut world: Vec<String> = dir.read("world.ikb").lines().map(str::to_string).collect();
    for line in lines.lines().filter(|line| id(line).is_some()) {
        match world.iter().position(|old| id(old) == id(line)) {
            Some(at) => world[at] = line.into(),
            None => world.push(line.into()),
        }
    }
    dir.write("world.ikb", &(world.join("\n") + "\n"));
}

/// The story that the guide's shell blocks build on.
fn opening() -> String {
    let all = blocks(MAIN, "bash");
    let block = all.iter().find(|b| b.contains("> world.ikb")).unwrap();
    let lines: Vec<&str> = block.lines().collect();
    let start = lines.iter().position(|l| l.ends_with("<<'IKB'")).unwrap() + 1;
    let end = lines[start..].iter().position(|l| *l == "IKB").unwrap() + start;
    lines[start..end].join("\n") + "\n"
}

#[test]
fn each_repair_clears_its_rule() {
    let sections = sections();
    let breaks = breaks();
    let covered: BTreeSet<_> = breaks.iter().map(|(rule, ..)| *rule).collect();
    assert_eq!(covered, sections.keys().copied().collect());
    for (rule, setup, edit) in breaks {
        let dir = Dir::new(&[
            ("world.ikb", &opening()),
            ("ch01.md", "Bo raised the cup.\n"),
        ]);
        let quoted = format!("\"{rule}\"");
        put(&dir, &setup);
        dir.commit();
        dir.ikb(&["check", "--json"]).exits(0).lacks(&quoted);
        put(&dir, edit);
        dir.ikb(&["check", "--json"]).has(&quoted);
        let [repair] = blocks(sections[rule], "ikb")[..] else {
            panic!("{rule} shows one repair")
        };
        put(&dir, repair);
        dir.ikb(&["check", "--json"]).exits(0).lacks(&quoted);
    }
}

#[test]
#[cfg(unix)]
fn every_command_in_the_guide_runs_in_order() {
    let dir = Dir::new(&[]);
    for block in blocks(MAIN, "bash") {
        let done = dir.bash(block);
        assert_eq!(done.code, 0, "{block}\n{}", done.text);
    }
}

#[test]
fn the_schema_examples_check() {
    let [records] = blocks(SCHEMA, "dsl")[..] else {
        panic!("one block of records")
    };
    let [directives] = blocks(SCHEMA, "text")[..] else {
        panic!("one block of directives")
    };
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("story.ikb", records),
        ("ch01.md", "It smelled of almonds.\n"),
    ]);
    dir.ikb(&["check"]).exits(0);
    let parsed = iceberg_core::parse_dsl_files(&[(
        "story/ch03.md".into(),
        format!("<!-- ikb\n{directives}\n-->\n"),
    )]);
    assert!(
        parsed.errors.is_empty() && parsed.allows.len() == 1,
        "{:?}",
        parsed.errors
    );
}

#[test]
fn skill_show_filters_schema_and_errors() {
    let dir = Dir::new(&[]);

    // Full pages still work
    dir.ikb(&["skill", "show"])
        .exits(0)
        .has("# Iceberg CLI Mechanics");
    dir.ikb(&["skill", "show", "schema"])
        .exits(0)
        .has("## Relations");
    dir.ikb(&["skill", "show", "errors"])
        .exits(0)
        .has("## `R1_DANGLING_REF`");

    // Filtered schema lookup
    let event = dir.ikb(&["skill", "show", "schema", "Event"]).exits(0);
    event
        .has("| `Event` |")
        .has("`track`:")
        .lacks("| `Char` |")
        .lacks("## Relations");

    let directives = dir.ikb(&["skill", "show", "schema", "directives"]).exits(0);
    directives.has("@allow");

    // Filtered error lookup by rule ID and by diagnostic code
    let by_rule = dir
        .ikb(&["skill", "show", "errors", "R6_EPISTEMIC_LEAK"])
        .exits(0);
    let by_code = dir
        .ikb(&["skill", "show", "errors", "epistemic-leak-secret"])
        .exits(0);
    assert_eq!(by_rule.stdout, by_code.stdout);
    by_code
        .has("## `R6_EPISTEMIC_LEAK`")
        .lacks("## `R1_DANGLING_REF`");

    // JSON mode works with filters
    let as_json = dir
        .ikb(&["skill", "show", "errors", "epistemic-leak-secret", "--json"])
        .exits(0)
        .json();
    assert_eq!(as_json["ok"], true);
    assert!(as_json["content"]
        .as_str()
        .unwrap()
        .starts_with("## `R6_EPISTEMIC_LEAK`"));

    // Unknown filters exit 1 with valid options
    dir.ikb(&["skill", "show", "schema", "NotAKind"])
        .exits(1)
        .has("valid options:")
        .has("Event");
    dir.ikb(&["skill", "show", "errors", "not-a-code"])
        .exits(1)
        .has("valid options:")
        .has("R6_EPISTEMIC_LEAK");
    dir.ikb(&["skill", "show", "main", "Event"]).exits(1);
}
