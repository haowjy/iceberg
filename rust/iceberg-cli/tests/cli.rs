//! Every command of the compiled program, on projects in temporary folders.
mod common;
use common::Dir;
use serde_json::json;

const WORLD: &str = r#"# People
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: f:poison [Fact committed] {"text":"Bo poisoned the wine","visibility":"secret"}
:: f:fear [Fact committed] {"text":"The guests fear the wine","visibility":"common"}
f:fear -depends_on-> f:poison ^rests [committed] {}
says(c:bo, f:poison, asserts) ^told [committed] {"private":true,"to":["c:ann"],"words":"Do not drink."}
believes(c:ann, f:poison, knows_true) ^knows [committed] {"acquisition":"told_by","delivery_id":"^told"}
"#;
const HALL: &str = "# The hall\n\n```ikb\n:: p:hall [Place committed] {\"name\":\"Hall\"}\n\
                    c:ann -located_at-> p:hall ^at [committed] {}\n```\n";
const CHAPTER: &str = "# One\n\nBo raised the cup.\n\nAnn saw the cook flinch.\n";
const TOAST: &str = concat!(
    r#":: e:toast [Event committed] {"summary":"A toast","t_page":1,"actors":["c:bo"],"#,
    r#""spans":[{"doc_id":"story/ch01.md","quote":"Bo raised the cup."}]}"#,
    "\n"
);

fn project() -> Dir {
    Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", WORLD),
        ("kb/hall.md", HALL),
        ("story/ch01.md", CHAPTER),
        ("kb/events.ikb", TOAST),
    ])
}

fn committed() -> Dir {
    let dir = project();
    dir.commit();
    dir
}

// --- finding the project ---------------------------------------------------

#[test]
fn a_folder_with_a_config_of_its_own_is_another_project() {
    let dir = project();
    let inside = dir
        .command(&["check"])
        .current_dir(dir.path("story"))
        .output();
    assert!(inside.unwrap().status.success());
    dir.write(
        "other/iceberg.toml",
        "pack = \"core\"\nexclude = [\"old\", \"*.draft.ikb\"]\n",
    );
    for name in [
        "other/world.ikb",
        "other/old/world.ikb",
        "other/a.draft.ikb",
    ] {
        dir.write(name, WORLD);
    }
    dir.ikb(&["check"]).exits(0);
    let found = dir
        .ikb(&["check", "--root", "other", "--json"])
        .exits(0)
        .json();
    assert_eq!(
        (&found["pack"], &found["files"], &found["records"]),
        (&json!("core"), &json!(1), &json!(7))
    );
    dir.write("other/iceberg.toml", "pak = \"core\"\n");
    dir.ikb(&["check", "--root", "other"]).exits(1).has("pak");
    dir.ikb(&["check", "--root", "nowhere"])
        .exits(1)
        .has("--root");
}

#[test]
fn lines_that_cannot_be_read_come_first_and_stop_every_read() {
    let dir = project();
    let more = "nonsense\n:: c:ann [Char committed] {\"name\":\"Annie\"}\nc:bo -holds-> o:cup ^cup [committed] {}\n";
    dir.write("kb/more.ikb", more);
    let out = dir.ikb(&["check"]).exits(2).text;
    let lines: Vec<_> = out.lines().collect();
    assert!(
        lines[0].starts_with("kb/more.ikb:1: error [record-invalid]: ") && lines[0].contains(" — "),
        "{out}"
    );
    assert!(
        lines[1].starts_with("kb/more.ikb:2: error [id-in-two-maps]: ")
            && lines[1].contains("world.ikb:2")
    );
    assert!(lines[2].starts_with("kb/more.ikb:3: error [ref-missing]: "));
    let rows = dir.ikb(&["check", "--format", "json"]).json();
    assert_eq!(rows["diagnostics"][1]["line"], 2);
    dir.ikb(&["check", "--format", "md"])
        .exits(2)
        .has("- `kb/more.ikb:3` **ref-missing**");
    dir.ikb(&["pov", "c:ann", "--json"])
        .exits(2)
        .has("cannot be read")
        .lacks("kb/more.ikb")
        .lacks("Annie")
        .lacks("poisoned");
    for read in [
        &["find", "wine"][..],
        &["render"],
        &["warnings"],
        &["passage", "story/ch01.md"],
    ] {
        dir.ikb(read)
            .exits(2)
            .has("kb/more.ikb:1")
            .lacks("poisoned");
    }
}

#[test]
fn a_bad_command_line_exits_1_and_says_what_is_valid() {
    let dir = project();
    for (args, option) in [
        (&["node", "c:x"][..], "pov"),
        (&["slice", "nothing"], "readiness"),
        (&["mermaid", "--view", "pie"], "causal"),
        (&["find", "x", "--kind", "Person"], "Char"),
        (&["skill", "show", "nope"], "errors"),
    ] {
        let payload = dir.ikb(&[args, &["--json"]].concat()).exits(1).json();
        assert!(
            payload["valid_options"]
                .as_array()
                .unwrap()
                .contains(&json!(option)),
            "{payload}"
        );
        let told = dir.ikb(args).exits(1);
        assert_eq!(told.stdout, "");
        told.has(&format!("error: {}", payload["advice"].as_str().unwrap()))
            .has(option);
    }
    dir.ikb(&["recall", "c:nobody"])
        .exits(1)
        .has("NOT_FOUND_OR_HIDDEN");
    dir.ikb(&["pov", "--help"])
        .exits(0)
        .has("Story-time cutoff (fabula)")
        .has("Page cutoff (syuzhet)");
    dir.ikb(&["--version"]).exits(0);
}

// --- git -------------------------------------------------------------------

#[test]
#[cfg(unix)]
fn disk_and_git_skip_links_and_excluded_folders() {
    let dir = project();
    dir.write("iceberg.toml", "exclude = [\"*/drafts/\"]");
    dir.write("kb/drafts/bad.ikb", "broken");
    std::os::unix::fs::symlink("world.ikb", dir.path("alias.ikb")).unwrap();
    dir.commit();
    // A hook sets variables like these for its own repository.
    let mut check = dir.command(&["check", "--json", "--base", "HEAD"]);
    let done = check
        .env("GIT_COMMON_DIR", "other")
        .env("GIT_INDEX_FILE", "x")
        .output()
        .unwrap();
    let found: serde_json::Value = serde_json::from_slice(&done.stdout).unwrap();
    assert_eq!(
        (&found["ok"], &found["base"]["unread_lines"]),
        (&json!(true), &json!(0)),
        "{found}"
    );
}

#[test]
fn a_rewrite_reaches_speech_delivery_and_direct_effects_only() {
    let story = include_str!("../../../tests/ideas/56-pink.md");
    let dir = Dir::new(&[("iceberg.toml", ""), ("scene.md", story)]);
    dir.commit();
    dir.edit("scene.md", "shift is cancelled", "shift starts at six");
    let answer = dir.ikb(&["check", "--json"]).exits(0).json();
    let warnings = answer["diagnostics"].as_array().unwrap();
    assert_eq!(warnings.len(), 5);
    for id in ["^line", "^notice", "^read", "^reason", "leave"] {
        assert!(
            warnings.iter().any(|d| d["subject_id"] == id),
            "{id}: {warnings:?}"
        );
    }
}

#[test]
fn ripple_and_trust_against_a_commit() {
    let dir = committed();
    dir.ikb(&["check"]).exits(0).has("compared with HEAD (");
    let opened = r#"The cook did it","visibility":"local""#;
    dir.edit(
        "world.ikb",
        r#"Bo poisoned the wine","visibility":"secret""#,
        opened,
    );
    dir.ikb(&["check"])
        .exits(2)
        .has("world.ikb:4: error [visibility-lowered]")
        .has("world.ikb:5: warning [stale-dependent]")
        .has("world.ikb:8: warning [stale-belief]");
    dir.ikb(&["check", "--as", "author"])
        .exits(0)
        .has("stale-belief")
        .lacks("visibility-lowered");
    let by_env = dir
        .command(&["check"])
        .env("IKB_TRUST_MODE", "author")
        .output()
        .unwrap();
    assert!(by_env.status.success());
    dir.ikb(&["check", "--as", "author", "--format", "md"])
        .has("## Ripple");
    let skipped = "no base revision: ripple and trust-delta checks skipped";
    dir.ikb(&["check", "--no-base"])
        .exits(0)
        .lacks("stale")
        .has(skipped);
    dir.commit();
    dir.ikb(&["check"]).exits(0).lacks("stale");
    dir.ikb(&["check", "--base", "HEAD~1", "--as", "author"])
        .exits(0)
        .has("stale-belief");
    dir.ikb(&["check", "--base", "nowhere"])
        .exits(1)
        .has("--no-base");
}

#[test]
fn a_project_below_the_top_of_a_repo_is_compared_with_its_own_folder() {
    let dir = Dir::new(&[
        ("novel é/iceberg.toml", ""),
        ("novel é/world.ikb", WORLD),
        ("bad.ikb", "broken"),
    ]);
    dir.git(&["init", "-q"]);
    dir.ikb(&["check", "--root", "novel é"])
        .exits(0)
        .has("no base revision");
    dir.commit();
    dir.edit(
        "novel é/world.ikb",
        r#""name":"Bo""#,
        r#""name":"Bo","provenance":"author_stated""#,
    );
    dir.ikb(&["check", "--root", "novel é"])
        .exits(2)
        .has("provenance-above-ceiling");
}

#[test]
fn removing_what_the_author_stated_needs_the_author() {
    let dir = project();
    let law = ":: k:law [Constraint committed] {\"name\":\"n\",\"statement\":\"s\",\"provenance\":\"author_stated\"}\n";
    dir.write("law.ikb", law);
    dir.commit();
    std::fs::remove_file(dir.path("law.ikb")).unwrap();
    dir.ikb(&["check"])
        .exits(2)
        .has("k:law: error [protected-record-removed]");
    dir.ikb(&["check", "--as", "author"]).exits(0);
}

// --- warnings and @allow ---------------------------------------------------

#[test]
fn a_warning_is_suppressed_until_a_record_it_names_changes() {
    let dir = committed();
    dir.edit("world.ikb", "Bo poisoned the wine", "Bo drugged the wine");
    let out = dir.ikb(&["warnings"]).exits(0).text;
    let line = out
        .lines()
        .find(|l| l.contains("@allow(stale-dependent, target=f:fear"))
        .unwrap();
    let allow = line.split_once("to suppress it: ").unwrap().1;
    assert!(
        allow.contains("refs=[f:poison]") && allow.contains("by=agent"),
        "{allow}"
    );
    dir.append("world.ikb", &(allow.replace('…', "SECRETREASON") + "\n"));
    dir.ikb(&["check"])
        .exits(0)
        .lacks("world.ikb:5: warning [stale-dependent]")
        .has("world.ikb:7: warning [stale-dependent]")
        .lacks("SECRETREASON")
        .has("1 suppressed");
    dir.ikb(&["check", "--include-suppressed"])
        .has("SECRETREASON");
    dir.ikb(&["check", "--include-suppressed", "--format", "md"])
        .has("## Suppressed warnings");
    dir.ikb(&["warnings", "--suppressed"])
        .exits(0)
        .has("world.ikb:9: allowed [stale-dependent] on f:fear by agent (hash=")
        .has("SECRETREASON");
    // Formatting is not a change to a record.
    dir.ikb(&["fmt"]).exits(0);
    dir.ikb(&["check"]).has("1 suppressed");
    for view in ["text", "json", "md"] {
        dir.ikb(&["pov", "c:ann", "--format", view])
            .exits(0)
            .lacks("SECRETREASON")
            .lacks("@allow");
    }
    dir.edit("world.ikb", "drugged", "salted");
    dir.ikb(&["check"])
        .exits(0)
        .has("world.ikb:9: warning [suppression-stale]")
        .has("[stale-dependent]");
}

#[test]
fn an_error_cannot_be_suppressed() {
    let dir = project();
    let allow = "c:bo -holds-> o:cup ^cup [committed] {}\n\
                 @allow(ref-missing, target=^cup, hash=00000000, by=author, reason=\"later\")\n";
    dir.write("allow.ikb", allow);
    dir.ikb(&["check"])
        .exits(2)
        .has("allow.ikb:1: error [ref-missing]")
        .has("allow.ikb:2: error [cannot-suppress-error]");
}

// --- symlinks and manuscript immutability ----------------------------------

#[test]
#[cfg(unix)]
fn fmt_and_render_write_through_no_link() {
    let dir = project();
    let link = |target: &str, name: &str| {
        std::os::unix::fs::symlink(dir.path(target), dir.path(name)).unwrap()
    };
    link("story/ch01.md", "story/ch02.md");
    link("world.ikb", "kb/link.ikb");
    dir.ikb(&["fmt", "kb/link.ikb"]).exits(1);
    dir.ikb(&["fmt", "story/ch02.md"]).exits(1);
    dir.ikb(&["passage", "story/ch02.md"]).exits(1);
    dir.ikb(&["prose", "story/ch02.md"]).exits(1);
    dir.ikb(&["render", "--out", "kb/link.ikb"]).exits(1);
    dir.ikb(&["fmt"]).exits(0);
    assert_eq!(dir.read("world.ikb"), WORLD);
    assert_eq!(dir.read("story/ch01.md"), CHAPTER);
}

#[test]
fn no_command_ever_modifies_a_markdown_chapter() {
    let ch = concat!(
        "# Chapter 1\r\n\r\n",
        "<!-- plain  comment -->\r\n",
        "<!-- IKB\r\n",
        "  :: e:cup   [Event committed]   {\"actors\": [\"c:ann\"], \"summary\": \"Ann sets down the cup\", \"t_page\": 1}\r\n",
        "-->\r\n\r\n",
        "Ann  set down   the cup.\r\n",
    );
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", WORLD),
        ("story/ch01.md", ch),
    ]);
    dir.commit();

    let ok_cmds: &[&[&str]] = &[
        &["check"],
        &["check", "--format", "md"],
        &["check", "--json"],
        &["warnings"],
        &["fmt"],
        &["passage", "story/ch01.md"],
        &["passage", "story/ch01.md:8"],
        &["prose", "story/ch01.md"],
        &["pov", "c:ann"],
        &["find", "cup"],
        &["recall", "e:cup"],
        &["slice", "relations", "e:cup"],
        &["mermaid"],
        &["render"],
    ];
    for args in ok_cmds {
        dir.ikb(args).exits(0);
        assert_eq!(
            std::fs::read(dir.path("story/ch01.md")).unwrap(),
            ch.as_bytes(),
            "command {args:?} modified story/ch01.md"
        );
    }
    // Formatting a Markdown file directly or rendering over an existing chapter is refused.
    dir.ikb(&["fmt", "story/ch01.md"]).exits(1);
    dir.ikb(&["render", "--out", "story/ch01.md"]).exits(1);
    assert_eq!(
        std::fs::read(dir.path("story/ch01.md")).unwrap(),
        ch.as_bytes()
    );
}

// --- fmt -------------------------------------------------------------------

#[test]
fn fmt_keeps_comments_directives_and_what_records_say() {
    let dir = project();
    let allow = "@allow(stale-belief, target=k:law,   hash=00000000, by=author, reason=\"x\")";
    let messy = format!(
        "{allow}\r\n# Rules\r\n\r\n:: k:law  [Constraint committed]  {{\"statement\": \"s\", \"name\": \"é\", \
         \"tags\": [\"b\", \"a\"]}}\r\nsignal( \"a, b\" , - , 0.80) ^s   [committed] {{\"t_page\": 3}}"
    );
    dir.write("messy.ikb", &messy);
    dir.ikb(&["fmt", "messy.ikb", "--check"])
        .exits(2)
        .has("Would format messy.ikb");
    assert_eq!(dir.read("messy.ikb"), messy);
    dir.ikb(&["fmt", "messy.ikb"]).exits(0);
    let law = r#":: k:law [Constraint committed] {"name":"é","statement":"s","tags":["b","a"]}"#;
    let signal = r#"signal("a, b", -, 0.8) ^s [committed] {"t_page":3}"#;
    assert_eq!(
        dir.read("messy.ikb"),
        format!("{allow}\n# Rules\n\n{law}\n{signal}\n")
    );
    dir.ikb(&["fmt"]).exits(0);
    dir.ikb(&["fmt", "--check"]).exits(0);
    // One line that cannot be read stops it before any file is written.
    dir.write("a.ikb", ":: c:cy  [Char committed] {\"name\":\"Cy\"}\n");
    dir.write("messy.ikb", "x\n");
    dir.ikb(&["fmt"]).exits(2).has("messy.ikb:1");
    assert!(dir.read("a.ikb").contains("c:cy  ["));
}

// --- reads -----------------------------------------------------------------

#[test]
fn a_view_shows_only_what_its_character_knows() {
    let dir = project();
    let bo = dir.ikb(&["pov", "c:bo", "--format", "md"]).exits(0);
    bo.has("# What Bo may know")
        .has("**The guests fear the wine**")
        .lacks("poison");
    dir.ikb(&[
        "pov", "c:ann", "--place", "p:hall", "--chars", "c:bo", "--format", "md",
    ])
    .exits(0)
    .has("Ann (certain): Bo poisoned the wine (`^knows`)")
    .lacks("knows_true");
    dir.ikb(&["pov", "c:ann", "--json"])
        .exits(0)
        .has("certain")
        .lacks("knows_true");
    let near = dir
        .ikb(&[
            "pov",
            "c:ann",
            "--chars",
            "c:bo",
            "--limit",
            "2",
            "--detail",
            "names_only",
            "--json",
        ])
        .json();
    assert_eq!(
        (
            &near["budget"]["returned_records"],
            &near["budget"]["truncated"]
        ),
        (&json!(2), &json!(true))
    );
    dir.ikb(&["pov", "c:bo", "--chars", "c:ann"])
        .exits(1)
        .has("needs a place");
    dir.ikb(&[
        "slice",
        "relations",
        "f:fear",
        "--mode",
        "pov",
        "--pov",
        "c:bo",
    ])
    .exits(0)
    .lacks("poison");
}

#[test]
fn a_scene_is_complete_unless_explicitly_shortened() {
    let dir = project();
    let more: String = (1..=20).map(|i| format!(
        ":: e{i} [Event committed] {{\"summary\":\"Toast {i}\",\"actors\":[\"c:ann\"],\"location_id\":\"p:hall\",\"t_page\":{i}}}\n"
    )).collect();
    dir.write("more.ikb", &more);
    for scene in [["--place", "p:hall"], ["--chars", "c:bo"]] {
        let mut args = vec!["pov", "c:ann"];
        args.extend(scene);
        let out = dir.ikb(&[&args[..], &["--json"]].concat()).exits(0).json();
        assert!(out["budget"]["returned_records"].as_u64().unwrap() > 20);
        assert_eq!(out["budget"]["truncated"], false);
        for format in ["text", "md"] {
            dir.ikb(&[&args[..], &["--format", format]].concat())
                .exits(0)
                .has("Toast 20")
                .has("Toast 1")
                .has("poisoned");
            dir.ikb(&[&args[..], &["--format", format, "--limit", "2"]].concat())
                .exits(0)
                .has("Truncated");
        }
    }
}

#[test]
fn wrong_types_name_the_field() {
    let dir = project();
    for (kind, field, body) in [
        ("Char", "motive", r#"{"name":"Ron","motive":["hide"]}"#),
        ("Event", "actors", r#"{"summary":"Escape","actors":"Ron"}"#),
        ("Event", "t_page", r#"{"summary":"Escape","t_page":"one"}"#),
    ] {
        dir.write("bad.ikb", &format!(":: wrong [{kind} committed] {body}"));
        dir.ikb(&["check"]).exits(2).has(field).has("invalid type");
    }
}

#[test]
fn find_filters_and_pages() {
    let dir = project();
    let ids = |args: &[&str]| {
        let found = dir
            .ikb(&[&["find"], args, &["--json"]].concat())
            .exits(0)
            .json();
        let ids: Vec<_> = found["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["id"].clone())
            .collect();
        (json!(ids), found["truncated"] == true)
    };
    assert_eq!(
        ids(&["bo wine"]),
        (
            json!(["f:poison", "^told", "c:bo", "e:toast", "f:fear"]),
            false
        )
    );
    assert_eq!(
        ids(&["bo wine", "--limit", "1", "--offset", "1"]),
        (json!(["^told"]), true)
    );
    assert_eq!(
        ids(&["wine", "--kind", "Char", "--kind", "Event"]),
        (json!([]), false)
    );
    assert_eq!(
        ids(&["wine", "--mode", "pov", "--pov", "c:bo"]),
        (json!(["f:fear"]), false)
    );
    assert_eq!(
        ids(&["toast", "--mode", "reader", "--page", "0"]),
        (json!([]), false)
    );
    dir.ikb(&["find", "wine", "--limit", "0"])
        .exits(1)
        .has("limit must be positive");
    dir.ikb(&["find", "bo", "--limit", "1"])
        .exits(0)
        .has("--offset 1");
}

#[test]
fn recall_locates_the_plant_not_the_start_of_its_validity() {
    let dir = project();
    dir.write(
        "plant.ikb",
        r#":: clue [Event committed] {"summary":"A clue","t_page":2,"valid_from_page":6}
clue -foreshadows-> f:poison ^plant [committed] {}
"#,
    );
    dir.ikb(&["recall", "f:poison"])
        .exits(0)
        .has("planted by clue (page 2,");
}

#[test]
fn recall_and_slice_and_mermaid() {
    let dir = project();
    let plan = ":: t:cup [Thread committed] {\"summary\":\"Whose cup?\",\"commitment\":\"promised\",\"setup_event_id\":\"e:toast\"}\n\
                :: f:old [Fact shelved] {\"text\":\"An old idea\",\"disposition_reason\":\"later\"}\n";
    dir.write("plan.ikb", plan);
    dir.ikb(&["recall", "t:cup"])
        .exits(0)
        .has("planted by e:toast (page 1, via setup_event_id): A toast")
        .has("story/ch01.md:3 “Bo raised the cup.”");
    let reader_recall = dir
        .ikb(&[
            "recall",
            "e:toast",
            "--mode",
            "reader",
            "--page",
            "9",
            "--include-quotes",
            "--json",
        ])
        .exits(0)
        .json();
    let span = &reader_recall["spans"][0];
    assert_eq!(span["doc_id"], "story/ch01.md");
    assert_eq!(span["quote"], "Bo raised the cup.");
    assert!(span.get("live").is_none());
    assert!(span.get("line").is_none());
    assert!(span.get("start").is_none());
    assert!(span.get("end").is_none());
    dir.ikb(&["recall", "f:old"]).exits(0).has("An old idea");
    dir.ikb(&["recall", "f:old", "--mode", "reader", "--page", "9"])
        .exits(1);
    dir.ikb(&["slice", "open_setups"]).exits(0).has("t:cup");
    dir.ikb(&[
        "slice",
        "trace_forward",
        "f:poison",
        "--detail",
        "names_only",
    ])
    .exits(0)
    .has("f:fear");
    dir.ikb(&["slice", "what_knows"]).exits(1).has("char_id");
    dir.ikb(&["mermaid"])
        .exits(0)
        .has("flowchart LR")
        .has("Whose cup?");
    dir.ikb(&[
        "mermaid", "--center", "p:hall", "--hops", "1", "--limit", "1",
    ])
    .exits(0)
    .has("Truncated")
    .lacks("cup");
}

#[test]
fn span_quotes_checked_in_check_and_suppressible_with_allow() {
    let dir = project();
    // Moving the quote or changing line wrapping / whitespace stays clean.
    dir.write(
        "story/ch01.md",
        "Ünder a red sky.\r\n\r\nBo   raised\r\nthe cup.\r\n",
    );
    let ok = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(ok["warning_count"], 0);

    // Duplicate quote warns `span-quote-ambiguous` at the record's line and asks for a longer quote.
    dir.write(
        "story/ch01.md",
        "Bo raised the cup.\n\nBo raised the cup.\n",
    );
    let ambig = dir.ikb(&["check", "--json"]).exits(0).json();
    let d = &ambig["diagnostics"][0];
    assert_eq!(d["severity"], "warning");
    assert_eq!(d["rule_id"], "R11_SPAN_QUOTE");
    assert_eq!(d["code"], "span-quote-ambiguous");
    assert_eq!(d["file"], "kb/events.ikb");
    assert_eq!(d["line"], 1);
    assert!(d["advice"].as_str().unwrap().contains("longer quote"));

    // Missing quote warns `span-quote-missing` and `ikb warnings` produces a working `@allow`.
    dir.write("story/ch01.md", "Bo raised the glass.\n");
    let missing = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(missing["diagnostics"][0]["code"], "span-quote-missing");
    assert_eq!(missing["diagnostics"][0]["file"], "kb/events.ikb");
    assert_eq!(missing["diagnostics"][0]["line"], 1);

    let warn = dir.ikb(&["warnings", "--json"]).exits(0).json();
    let allow = warn["warnings"][0]["allow"]
        .as_str()
        .unwrap()
        .replace("…", "Intentionally revised");
    dir.append("kb/events.ikb", &format!("{allow}\n"));
    let quiet = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(quiet["warning_count"], 0);
    assert_eq!(quiet["suppressed_count"], 1);

    // Missing file warns `span-quote-missing` too (after removing the allow).
    dir.write("kb/events.ikb", TOAST);
    std::fs::remove_file(dir.path("story/ch01.md")).unwrap();
    let gone = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(gone["diagnostics"][0]["code"], "span-quote-missing");
}

#[test]
#[cfg(unix)]
fn quotes_are_looked_up_only_inside_the_project() {
    use std::os::unix::fs::symlink;
    let dir = Dir::new(&[
        ("book/iceberg.toml", ""),
        ("secret.md", "secret plans"),
        ("book/.hidden/x.md", "secret plans"),
    ]);
    symlink(dir.path("secret.md"), dir.path("book/link.md")).unwrap();
    symlink(dir.path(""), dir.path("book/dir")).unwrap();
    symlink(dir.path("book/.hidden/x.md"), dir.path("book/alias.md")).unwrap();
    let absolute = dir.path("secret.md").display().to_string();
    let escapes = [
        "../secret.md",
        &absolute,
        "link.md",
        "dir/secret.md",
        "sub/../../secret.md",
        ".hidden/x.md",
        "alias.md",
    ];
    for doc in escapes {
        let span = json!({"text": "x", "spans": [{"doc_id": doc, "quote": "secret pl4ns"}]});
        dir.write("book/a.ikb", &format!(":: f:x [Fact committed] {span}\n"));
        let found = dir.ikb(&["check", "--root", "book", "--json"]).exits(0);
        assert_eq!(
            found.json()["diagnostics"][0]["code"],
            "span-quote-missing",
            "{doc}"
        );
        found.lacks("secret plans");
        dir.ikb(&["render", "--root", "book"])
            .exits(0)
            .lacks("secret plans");
    }
}

#[test]
fn restricted_reads_are_unchanged_by_hidden_records() {
    let dir = project();
    for command in [["find", "wine"], ["slice", "open_setups"]] {
        let read = |view: &[&str]| {
            dir.ikb(&[&command[..], view, &["--json"]].concat())
                .exits(0)
                .json()
        };
        for view in [
            ["--mode", "reader", "--page", "1"],
            ["--mode", "pov", "--pov", "c:bo"],
        ] {
            let before = read(&view);
            dir.edit("world.ikb", "poisoned", "spiked");
            assert_eq!(read(&view), before);
            dir.edit("world.ikb", "spiked", "poisoned");
        }
    }
}

#[test]
fn render_links_and_quotes_every_source() {
    let dir = project();
    let page = dir.ikb(&["render"]).exits(0);
    let page = page
        .has("# Story notes")
        .has("[story/ch01.md](story/ch01.md)")
        .has("> Bo raised the cup.");
    assert!(
        page.text.contains("Bo poisoned the wine"),
        "it is the author's page"
    );
    dir.write("notes/old.md", "# Story notes\n\nMy draft\n");
    dir.ikb(&["render", "--out", "notes/story.md"])
        .exits(0)
        .has("Wrote notes/story.md");
    dir.ikb(&["render", "--out", "notes/story.md"]).exits(0);
    assert!(dir
        .read("notes/story.md")
        .contains("[story/ch01.md](../story/ch01.md)"));
    dir.ikb(&["render", "--out", "notes/old.md"]).exits(1);
    assert_eq!(dir.read("notes/old.md"), "# Story notes\n\nMy draft\n");
    dir.edit("notes/story.md", "Story notes", "My notes");
    dir.ikb(&["render", "--out", "notes/story.md"]).exits(1);
    assert!(dir.read("notes/story.md").starts_with("# My notes"));
}

// --- hidden records, passage, edit notes, prose, and zero-leak -------------

#[test]
fn hidden_records_attachment_case_code_containers_and_comments() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", WORLD),
        ("kb/hall.md", HALL),
        (
            "story/ch01.md",
            concat!(
                "# Chapter 1\r\n\r\n",
                "<!-- plain comment with a fence that must be ignored\r\n",
                "```ikb\r\n",
                "not valid dsl at all\r\n",
                "```\r\n",
                "-->\r\n",
                "<!-- IKB\r\n",
                ":: e:cup [Event committed] {\"summary\":\"Ann sets down the cup --\\u003e safely\",\"t_page\":1,\"actors\":[\"c:ann\"]}\r\n",
                "-->\r\n\r\n",
                "<!-- ikb\r\n",
                ":: f:chip [Fact committed] {\"text\":\"The rim is chipped\",\"visibility\":\"common\"}\r\n",
                "-->\r\n",
                "<!-- editorial note between comment and prose -->\r\n",
                "Ann set down the cup.\r\n\r\n",
                "<!-- ikb :: c:one [Char committed] {\"name\":\"One\"} --><!-- ikb :: c:two [Char committed] {\"name\":\"Two\"} -->\r\n",
                "Two characters.\r\n\r\n",
                "<!-- ikb :: c:dia [Char committed] {\"name\":\"Dia\"} -->\"Hello\"\r\n\r\n",
                "- ```md\r\n",
                "  <!-- ikb\r\n",
                "  :: c:code [Char committed] { \"name\" : \"Code\" }\r\n",
                "  -->\r\n",
                "  ```\r\n\r\n",
                "Before indented code.\r\n\r\n",
                "    <!-- indented literal -->\r\n\r\n",
                "`<!--\r\nmultiline code span\r\n-->`\r\n\r\n",
                "<!-- Ikb\r\n",
                ":: f:eof [Fact committed] {\"text\":\"No paragraph below\",\"visibility\":\"common\"}\r\n",
                "-->\r\n",
            ),
        ),
    ]);

    assert_eq!(dir.ikb(&["check", "--json"]).exits(0).json()["ok"], true);

    // Case-insensitive `<!-- IKB` attaches across blank lines; stacked comment attaches too (CRLF line 16).
    let cup = dir.ikb(&["recall", "e:cup", "--json"]).exits(0).json();
    assert_eq!(cup["label"], "Ann sets down the cup --> safely");
    assert_eq!(cup["spans"][0]["line"], 16);
    assert_eq!(cup["spans"][0]["quote"], "Ann set down the cup.");
    let chip = dir.ikb(&["recall", "f:chip", "--json"]).exits(0).json();
    assert_eq!(chip["spans"][0]["line"], 16);

    // Two comments on one line both attach to "Two characters." (line 19).
    let two = dir
        .ikb(&["passage", "story/ch01.md:19", "--json"])
        .exits(0)
        .json();
    assert_eq!(
        two["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["c:one", "c:two"]
    );

    // Valid dialogue right after a closing `-->` parses cleanly and stays visible prose (line 21).
    let dia = dir
        .ikb(&["passage", "story/ch01.md:21", "--json"])
        .exits(0)
        .json();
    assert_eq!(dia["preview"], "\"Hello\"");
    assert_eq!(dia["records"][0]["id"], "c:dia");

    // Literal code containers are never parsed as records and never stripped by `prose`.
    let all = dir
        .ikb(&["passage", "story/ch01.md", "--json"])
        .exits(0)
        .json();
    assert!(!all["records"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["id"] == "c:code"));
    let prose = dir.ikb(&["prose", "story/ch01.md"]).exits(0).stdout;
    assert!(prose.contains("<!-- indented literal -->"));
    assert!(prose.contains("`<!--\r\nmultiline code span\r\n-->`"));
    assert!(prose.contains(":: c:code"));
    assert!(prose.contains("\"Hello\""));
    assert!(!prose.contains("not valid dsl"));
    assert!(!prose.contains("editorial note"));

    // Comment at EOF with no paragraph after it stays valid and unattached.
    let eof = dir.ikb(&["recall", "f:eof", "--json"]).exits(0).json();
    assert_eq!(eof["spans"], json!([]));

    // Literal `-->` inside JSON fails on the real CRLF line (line 4) with `--\u003e` hint in advice.
    dir.write(
        "story/bad.md",
        "# Bad\r\n\r\n<!-- ikb\r\n:: f:bad [Fact committed] {\"text\":\"a --> b\"}\r\n-->\r\nText.\r\n",
    );
    let bad = dir.ikb(&["check", "--json"]).exits(2).json();
    assert_eq!(bad["diagnostics"][0]["file"], "story/bad.md");
    assert_eq!(bad["diagnostics"][0]["line"], 4);
    assert!(bad["diagnostics"][0]["advice"]
        .as_str()
        .unwrap()
        .contains("--\\u003e"));
}

#[test]
fn passage_and_explicit_spans_use_visible_prose() {
    // Repro 5a: explicit span in the same file matches reader-visible prose (line 4), never its own JSON (line 2).
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "a.md",
            "<!-- ikb\r\n:: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Cup fell.\"}]}\r\n-->\r\nCup <!--note--> fell.\r\n",
        ),
    ]);
    assert_eq!(
        dir.ikb(&["check", "--json"]).exits(0).json()["warning_count"],
        0
    );
    let p = dir.ikb(&["passage", "a.md:4", "--json"]).exits(0).json();
    assert_eq!(p["line"], 4);
    assert_eq!(p["preview"], "Cup fell.");
    assert_eq!(p["records"][0]["id"], "c:a");
    assert_eq!(p["records"][0]["at"], json!({"file": "a.md", "line": 4}));
    assert_eq!(
        p["records"][0]["defined_at"],
        json!({"file": "a.md", "line": 2})
    );

    // Duplicate quote names no one place: passage at either line drops it and `check` warns `span-quote-ambiguous`.
    let dup = Dir::new(&[
        ("iceberg.toml", ""),
        ("a.md", "Cup fell.\n\nCup fell.\n"),
        (
            "b.ikb",
            ":: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Cup fell.\"}]}\n",
        ),
    ]);
    assert_eq!(
        dup.ikb(&["passage", "a.md:1", "--json"]).exits(0).json()["records"],
        json!([])
    );
    assert_eq!(
        dup.ikb(&["passage", "a.md:3", "--json"]).exits(0).json()["records"],
        json!([])
    );
    assert_eq!(
        dup.ikb(&["check", "--json"]).exits(0).json()["diagnostics"][0]["code"],
        "span-quote-ambiguous"
    );

    // Connections one step away + comment-line lookup + limit truncation + text smoke check.
    let linked = Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", WORLD),
        (
            "story/ch01.md",
            concat!(
                "# Chapter 1\r\n\r\n",
                "<!-- ikb\r\n",
                ":: e:cup [Event committed] {\"summary\":\"Ann sets down the cup\",\"t_page\":1,\"actors\":[\"c:ann\"]}\r\n",
                "-->\r\n",
                "Ann set down the cup.\r\n",
            ),
        ),
        (
            "story/ch02.md",
            concat!(
                "# Chapter 2\r\n\r\n",
                "<!-- ikb\r\n",
                ":: e:confront [Event committed] {\"summary\":\"Ann confronts Bo\",\"t_page\":2,\"actors\":[\"c:ann\",\"c:bo\"]}\r\n",
                "e:confront -caused_by-> e:cup ^why [committed] {}\r\n",
                "-->\r\n",
                "Ann turned to Bo.\r\n",
            ),
        ),
    ]);
    for target in ["story/ch01.md:6", "story/ch01.md:4"] {
        let got = linked.ikb(&["passage", target, "--json"]).exits(0).json();
        assert_eq!(got["records"][0]["id"], "e:cup");
        assert!(got["connected"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "e:confront"
                && c["at"] == json!({"file": "story/ch02.md", "line": 7})));
    }
    let cut = linked
        .ikb(&["passage", "story/ch01.md:6", "--limit", "1", "--json"])
        .exits(0)
        .json();
    assert_eq!(cut["truncated"], true);
    assert!(cut["omitted"].as_u64().unwrap() >= 1);
    // One short text rendering smoke check.
    linked
        .ikb(&["passage", "story/ch01.md:6"])
        .exits(0)
        .has("story/ch01.md:6")
        .has("story/ch02.md:7");
}

#[test]
fn edit_notes_compare_by_record_id_and_list_every_dependent_passage() {
    // Repro 6a: rename without changing paragraph text -> no note; rename + edit -> note at new file:line.
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "a.md",
            "<!-- ikb\n:: c:a [Char committed] {\"name\":\"Ann\"}\n-->\nCup fell.\n",
        ),
    ]);
    dir.commit();
    std::fs::rename(dir.path("a.md"), dir.path("b.md")).unwrap();
    assert_eq!(
        dir.ikb(&["check", "--json"]).exits(0).json()["edit_notes"],
        json!([])
    );
    dir.edit("b.md", "Cup fell.", "Cup broke.");
    let renamed = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(renamed["ok"], true);
    assert_eq!(
        renamed["edit_notes"],
        json!([{
            "file": "b.md",
            "line": 4,
            "removed": false,
            "preview": "Cup broke.",
            "records": ["c:a"],
            "rests_on_passages": []
        }])
    );

    // Repro 6b: explicit span in b.ikb:5 pointing at 1-line a.md -> removed note has NO fabricated line 5.
    let span_dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("a.md", "Cup fell.\n"),
        (
            "b.ikb",
            "#1\n#2\n#3\n#4\n:: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Cup fell.\"}]}\n",
        ),
    ]);
    span_dir.commit();
    span_dir.edit("a.md", "Cup fell.", "Cup broke.");
    let gone = span_dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(gone["edit_notes"][0]["file"], "a.md");
    assert!(gone["edit_notes"][0].get("line").is_none());
    assert_eq!(gone["edit_notes"][0]["removed"], true);
    assert_eq!(gone["edit_notes"][0]["records"], json!(["c:a"]));
    span_dir.ikb(&["check"]).exits(0).lacks("a.md:5");

    // Repro 6c: surrounding prose changed while a quoted substring remained -> edit note at live line 1.
    let sub_dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("a.md", "Cup fell.\n"),
        (
            "b.ikb",
            ":: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Cup\"}]}\n",
        ),
    ]);
    sub_dir.commit();
    sub_dir.edit("a.md", "Cup fell.", "Cup broke.");
    let sub = sub_dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(sub["edit_notes"][0]["file"], "a.md");
    assert_eq!(sub["edit_notes"][0]["line"], 1);
    assert_eq!(sub["edit_notes"][0]["removed"], false);

    // Repro 7: 10 dependent passages in b.md -> ALL 10 are listed (never silently capped at 7).
    let mut b_md = String::new();
    for i in 0..10 {
        b_md.push_str(&format!(
            "<!-- ikb\n:: e:n{i} [Event committed] {{\"summary\":\"After {i}\",\"t_page\":{}}}\ne:n{i} -caused_by-> e:cup ^edge{i} [committed] {{}}\n-->\nLater {i}.\n\n",
            i + 2
        ));
    }
    let many = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "a.md",
            "<!-- ikb\n:: e:cup [Event committed] {\"summary\":\"Cup fell\",\"t_page\":1}\n-->\nCup fell.\n",
        ),
        ("b.md", &b_md),
    ]);
    many.commit();
    many.edit("a.md", "Cup fell.\n", "Cup shattered.\n");
    let got = many.ikb(&["check", "--json"]).exits(0).json();
    let rests = got["edit_notes"][0]["rests_on_passages"]
        .as_array()
        .unwrap();
    for i in 0..10 {
        let want = format!("e:n{i}");
        assert!(
            rests.iter().any(|p| p["file"] == "b.md"
                && p["direct"] == true
                && p["records"].as_array().unwrap().iter().any(|r| r == &want)),
            "missing dependent {want} in {rests:?}"
        );
    }
    // One short smoke check for text and md renderers.
    many.ikb(&["check"]).exits(0).has("a.md:4").has("e:n9");
    many.ikb(&["check", "--format", "md"])
        .exits(0)
        .has("`a.md:4`")
        .has("e:n9");

    // Grouped by passage, direct dependents first, and shortened when a passage holds many records.
    let grouped = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "s.md",
            concat!(
                "<!-- ikb\n",
                ":: c:a [Char committed] {\"name\":\"Ann\"}\n",
                ":: e:early [Event committed] {\"summary\":\"Early\",\"t_page\":1}\n",
                ":: t:q [Thread committed] {\"summary\":\"Q\",\"setup_event_id\":\"e:early\",\"payoff_event_id\":\"e:mid\"}\n",
                "-->\nEarly line.\n\n",
                "<!-- ikb\n",
                ":: e:src [Event committed] {\"summary\":\"Source\",\"t_page\":2}\n",
                "-->\nSource line.\n\n",
                "<!-- ikb\n",
                ":: e:mid [Event committed] {\"summary\":\"Mid\",\"t_page\":3,\"actors\":[\"c:a\"]}\n",
                "e:mid -depends_on-> e:src ^d_mid [committed] {}\n",
                ":: f:x1 [Fact committed] {\"text\":\"X1\"}\n",
                "f:x1 -about-> e:mid ^a1 [committed] {}\n",
                "believes(c:a, f:x1, knows_true) ^b1 [committed] {\"acquisition\":\"observed\",\"source_event\":\"e:mid\"}\n",
                "believes(c:a, e:mid, knows_true) ^b2 [committed] {\"acquisition\":\"observed\",\"source_event\":\"e:mid\"}\n",
                "-->\nMid line.\n",
            ),
        ),
    ]);
    grouped.commit();
    grouped.edit("s.md", "Source line.", "Source changed.");
    let g_json = grouped.ikb(&["check", "--json"]).exits(0).json();
    let g_rests = g_json["edit_notes"][0]["rests_on_passages"]
        .as_array()
        .unwrap();
    // Two distinct passages (Mid is direct, Early is indirect/further), never one entry per record.
    assert_eq!(g_rests.len(), 2, "{g_rests:?}");
    assert_eq!(g_rests[0]["direct"], true);
    assert_eq!(g_rests[1]["direct"], false);
    // Nodes come before assertions among direct dependents on Mid.
    assert_eq!(g_rests[0]["records"][0], "e:mid");
    assert_eq!(g_rests[0]["records"][1], "^d_mid");
    let g_text = grouped.ikb(&["check"]).exits(0).stdout;
    assert!(g_text.contains("direct:"), "{g_text}");
    assert!(g_text.contains("further:"), "{g_text}");
    assert!(g_text.contains("+3 more"), "{g_text}");
    assert!(g_text.find("direct:").unwrap() < g_text.find("further:").unwrap());
    let g_md = grouped.ikb(&["check", "--format", "md"]).exits(0).stdout;
    assert!(
        g_md.contains("  - direct:") && g_md.contains("  - further:") && g_md.contains("+3 more"),
        "{g_md}"
    );
}

#[test]
fn hidden_records_and_comments_never_leak_into_pov_or_reader() {
    let base_ch = concat!(
        "# One\n\n",
        "<!-- ikb\n",
        ":: e:cup [Event committed] {\"summary\":\"Ann sets down the cup\",\"t_page\":1,\"actors\":[\"c:ann\"]}\n",
        "-->\n",
        "Ann set down the cup.\n",
    );
    let with_secret = concat!(
        "# One\n\n",
        "<!-- PLAIN_SECRET_COMMENT_991 -->\n",
        "<!-- ikb\n",
        ":: f:dagger [Fact committed] {\"text\":\"BO_HID_DAGGER_773\",\"visibility\":\"secret\"}\n",
        ":: e:cup [Event committed] {\"summary\":\"Ann sets down the cup\",\"t_page\":1,\"actors\":[\"c:ann\"]}\n",
        "-->\n",
        "Ann <!-- INLINE_SECRET_554 -->set down the cup.\n",
    );
    let mk = |ch: &str| {
        Dir::new(&[
            ("iceberg.toml", ""),
            ("world.ikb", WORLD),
            ("story/ch01.md", ch),
        ])
    };
    let clean = mk(base_ch);
    let secret = mk(with_secret);

    let checks: &[&[&str]] = &[
        &["pov", "c:bo", "--json"],
        &["pov", "c:ann", "--json"],
        &["find", "cup", "--mode", "pov", "--pov", "c:bo", "--json"],
        &["find", "cup", "--mode", "reader", "--page", "1", "--json"],
        &[
            "recall",
            "e:cup",
            "--mode",
            "reader",
            "--page",
            "1",
            "--include-quotes",
            "--json",
        ],
        &[
            "slice",
            "relations",
            "e:cup",
            "--mode",
            "pov",
            "--pov",
            "c:bo",
            "--json",
        ],
        &[
            "slice",
            "relations",
            "e:cup",
            "--mode",
            "reader",
            "--page",
            "1",
            "--json",
        ],
        &["mermaid", "--mode", "pov", "--pov", "c:bo"],
        &["mermaid", "--mode", "reader", "--page", "1"],
    ];

    for args in checks {
        let a = clean.ikb(args).exits(0).stdout;
        let b = secret.ikb(args).exits(0).stdout;
        assert_eq!(a, b, "restricted output differed for {args:?}");
        for needle in [
            "BO_HID_DAGGER_773",
            "PLAIN_SECRET_COMMENT_991",
            "INLINE_SECRET_554",
            "f:dagger",
        ] {
            assert!(
                !b.contains(needle),
                "secret {needle} leaked in {args:?}: {b}"
            );
        }
    }
    let prose = secret.ikb(&["prose", "story/ch01.md"]).exits(0).stdout;
    assert_eq!(prose, "# One\n\nAnn set down the cup.\n");
}

#[test]
fn comments_bind_forward_and_only_changed_paragraphs_get_notes() {
    let chapter = concat!(
        "<!-- ikb :: c:a [Char committed] {\"name\":\"Ann\"} -->\nAnn died.\n",
        "<!-- ikb :: c:b [Char committed] {\"name\":\"Bob\"} -->\nBob lived.\n\n",
        "First. <!-- ikb :: c:c [Char committed] {\"name\":\"Cy\"} -->\n\n",
        "Second <!-- ikb :: c:d [Char hypothetical] {\"name\":\"Dee\"} --> half.\n",
    );
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("a.md", chapter),
        ("bad.ikb", ":: c:x [Char committed] {\"name\":42}\n"),
    ]);
    dir.commit();
    dir.write("bad.ikb", "");
    dir.edit("a.md", "Ann died.", "Ann survived.");
    dir.ikb(&["prose", "a.md"])
        .exits(0)
        .has("Ann survived.\n\nBob lived.");
    let bob = dir.ikb(&["passage", "a.md:4", "--json"]).exits(0).json();
    assert_eq!(bob["preview"], "Bob lived.");
    assert_eq!(bob["total_records"], 1);
    assert_eq!(bob["records"][0]["id"], "c:b");
    dir.ikb(&["recall", "c:c"])
        .exits(0)
        .has("a.md:8")
        .has("Second half.");
    dir.ikb(&["passage", "a.md:8"])
        .exits(0)
        .has("c:c")
        .has("c:d [Char hypothetical]");
    let checked = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(checked["base"]["unread_lines"], 1);
    assert_eq!(checked["edit_notes"].as_array().unwrap().len(), 1);
    assert_eq!(checked["edit_notes"][0]["line"], 2);
    assert_eq!(checked["edit_notes"][0]["records"], json!(["c:a"]));
    dir.ikb(&["check"])
        .exits(0)
        .has("1 line(s) there that cannot be read");
}

#[test]
fn each_span_and_each_crossed_paragraph_has_its_own_live_location() {
    let dir=Dir::new(&[
        ("iceberg.toml",""), ("a.md","One.\n\nTwo.\n"), ("b.md","Then.\n\nLater.\n"),
        ("r.ikb",concat!(
            ":: e:a [Event committed] {\"summary\":\"Ann\",\"t_page\":1,\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"One.\"},{\"doc_id\":\"a.md\",\"quote\":\"Two.\"}]}\n",
            ":: e:b [Event committed] {\"summary\":\"Bob\",\"t_page\":1,\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"One. Two.\"}]}\n",
            ":: e:c [Event committed] {\"summary\":\"Cy\",\"t_page\":2,\"spans\":[{\"doc_id\":\"b.md\",\"quote\":\"Then. Later.\"}]}\n",
            "e:c -caused_by-> e:a ^why [committed] {}\n",
        )),
    ]);
    dir.commit();
    dir.append("a.md", "\nOne.\n");
    let dup = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(dup["diagnostics"][0]["code"], "span-quote-ambiguous");
    assert_eq!(dup["edit_notes"], json!([]));
    dir.write("a.md", "One.\n\nTwo. He died.\n");
    dir.ikb(&["passage", "a.md"])
        .exits(0)
        .has("a.md:1, a.md:3")
        .has("b.md:1, b.md:3");
    for n in [1, 3] {
        let p = dir
            .ikb(&["passage", &format!("a.md:{n}"), "--json"])
            .exits(0)
            .json();
        assert_eq!(p["total_records"], 2);
        for r in p["records"].as_array().unwrap() {
            assert_eq!(r["at"], json!({"file":"a.md","line":n}));
            assert_eq!(r["defined_at"]["file"], "r.ikb");
        }
    }
    let checked = dir.ikb(&["check", "--json"]).exits(0).json();
    let notes = checked["edit_notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["line"], 3);
    assert_eq!(notes[0]["records"], json!(["e:a", "e:b"]));
    let affected: Vec<_> = notes[0]["rests_on_passages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["records"].as_array().unwrap().iter().any(|r| r == "e:c"))
        .map(|s| s["line"].as_u64().unwrap())
        .collect();
    assert_eq!(affected, [1, 3]);
}

#[test]
fn only_live_quotes_count_even_inside_their_declaring_file() {
    let dir=Dir::new(&[("iceberg.toml",""),("a.md",concat!(
        "```ikb\n:: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Gone.\"}]}\n```\n",
        "Alive.\n",
    ))]);
    dir.ikb(&["check"]).exits(0).has("span-quote-missing");
    dir.ikb(&["passage", "a.md"]).exits(0).has("No records");
    dir.edit("a.md", "Alive.", "Gone.");
    dir.ikb(&["check"]).exits(0).has("0 warning(s)");
    dir.ikb(&["passage", "a.md:4"]).exits(0).has("c:a");
    dir.write("a.md", "# Title\n\nAlive.\n");
    dir.write("r.ikb",":: c:a [Char committed] {\"name\":\"Ann\",\"spans\":[{\"doc_id\":\"a.md\",\"quote\":\"Title\"}]}\n");
    for target in ["a.md", "a.md:1"] {
        dir.ikb(&["passage", target])
            .exits(0)
            .has("c:a")
            .has("a.md:1");
    }
    dir.commit();
    dir.edit("a.md", "# Title", "# Title, torn");
    let notes = dir.ikb(&["check", "--json"]).exits(0).json()["edit_notes"].clone();
    assert_eq!(notes[0]["line"], 1);
    assert_eq!(notes[0]["records"], json!(["c:a"]));
    dir.edit("a.md", "# Title, torn", "# Title");
    dir.edit("r.ikb", "Title", "Title Alive.");
    dir.ikb(&["passage", "a.md"]).exits(0).has("a.md:1, a.md:3");
    dir.edit("r.ikb", "Title Alive.", "Ann");
    dir.write("a.md", "Annexed.\n");
    dir.ikb(&["check"]).exits(0).has("span-quote-missing");
    dir.append("a.md", "\nAnn.\n");
    dir.ikb(&["check"]).exits(0).has("0 warning(s)");
    dir.ikb(&["passage", "a.md"]).exits(0).has("a.md:3");
    dir.edit("r.ikb", "Ann", "Gone.");
    for target in ["a.md", "a.md:1"] {
        dir.ikb(&["passage", target]).exits(0).has("No records");
    }
}

#[test]
fn comment_openers_and_block_quote_prefixes_have_real_source_lines() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "a.md",
            concat!(
        "<!--\nikb\n:: c:a [Char committed] {\"name\":\"Ann\"}\n-->\nOnce.\n\n",
        "> <!-- ikb\r\n> :: c:b [Char committed] {\"name\":\"Bob\"}\r\n> -->\r\n> Twice.\r\n",
    ),
        ),
    ]);
    dir.ikb(&["check"]).exits(0).has("2 record(s)");
    dir.ikb(&["recall", "c:a"]).exits(0).has("a.md:5");
    let p = dir.ikb(&["passage", "a.md:10", "--json"]).exits(0).json();
    assert_eq!(p["records"][0]["id"], "c:b");
    assert_eq!(p["records"][0]["defined_at"]["line"], 8);
    dir.edit("a.md", "<!--\nikb", "<!-- TODO\n<!-- ikb");
    dir.ikb(&["check"])
        .exits(2)
        .has("a.md:1: error [record-invalid]")
        .has("nested");
}
