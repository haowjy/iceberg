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
const SIDECAR: &str = "story/ch01.md.ikb";

fn project() -> Dir {
    Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", WORLD),
        ("kb/hall.md", HALL),
        ("story/ch01.md", CHAPTER),
        (SIDECAR, TOAST),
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
    let iceberg = std::process::Command::new(env!("CARGO_BIN_EXE_iceberg"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(iceberg.status.success());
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
    dir.ikb(&["check"])
        .has("reviewed: 0/1 chapters current (unstamped: story/ch01.md)");
    dir.write(SIDECAR, &format!("# notes\n{TOAST}"));
    dir.ikb(&["stamp", "story/ch01.md", "--page", "4"])
        .exits(0)
        .has("first stamp");
    let sidecar = dir.read(SIDECAR);
    let (stamp, rest) = sidecar.split_once('\n').unwrap();
    assert!(
        stamp.starts_with("@reviewed-at page=4 records=") && stamp.contains("paragraphs=[p1:"),
        "{stamp}"
    );
    assert_eq!(rest, format!("# notes\n{TOAST}"));
    dir.ikb(&["check"])
        .has("reviewed: 1/1 chapters current — note: @reviewed-at tracks review against prose");
    dir.ikb(&["check", "story/ch01.md", "--format", "md"])
        .has("Nothing changed since it was last reviewed.");

    // A comment and new line breaks change no paragraph.
    dir.write(
        "story/ch01.md",
        &CHAPTER.replace("raised the", "raised\n<!-- check\n\nthis -->\nthe"),
    );
    dir.ikb(&["check", "story/ch01.md"]).has("reviewed: 1/1");

    dir.write(
        "story/ch01.md",
        "# One\n\nAnn saw the cook smile.\n\nNobody drank.\n\nRain.\n",
    );
    dir.ikb(&["check", "story/ch01.md"])
        .exits(0)
        .has("reviewed: 0/1 chapters current (stale: story/ch01.md)")
        .has("story/ch01.md:3: edited p2: Ann saw the cook smile.")
        .has("story/ch01.md:7: added p4: Rain.")
        .has("story/ch01.md.ikb:3: e:toast quotes text that is ");
    let before = dir.read(SIDECAR);
    dir.ikb(&["stamp", "story/ch01.md"])
        .exits(2)
        .has("--unchanged")
        .has("added p4");
    assert_eq!(dir.read(SIDECAR), before);
    // Spacing and field order are not a review.
    dir.edit(SIDECAR, ":: e:toast [", "::   e:toast   [");
    dir.ikb(&["stamp", "story/ch01.md"]).exits(2);
    dir.ikb(&["stamp", "story/ch01.md", "--unchanged"]).exits(0);

    dir.append("story/ch01.md", "\nMore.\n");
    dir.edit(
        SIDECAR,
        "A toast",
        "A refused toast\u{2028}@reviewed-at the table",
    );
    dir.ikb(&["stamp", "story/ch01.md"]).exits(0);
    let text = dir.read(SIDECAR);
    assert!(
        text.starts_with("@reviewed-at page=4 ") && text.contains("toast\u{2028}@reviewed-at the"),
        "{text}"
    );
    assert_eq!(text.matches("@reviewed-at").count(), 2);
    std::fs::remove_file(dir.path("story/ch01.md")).unwrap();
    dir.ikb(&["check"]).has("stale: story/ch01.md is missing");
}

#[test]
#[cfg(unix)]
fn stamp_and_fmt_write_through_no_link() {
    let dir = project();
    let link =
        |name: &str| std::os::unix::fs::symlink(dir.path("world.ikb"), dir.path(name)).unwrap();
    dir.write("story/ch02.md", "Hello");
    link("story/ch02.md.ikb");
    link("kb/link.ikb");
    dir.ikb(&["stamp", "story/ch02.md"]).exits(1);
    dir.ikb(&["fmt", "kb/link.ikb"]).exits(1);
    dir.ikb(&["render", "--out", "kb/link.ikb"]).exits(1);
    dir.ikb(&["fmt"]).exits(0);
    assert_eq!(dir.read("world.ikb"), WORLD);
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
fn only_author_reads_include_the_whole_project_frontier() {
    let dir = project();
    for command in [["find", "wine"], ["slice", "open_setups"]] {
        let read = |view: &[&str]| {
            dir.ikb(&[&command[..], view, &["--json"]].concat())
                .exits(0)
                .json()
        };
        assert!(read(&[])["frontier"].is_string());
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

#[test]
fn skill_show_needs_no_project() {
    let dir = Dir::new(&[]);
    dir.ikb(&["skill", "show"])
        .exits(0)
        .has("# Iceberg CLI Mechanics");
    dir.ikb(&["skill", "show", "errors"])
        .exits(0)
        .has("`R1_DANGLING_REF`");
    dir.ikb(&["skill", "show", "schema"])
        .exits(0)
        .has("## Line-DSL");
}

// --- .loro stores ----------------------------------------------------------

#[cfg(not(feature = "loro"))]
#[test]
fn a_store_needs_the_loro_feature() {
    let dir = project();
    dir.ikb(&["--kb", "book.loro", "check"])
        .exits(1)
        .has("--features loro");
}

#[cfg(feature = "loro")]
mod loro {
    use super::*;
    use common::store;

    const MORE: &str = concat!(
        ":: f:idea [Fact shelved] {\"text\":\"An idea\",\"disposition_reason\":\"later\"}\n",
        ":: k:law [Constraint committed] {\"name\":\"Law\",\"statement\":\"No “magic”\",\"provenance\":\"author_stated\"}\n"
    );

    fn book() -> Dir {
        let dir = Dir::new(&[("story/ch01.md", CHAPTER)]);
        let story = [WORLD, TOAST, MORE].concat();
        store(&dir.path("book.loro"), &story, &["draft", "../escape"]);
        let draft = story + ":: c:cy [Char committed] {\"name\":\"Cy\"}\n";
        store(&dir.path("book.branches/draft.loro"), &draft, &[]);
        dir
    }

    #[test]
    fn every_read_works_on_a_store_and_leaves_it_as_it_was() {
        let dir = book();
        let before = std::fs::read(dir.path("book.loro")).unwrap();
        for read in [
            &["check"][..],
            &["find", "Ann"],
            &["recall", "e:toast"],
            &["pov", "c:ann"],
            &["slice", "relations", "f:poison"],
            &["mermaid"],
            &["verify-spans"],
            &["render"],
        ] {
            dir.ikb(&[&["--kb", "book.loro"], read].concat()).exits(0);
        }
        dir.ikb(&["--kb", "book.loro", "find", "Cy"])
            .exits(0)
            .lacks("c:cy");
        dir.ikb(&["--kb", "book.loro", "find", "Cy", "--branch", "draft"])
            .exits(0)
            .has("c:cy");
        dir.ikb(&["--kb", "book.loro", "find", "Cy", "--branch", "../escape"])
            .exits(1)
            .has("draft");
        for text_only in [
            &["stamp", "story/ch01.md"][..],
            &["warnings"],
            &["check", "story/ch01.md"],
            &["check", "--no-base"],
        ] {
            dir.ikb(&[&["--kb", "book.loro"], text_only].concat())
                .exits(1);
        }
        let by_env = dir
            .command(&["find", "Ann"])
            .env("IKB_PATH", "book.loro")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&by_env.stdout).contains("c:ann"));
        // From the config, the quotes are looked up in the project.
        dir.write("iceberg.toml", "kb = \"book.loro\"\n");
        dir.ikb(&["recall", "e:toast"]).exits(0).has("[clean]");
        assert_eq!(std::fs::read(dir.path("book.loro")).unwrap(), before);
    }

    #[test]
    fn export_keeps_every_record_and_overwrites_nothing() {
        let dir = book();
        let export = ["export", "--from-loro", "book.loro", "--out"];
        let to = |out| dir.ikb(&[&export[..], &[out]].concat());
        to("text").exits(0).has("Branches left out: draft");
        dir.ikb(&["check", "--root", "text", "--as", "author"])
            .exits(0)
            .has("10 record(s)");
        dir.ikb(&["recall", "f:idea", "--root", "text"])
            .exits(0)
            .has("An idea");
        dir.ikb(&["recall", "k:law", "--root", "text"])
            .exits(0)
            .has("No “magic”");
        let world = dir.read("text/world.ikb");
        to("text").exits(1).has("Already there");
        assert_eq!(dir.read("text/world.ikb"), world);
        dir.ikb(&[&export[..], &["draft", "--branch", "draft"]].concat())
            .exits(0);
        assert!(dir.read("draft/world.ikb").contains("c:cy"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path("text"), dir.path("alias")).unwrap();
            to("alias").exits(1).has("is a link");
        }
    }

    #[test]
    fn a_file_that_is_no_store_of_this_format_is_refused() {
        let dir = Dir::new(&[("bad.loro", "not a store"), ("book.txt", "")]);
        dir.ikb(&["--kb", "bad.loro", "check"])
            .exits(1)
            .has("bad.loro");
        dir.ikb(&["--kb", "book.txt", "check"])
            .exits(1)
            .has("*.loro");
        dir.ikb(&["--kb", "none.loro", "check"])
            .exits(1)
            .has("no such store");
        let old = ::loro::LoroDoc::new();
        old.get_map("meta")
            .insert("schema_version", "0.6.0")
            .unwrap();
        std::fs::write(
            dir.path("old.loro"),
            old.export(::loro::ExportMode::Snapshot).unwrap(),
        )
        .unwrap();
        dir.ikb(&["--kb", "old.loro", "check"])
            .exits(1)
            .has("0.6.0");
    }
}
