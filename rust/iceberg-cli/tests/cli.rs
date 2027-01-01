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
delivery(c:ann, private_speech) ^told [committed] {"fact_id":"f:poison","speech":"Do not drink.","summary":"A warning"}
believes(c:ann, f:poison, knows_true) ^knows [committed] {"acquisition":"told_by","delivery_id":"^told"}
"#;
const HALL: &str = "# The hall\n\n```ikb\n:: p:hall [Place committed] {\"name\":\"Hall\"}\n\
                    c:ann -located_at-> p:hall ^at [committed] {}\n```\n";
const CHAPTER: &str = "# One\n\nBo raised the cup.\n\nAnn saw the cook flinch.\n";
const TOAST: &str = concat!(
    r#":: e:toast [Event committed] {"summary":"A toast","t_page":1,"actors":["c:bo"],"#,
    r#""spans":[{"doc_id":"story/ch01.md","quote":"Bo raised the cup.","start":7,"end":25}]}"#,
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
        .command(&["check", "ch01.md"])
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
    for read in [
        &["pov", "c:ann"][..],
        &["find", "wine"],
        &["render"],
        &["warnings"],
        &["stamp", "story/ch01.md"],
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
        .lacks("stale-dependent")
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

// --- stamps ----------------------------------------------------------------

#[test]
fn a_stamp_is_not_renewed_without_a_review() {
    let dir = project();
    let inline_ch01 =
        format!("# One\n\n<!-- ikb\n{TOAST}-->\nBo raised the cup.\n\nAnn saw the cook flinch.\n");
    std::fs::remove_file(dir.path("kb/events.ikb")).unwrap();
    dir.write("story/ch01.md", &inline_ch01);

    dir.ikb(&["check"])
        .has("reviewed: 0/1 chapters current (unstamped: story/ch01.md)");
    dir.ikb(&["stamp", "story/ch01.md", "--page", "4"])
        .exits(0)
        .has("first stamp");
    let stamped = dir.read("story/ch01.md");
    assert!(
        stamped.starts_with(&inline_ch01),
        "stamp must leave every prior byte alone:\n{stamped}"
    );
    let tail = &stamped[inline_ch01.len()..];
    assert!(
        tail.contains("<!-- ikb\n@reviewed-at page=4 records=")
            && tail.contains("paragraphs=[p1:")
            && tail.ends_with("\n-->\n"),
        "{tail}"
    );
    dir.ikb(&["check"])
        .has("reviewed: 1/1 chapters current — note: @reviewed-at tracks review against prose");
    dir.ikb(&["check", "story/ch01.md", "--format", "md"])
        .has("Nothing changed since it was last reviewed.");

    // A comment and new line breaks change no paragraph.
    dir.edit(
        "story/ch01.md",
        "\nBo raised the cup.\n",
        "\nBo raised\n<!-- check\n\nthis -->\nthe cup.\n",
    );
    dir.ikb(&["check", "story/ch01.md"]).has("reviewed: 1/1");

    // Edit prose while keeping the inline record and stamp block.
    dir.edit(
        "story/ch01.md",
        "Bo raised\n<!-- check\n\nthis -->\nthe cup.\n\nAnn saw the cook flinch.",
        "Ann saw the cook smile.\n\nNobody drank.\n\nRain.",
    );
    dir.ikb(&["check", "story/ch01.md"])
        .exits(0)
        .has("reviewed: 0/1 chapters current (stale: story/ch01.md)")
        .has("edited p2: Ann saw the cook smile.")
        .has("added p4: Rain.")
        .has("story/ch01.md:4: e:toast quotes text that is ");
    let before = dir.read("story/ch01.md");
    dir.ikb(&["stamp", "story/ch01.md"])
        .exits(2)
        .has("--unchanged")
        .has("added p4");
    assert_eq!(dir.read("story/ch01.md"), before);
    // Spacing and field order are not a review.
    dir.edit("story/ch01.md", ":: e:toast [", "::   e:toast   [");
    dir.ikb(&["stamp", "story/ch01.md"]).exits(2);
    dir.ikb(&["stamp", "story/ch01.md", "--unchanged"]).exits(0);

    // Append prose after the stamp and edit a record (including U+2028 + @reviewed-at in JSON):
    // re-stamping moves the stamp cleanly to the end without touching the record text.
    dir.append("story/ch01.md", "\nMore.\n");
    dir.edit(
        "story/ch01.md",
        "A toast",
        "A refused toast\u{2028}@reviewed-at the table",
    );
    dir.ikb(&["stamp", "story/ch01.md"]).exits(0);
    let text = dir.read("story/ch01.md");
    assert!(
        text.contains("toast\u{2028}@reviewed-at the") && text.ends_with("\n-->\n"),
        "{text}"
    );
    assert_eq!(text.matches("@reviewed-at").count(), 2);
    assert!(text.contains("More.\n\n<!-- ikb\n@reviewed-at page=4 "));

    // A stamp placed in an .ikb file counts for nothing.
    dir.write(
        "kb/bad-stamp.ikb",
        "@reviewed-at page=1 records=00000000 paragraphs=[p1:00000000]\n",
    );
    dir.ikb(&["check"])
        .exits(0)
        .has("kb/bad-stamp.ikb:1")
        .has("only one in a chapter .md file does");

    // Stamping a CRLF chapter preserves CRLF and leaves every prior byte identical.
    let crlf = "# Two\r\n\r\nRain fell.\r\n";
    dir.write("story/ch02.md", crlf);
    dir.ikb(&["stamp", "story/ch02.md", "--page", "5"]).exits(0);
    let stamped_crlf = dir.read("story/ch02.md");
    assert!(stamped_crlf.starts_with(crlf), "{stamped_crlf:?}");
    assert!(
        stamped_crlf.ends_with("\r\n<!-- ikb\r\n@reviewed-at page=5 ")
            || stamped_crlf.contains("\r\n<!-- ikb\r\n@reviewed-at page=5 ")
                && stamped_crlf.ends_with("\r\n-->\r\n"),
        "{stamped_crlf:?}"
    );
}

#[test]
#[cfg(unix)]
fn stamp_and_fmt_write_through_no_link() {
    let dir = project();
    let link = |target: &str, name: &str| {
        std::os::unix::fs::symlink(dir.path(target), dir.path(name)).unwrap()
    };
    link("story/ch01.md", "story/ch02.md");
    link("world.ikb", "kb/link.ikb");
    dir.ikb(&["stamp", "story/ch02.md"]).exits(1);
    dir.ikb(&["fmt", "kb/link.ikb"]).exits(1);
    dir.ikb(&["fmt", "story/ch02.md"]).exits(1);
    dir.ikb(&["render", "--out", "kb/link.ikb"]).exits(1);
    dir.ikb(&["fmt"]).exits(0);
    assert_eq!(dir.read("world.ikb"), WORLD);
    assert_eq!(dir.read("story/ch01.md"), CHAPTER);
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
fn find_filters_and_pages() {
    let dir = project();
    let ids = |args: &[&str]| {
        let found = dir
            .ikb(&[&["find"], args, &["--json"]].concat())
            .exits(0)
            .json();
        let ids: Vec<_> = found["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["node_id"].clone())
            .collect();
        (json!(ids), found["truncated"] == true)
    };
    assert_eq!(
        ids(&["bo wine"]),
        (json!(["f:poison", "c:bo", "f:fear"]), false)
    );
    assert_eq!(
        ids(&["bo wine", "--limit", "1", "--offset", "1"]),
        (json!(["c:bo"]), true)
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
    dir.ikb(&["find", "wine", "--limit", "16"])
        .exits(1)
        .has("[1, 15]");
    dir.ikb(&["find", "bo", "--limit", "1"])
        .exits(0)
        .has("--offset 1");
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
        .has("story/ch01.md:7-25 [clean] “Bo raised the cup.”");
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
fn a_quote_may_move_but_not_change() {
    let dir = project();
    dir.ikb(&["verify-spans"]).exits(0).has("1 clean");
    dir.write("story/ch01.md", &format!("Ünder a red sky.\n\n{CHAPTER}"));
    let moved = dir.ikb(&["verify-spans", "--json"]).exits(0).json();
    assert_eq!(
        moved["anchor_suggestions"][0]["suggested_anchor"]["start"],
        25
    );
    dir.edit("story/ch01.md", "raised the cup", "raised the glass");
    dir.ikb(&["verify-spans"])
        .exits(2)
        .has("drifted (text_changed): e:toast in story/ch01.md")
        .has("-Bo raised the cup.")
        .has("+Bo raised the glass.");
    std::fs::remove_file(dir.path("story/ch01.md")).unwrap();
    dir.ikb(&["verify-spans"])
        .exits(2)
        .has("orphaned (doc_missing)");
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
        let found = dir
            .ikb(&[
                "verify-spans",
                "--root",
                "book",
                "--report-untracked",
                "--json",
            ])
            .exits(2);
        assert_eq!(
            found.json()["findings"][0]["reason"],
            "outside_root",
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
fn hidden_records_attach_to_paragraph_below_and_handle_edge_cases() {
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
                "<!-- ikb\r\n",
                ":: e:cup [Event committed] {\"summary\":\"Ann sets down the cup --\\u003e safely\",\"t_page\":1,\"actors\":[\"c:ann\"]}\r\n",
                "-->\r\n",
                "<!-- ikb\r\n",
                ":: f:chip [Fact committed] {\"text\":\"The rim is chipped\",\"visibility\":\"common\"}\r\n",
                "-->\r\n",
                "<!-- editorial note between comment and prose -->\r\n",
                "Ann set down the cup.\r\n\r\n",
                "<!-- ikb\r\n",
                ":: f:explicit [Fact committed] {\"text\":\"Explicit quote kept\",\"visibility\":\"common\",\"spans\":[{\"doc_id\":\"story/ch01.md\",\"quote\":\"Ann set down the cup.\"}]}\r\n",
                "-->\r\n",
                "She looked away.\r\n\r\n",
                "<!-- ikb\r\n",
                ":: f:blank [Fact committed] {\"text\":\"Separated by blank line\",\"visibility\":\"common\"}\r\n",
                "-->\r\n\r\n",
                "Another paragraph.\r\n\r\n",
                "<!-- ikb\r\n",
                ":: f:eof [Fact committed] {\"text\":\"No paragraph below\",\"visibility\":\"common\"}\r\n",
                "-->\r\n",
            ),
        ),
    ]);

    dir.ikb(&["check"]).exits(0);

    // Both stacked hidden blocks attach to "Ann set down the cup." (line 15, CRLF).
    let cup = dir.ikb(&["recall", "e:cup", "--json"]).exits(0).json();
    assert_eq!(cup["label"], "Ann sets down the cup --> safely");
    assert_eq!(cup["spans"][0]["line"], 15);
    assert_eq!(cup["spans"][0]["quote"], "Ann set down the cup.");
    let chip = dir.ikb(&["recall", "f:chip", "--json"]).exits(0).json();
    assert_eq!(chip["spans"][0]["line"], 15);
    assert_eq!(chip["spans"][0]["quote"], "Ann set down the cup.");

    // Explicit spans are kept instead of replaced by the paragraph below.
    let explicit = dir.ikb(&["recall", "f:explicit", "--json"]).exits(0).json();
    assert_eq!(explicit["spans"][0]["quote"], "Ann set down the cup.");

    // Blank-line separated and EOF blocks stay valid and unattached.
    let blank = dir.ikb(&["recall", "f:blank", "--json"]).exits(0).json();
    assert_eq!(blank["spans"], json!([]));
    let eof = dir.ikb(&["recall", "f:eof", "--json"]).exits(0).json();
    assert_eq!(eof["spans"], json!([]));

    // Literal `-->` inside a hidden record fails at the real CRLF line number with `--\u003e` advice.
    dir.write(
        "story/bad.md",
        "# Bad\r\n\r\n<!-- ikb\r\n:: f:bad [Fact committed] {\"text\":\"a --> b\"}\r\n-->\r\nText.\r\n",
    );
    dir.ikb(&["check"])
        .exits(2)
        .has("story/bad.md:4")
        .has("--\\u003e");
}

#[test]
fn fmt_formats_md_record_lines_without_touching_any_other_byte() {
    let dir = project();
    let ch = concat!(
        "# One\r\n\r\n",
        "<!-- plain  comment  untouched -->\r\n",
        "<!-- ikb\r\n",
        "  :: e:cup   [Event committed]   {\"actors\": [\"c:ann\"], \"summary\": \"A --\\u003e B\", \"t_page\": 1}\r\n",
        "-->\r\n",
        "Ann  set down   the cup.\r\n\r\n",
        "```ikb\r\n",
        ":: f:note   [Fact committed]  {\"visibility\": \"common\", \"text\": \"Keep me\"}\r\n",
        "```"
    );
    dir.write("story/messy.md", ch);
    dir.ikb(&["fmt", "story/messy.md", "--check"])
        .exits(2)
        .has("Would format story/messy.md");
    assert_eq!(dir.read("story/messy.md"), ch);

    dir.ikb(&["fmt", "story/messy.md"]).exits(0);
    let expected = concat!(
        "# One\r\n\r\n",
        "<!-- plain  comment  untouched -->\r\n",
        "<!-- ikb\r\n",
        "  :: e:cup [Event committed] {\"actors\":[\"c:ann\"],\"summary\":\"A --\\u003e B\",\"t_page\":1}\r\n",
        "-->\r\n",
        "Ann  set down   the cup.\r\n\r\n",
        "```ikb\r\n",
        ":: f:note [Fact committed] {\"text\":\"Keep me\",\"visibility\":\"common\"}\r\n",
        "```"
    );
    assert_eq!(dir.read("story/messy.md"), expected);
    dir.ikb(&["fmt", "story/messy.md", "--check"]).exits(0);
    dir.ikb(&["check"]).exits(0);
}

#[test]
fn passage_reports_records_here_and_one_step_away() {
    let dir = Dir::new(&[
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

    // Query by prose line (line 6) and by comment line above it (line 4) both hit e:cup.
    for target in ["story/ch01.md:6", "story/ch01.md:4"] {
        let out = dir.ikb(&["passage", target]).exits(0);
        out.has("e:cup")
            .has("story/ch01.md:6")
            .has("e:confront")
            .has("story/ch02.md:7")
            .has("caused_by");
    }

    // Whole-file query works too.
    dir.ikb(&["passage", "story/ch02.md"])
        .exits(0)
        .has("e:confront")
        .has("e:cup")
        .has("story/ch01.md:6");

    // Limit truncates and says how many were omitted.
    let cut = dir
        .ikb(&["passage", "story/ch01.md:6", "--limit", "1"])
        .exits(0);
    cut.has("omitted");
    let cut_json = dir
        .ikb(&["passage", "story/ch01.md:6", "--limit", "1", "--json"])
        .exits(0)
        .json();
    assert_eq!(cut_json["truncated"], true);
    assert!(cut_json["omitted"].as_u64().unwrap() >= 1);
}

#[test]
fn check_reports_edit_notes_when_paragraph_changes_without_record_update() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", WORLD),
        (
            "story/ch01.md",
            concat!(
                "# Chapter 1\n\n",
                "<!-- ikb\n",
                ":: e:cup [Event committed] {\"summary\":\"Ann sets down the cup\",\"t_page\":1,\"actors\":[\"c:ann\"]}\n",
                "-->\n",
                "Ann set down the cup.\n",
            ),
        ),
        (
            "story/ch02.md",
            concat!(
                "# Chapter 2\n\n",
                "<!-- ikb\n",
                ":: e:confront [Event committed] {\"summary\":\"Ann confronts Bo\",\"t_page\":2,\"actors\":[\"c:ann\",\"c:bo\"]}\n",
                "e:confront -caused_by-> e:cup ^why [committed] {}\n",
                "-->\n",
                "Ann turned to Bo.\n",
            ),
        ),
    ]);
    dir.commit();

    // Edit the paragraph in ch01 without updating e:cup -> note (exit 0), listing e:cup and ch02:7.
    dir.edit(
        "story/ch01.md",
        "Ann set down the cup.",
        "Ann hurled the cup against the wall.",
    );
    dir.ikb(&["check"])
        .exits(0)
        .has("story/ch01.md:6: note: paragraph changed, records unchanged: e:cup")
        .has("story/ch02.md:7")
        .has("e:confront");
    dir.ikb(&["check", "--format", "md"])
        .exits(0)
        .has("## Edited paragraphs: check these records")
        .has("`story/ch01.md:6`");
    let data = dir.ikb(&["check", "--json"]).exits(0).json();
    assert_eq!(data["ok"], true);
    assert_eq!(data["edit_notes"].as_array().unwrap().len(), 1);
    assert_eq!(data["edit_notes"][0]["records"], json!(["e:cup"]));

    // Updating the record clears the note.
    dir.edit(
        "story/ch01.md",
        "Ann sets down the cup",
        "Ann hurls the cup against the wall",
    );
    dir.ikb(&["check"])
        .exits(0)
        .lacks("paragraph changed, records unchanged");

    // Moving the paragraph (with its comment) clears any note.
    dir.commit();
    dir.edit(
        "story/ch01.md",
        "# Chapter 1\n\n",
        "# Chapter 1\n\nA cold draft swept the room.\n\n",
    );
    dir.ikb(&["check"])
        .exits(0)
        .lacks("paragraph changed, records unchanged");

    // Removing the paragraph below an unchanged record emits an edit note too.
    dir.commit();
    dir.edit(
        "story/ch01.md",
        "Ann hurled the cup against the wall.\n",
        "",
    );
    dir.ikb(&["check"])
        .exits(0)
        .has("paragraph removed, records unchanged: e:cup")
        .has("story/ch02.md:7");
}

#[test]
fn prose_prints_markdown_without_comments_matching_paragraphs() {
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "story/ch01.md",
            concat!(
                "# One\n\n",
                "<!-- ikb\n:: f:secret [Fact committed] {\"text\":\"TOPSECRET\",\"visibility\":\"secret\"}\n-->\n",
                "Ann <!-- hidden note --> smiled.\n\n",
                "Keep `<!-- literal code -->`.\n\n",
                "```html\n<!-- kept inside fence -->\n```\n",
            ),
        ),
    ]);
    let out = dir.ikb(&["prose", "story/ch01.md"]).exits(0);
    out.lacks("TOPSECRET")
        .lacks("hidden note")
        .has("# One")
        .has("Ann smiled.")
        .has("Keep `<!-- literal code -->`.")
        .has("<!-- kept inside fence -->");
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
