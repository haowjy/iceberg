//! Property tests verifying that hidden comments placed anywhere in a quoted paragraph
//! (including line starts, CRLF endings, and hidden secret `<!-- ikb -->` records)
//! never change any restricted (`pov` / `reader`) CLI or locked MCP answer.
mod common;
use common::Dir;
use proptest::prelude::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const WORDS: &[&str] = &["river", "cup", "lamp", "smoke", "knife", "salt"];

fn line_strategy() -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(prop::sample::select(WORDS), 2..=5)
}

fn paragraph_strategy() -> impl Strategy<Value = Vec<Vec<&'static str>>> {
    prop::collection::vec(line_strategy(), 2..=4)
}

fn insert_comment(
    lines: &[Vec<&str>],
    eol: &str,
    mode: u8,
    target_line: usize,
    target_word: usize,
) -> String {
    let mut rendered: Vec<String> = lines.iter().map(|w| w.join(" ")).collect();
    let li = target_line % rendered.len();
    match mode {
        // Line start with trailing space (including interior line start: `\n<!--ZZSECRET--> word`)
        0 => rendered[li] = format!("<!--ZZSECRET--> {}", rendered[li]),
        // Line start directly before first word (`\n<!--ZZSECRET-->word`)
        1 => rendered[li] = format!("<!--ZZSECRET-->{}", rendered[li]),
        // Inline between two words on a line
        2 => {
            let words = &lines[li];
            let wi = 1 + (target_word % (words.len() - 1));
            rendered[li] = format!(
                "{} <!--ZZSECRET--> {}",
                words[..wi].join(" "),
                words[wi..].join(" ")
            );
        }
        // End of a line before LF/CRLF
        3 => rendered[li] = format!("{} <!--ZZSECRET-->", rendered[li]),
        // Standalone comment line inside the paragraph
        4 => {
            let at = 1 + (target_line % (rendered.len() - 1));
            rendered.insert(at, "<!--ZZSECRET-->".into());
        }
        // Hidden `<!-- ikb -->` secret record right above or inside the paragraph
        5 => {
            let secret_block = format!(
                "<!-- ikb{eol}:: f:zz [Fact committed] {{\"text\":\"ZZSECRET\",\"visibility\":\"secret\"}}{eol}-->"
            );
            let at = target_line % rendered.len();
            rendered.insert(at, secret_block);
        }
        // Combined: hidden secret record + line-start comment + inline comment
        _ => {
            let li2 = (li + 1) % rendered.len();
            rendered[li] = format!("<!--ZZSECRET--> {}", rendered[li]);
            let words = &lines[li2];
            rendered[li2] = format!("{} <!--ZZSECRET--> {}", words[0], words[1..].join(" "));
            rendered.insert(
                0,
                format!(
                    "<!-- ikb{eol}:: f:zz [Fact committed] {{\"text\":\"ZZSECRET\",\"visibility\":\"secret\"}}{eol}-->"
                ),
            );
        }
    }
    rendered.join(eol)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_comment_placements_never_leak_into_restricted_answers(
        lines in paragraph_strategy(),
        crlf in any::<bool>(),
        quote_style in 0u8..3,
        placement in 0u8..7,
        target_line in 0usize..8,
        target_word in 0usize..8,
    ) {
        let eol = if crlf { "\r\n" } else { "\n" };
        let bare_para = lines.iter().map(|w| w.join(" ")).collect::<Vec<_>>().join(eol);
        let secret_para = insert_comment(&lines, eol, placement, target_line, target_word);

        let quote = match quote_style {
            0 => lines.iter().map(|w| w.join(" ")).collect::<Vec<_>>().join(" "),
            1 => lines.iter().map(|w| w.join(" ")).collect::<Vec<_>>().join("\n"),
            _ => lines.iter().map(|w| w.join(" ")).collect::<Vec<_>>().join("\r\n"),
        };
        let quote_json = serde_json::to_string(&quote).unwrap();

        let world = format!(
            ":: c:ann [Char committed] {{\"name\":\"Ann\"}}\n\
             :: f:clue [Fact committed] {{\"text\":\"A clue\",\"visibility\":\"common\"}}\n\
             reader_knows(f:clue, 5, reliable) ^r [committed] {{\"spans\":[{{\"doc_id\":\"story/ch01.md\",\"quote\":{quote_json}}}]}}\n"
        );
        let wrap_chapter = |body: &str| {
            format!(
                "# Chapter 1{eol}{eol}\
                 <!-- ikb{eol}\
                 :: e:beat [Event committed] {{\"summary\":\"A beat\",\"t_page\":5,\"actors\":[\"c:ann\"]}}{eol}\
                 -->{eol}\
                 {body}{eol}"
            )
        };

        let bare = Dir::new(&[
            ("iceberg.toml", ""),
            ("world.ikb", &world),
            ("story/ch01.md", &wrap_chapter(&bare_para)),
        ]);
        let hidden_world = format!(r#"{world}
:: wish [Want committed] {{"owner":"c:ann","text":"ZZSECRET","visibility":"secret"}}
believes(c:ann, wish, unaware) ^blind [committed] {{"acquisition":"initial"}}
:: guess [Expectation committed] {{"target":"f:clue","because_of":["e:beat"],"text":"ZZSECRET","outcome":"overturned"}}
e:beat -ends-> wish ^end [committed] {{}}
e:beat -needs-> f:clue ^need [committed] {{}}
:: zz [Scheme committed] {{"name":"ZZSECRET","steps":[{{"name":"cup"}}],"roles":["spy"]}}
plays(e:beat, zz, cup) ^zz_step [committed] {{"implied":true}}
plays(c:ann, zz, spy) ^zz_role [committed] {{"valid_from_page":2}}
"#);
        let hidden = Dir::new(&[
            ("iceberg.toml", ""),
            ("world.ikb", &hidden_world),
            ("story/ch01.md", &wrap_chapter(&secret_para)),
        ]);

        // Both bare and hidden chapters must resolve the wrapped quote cleanly with zero warnings.
        let bare_check = bare.ikb(&["check", "--json"]).exits(0).json();
        let hidden_check = hidden.ikb(&["check", "--json"]).exits(0).json();
        prop_assert_eq!(bare_check["warning_count"].as_u64(), Some(0));
        prop_assert_eq!(hidden_check["warning_count"].as_u64(), Some(0));

        // Restricted answers must match byte-for-byte with and without the hidden comment/secret.
        let restricted: &[&[&str]] = &[
            &["recall", "^r", "--mode", "reader", "--page", "9", "--include-quotes", "--json"],
            &["recall", "e:beat", "--mode", "reader", "--page", "9", "--include-quotes", "--json"],
            &["pov", "c:ann", "--page", "9", "--json"],
            &["find", "cup", "--mode", "reader", "--page", "9", "--json"],
        ];
        for args in restricted {
            let a = bare.ikb(args).exits(0).stdout;
            let b = hidden.ikb(args).exits(0).stdout;
            prop_assert_eq!(&a, &b, "restricted output differed for {:?}:\nbare={}\nhidden={}", args, a, b);
            prop_assert!(!b.contains("ZZSECRET"));
            prop_assert!(!b.contains("\"live\""));
            prop_assert!(!b.contains("\"found_at\""));
        }
    }
}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl McpClient {
    fn start(dir: &Dir, args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ikb"))
            .arg("mcp")
            .args(args)
            .current_dir(dir.path(""))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        let _ = client.send("initialize", json!({"protocolVersion": "2025-11-25"}));
        client
    }

    fn send(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{req}").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        self.send("tools/call", json!({"name": name, "arguments": arguments}))
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn line_start_comment_repro_never_leaks_on_cli_or_locked_mcp() {
    for eol in ["\n", "\r\n"] {
        let world = ":: c:ann [Char committed] {\"name\":\"Ann\"}\n\
                     :: f:clue [Fact committed] {\"text\":\"A clue\",\"visibility\":\"common\"}\n\
                     reader_knows(f:clue, 5, reliable) ^r [committed] {\"spans\":[{\"doc_id\":\"ch01.md\",\"quote\":\"river cup lamp smoke\\nknife cup smoke cup\"}]}\n";
        let bare_md = format!("river cup lamp smoke{eol}knife cup smoke cup{eol}");
        let secret_md =
            format!("river cup lamp smoke{eol}<!--ZZSECRET--> knife cup smoke cup{eol}");

        let bare = Dir::new(&[
            ("iceberg.toml", ""),
            ("world.ikb", world),
            ("ch01.md", &bare_md),
        ]);
        let hidden = Dir::new(&[
            ("iceberg.toml", ""),
            ("world.ikb", world),
            ("ch01.md", &secret_md),
        ]);

        assert_eq!(
            bare.ikb(&["check", "--json"]).exits(0).json()["warning_count"],
            0
        );
        assert_eq!(
            hidden.ikb(&["check", "--json"]).exits(0).json()["warning_count"],
            0
        );

        let cli_a = bare
            .ikb(&[
                "recall",
                "^r",
                "--mode",
                "reader",
                "--page",
                "9",
                "--include-quotes",
                "--json",
            ])
            .exits(0)
            .stdout;
        let cli_b = hidden
            .ikb(&[
                "recall",
                "^r",
                "--mode",
                "reader",
                "--page",
                "9",
                "--include-quotes",
                "--json",
            ])
            .exits(0)
            .stdout;
        assert_eq!(cli_a, cli_b);
        assert!(!cli_b.contains("ZZSECRET"));
        assert!(!cli_b.contains("\"live\""));

        let lock = [
            "--profile",
            "pov-read",
            "--lock-mode",
            "reader",
            "--lock-page",
            "9",
            "--include-quotes",
        ];
        let mut mcp_a = McpClient::start(&bare, &lock);
        let mut mcp_b = McpClient::start(&hidden, &lock);
        for (tool, args) in [
            ("ikb_recall", json!({"record_id": "^r"})),
            ("ikb_find", json!({"query": "clue"})),
            ("ikb_slice", json!({"slice_name": "reader_knows"})),
            ("ikb_mermaid", json!({})),
        ] {
            let a = mcp_a.call(tool, args.clone());
            let b = mcp_b.call(tool, args);
            assert_eq!(a, b, "locked MCP differed for {tool}");
            assert!(!b.to_string().contains("ZZSECRET"));
            assert!(!b.to_string().contains("\"live\""));
        }
    }
}

fn saying_story(
    heard_target: &str,
    heard_how: &str,
    heard_extra: &str,
    nar_target: &str,
    nar_how: &str,
    nar_extra: &str,
    extras: &str,
) -> String {
    format!(
        ":: c:ann [Char committed] {{\"name\":\"Ann\"}}\n\
         :: c:bo [Char committed] {{\"name\":\"Bo\"}}\n\
         :: v:nar [Voice committed] {{\"name\":\"Narrator\",\"person\":\"third\",\"tense\":\"past\"}}\n\
         :: v:bo [Voice committed] {{\"name\":\"Bo telling\",\"char_id\":\"c:bo\"}}\n\
         :: i:zz_img [Image committed] {{\"name\":\"ZZSECRET image\"}}\n\
         :: f:zz_secret [Fact committed] {{\"text\":\"ZZSECRET gate is open\",\"visibility\":\"secret\"}}\n\
         :: f:zz_local [Fact committed] {{\"text\":\"ZZSECRET local rumor\",\"visibility\":\"local\"}}\n\
         :: f:zz_refuter [Fact committed] {{\"text\":\"ZZSECRET refuter\",\"visibility\":\"secret\"}}\n\
         :: o:zz_tube [Object committed] {{\"name\":\"ZZSECRET telescope\",\"concealed\":true}}\n\
         :: o:zz_other [Object committed] {{\"name\":\"ZZSECRET key\",\"concealed\":true}}\n\
         :: p:wall [Place committed] {{\"name\":\"Wall\"}}\n\
         :: e:talk [Event committed] {{\"summary\":\"They meet by the wall\",\"location_id\":\"p:wall\",\"t_page\":2,\"t_story\":2,\"actors\":[\"c:ann\",\"c:bo\"]}}\n\
         says(c:bo, {heard_target}, {heard_how}) ^heard [committed] {{\"event_id\":\"e:talk\",\"words\":\"The gate is locked.\"{heard_extra}}}\n\
         says(v:nar, {nar_target}, {nar_how}) ^nar_strange [committed] {{\"t_page\":3,\"words\":\"A gleaming brass flute.\"{nar_extra}}}\n\
         {extras}"
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn hidden_saying_details_never_change_restricted_views(
        target_pick in 0u8..4,
        how_pick in 0u8..3,
        add_angle in any::<bool>(),
        add_hides in any::<bool>(),
        add_truth_change in any::<bool>(),
        add_bo_narration in any::<bool>(),
    ) {
        let targets = ["f:zz_secret", "f:zz_local", "o:zz_tube", "i:zz_img"];
        let t = targets[target_pick as usize];
        let (how, liken_extra) = match how_pick {
            0 => ("asserts", ""),
            1 => ("denies", ""),
            _ => ("likens", ",\"as\":\"i:zz_img\",\"form\":\"metaphor\",\"ground\":\"ZZGROUND\""),
        };
        let angle_extra = if add_angle {
            ",\"angle\":\"unknowing\",\"recognized_at\":9,\"colored_by\":\"c:ann\""
        } else {
            ""
        };
        let heard_extra = format!("{liken_extra}{angle_extra}");
        let nar_extra = format!("{liken_extra}{angle_extra}");

        let mut extras = String::new();
        if add_hides {
            extras.push_str(
                "says(c:bo, f:zz_secret, hides) ^hide_bo [committed] {\"event_id\":\"e:talk\"}\n\
                 says(v:nar, f:zz_secret, hides) ^hide_nar [committed] {\"t_page\":3}\n",
            );
        }
        if add_truth_change {
            extras.push_str(
                "f:zz_refuter -refutes-> f:zz_secret ^ref [committed] {}\n\
                 delivery(c:bo, initial_fact) ^d_bo [committed] {\"fact_id\":\"f:zz_secret\",\"summary\":\"ZZSECRET\"}\n\
                 believes(c:bo, f:zz_secret, knows_true) ^b_bo [committed] {\"acquisition\":\"initial\",\"delivery_id\":\"^d_bo\"}\n",
            );
        }
        let mut pov_extras = extras.clone();
        if add_bo_narration {
            pov_extras.push_str(
                "says(v:bo, f:zz_secret, asserts) ^bo_nar [committed] {\"event_id\":\"e:talk\",\"words\":\"ZZSECRET narration\"}\n",
            );
        }

        let base_world = saying_story("f:zz_local", "asserts", "", "o:zz_other", "asserts", "", "");
        let pov_mut_world = saying_story(t, how, &heard_extra, t, how, &nar_extra, &pov_extras);
        let reader_mut_world = saying_story(t, how, &heard_extra, t, how, &nar_extra, &extras);

        let base = Dir::new(&[("iceberg.toml", ""), ("world.ikb", &base_world)]);
        let pov_mut = Dir::new(&[("iceberg.toml", ""), ("world.ikb", &pov_mut_world)]);
        let reader_mut = Dir::new(&[("iceberg.toml", ""), ("world.ikb", &reader_mut_world)]);

        let pov_cmds: &[&[&str]] = &[
            &["pov", "c:ann", "--page", "5", "--json"],
            &["pov", "c:ann", "--page", "5", "--place", "p:wall", "--limit", "4", "--json"],
            &["slice", "trace_back", "^heard", "--mode", "pov", "--pov", "c:ann", "--page", "5", "--limit", "2", "--json"],
            &["recall", "^heard", "--mode", "pov", "--pov", "c:ann", "--page", "5", "--json"],
            &["find", "gate", "--mode", "pov", "--pov", "c:ann", "--page", "5", "--json"],
            &["find", "ZZSECRET", "--mode", "pov", "--pov", "c:ann", "--page", "5", "--json"],
        ];
        for args in pov_cmds {
            let a = base.ikb(args).exits(0).stdout;
            let b = pov_mut.ikb(args).exits(0).stdout;
            prop_assert_eq!(&a, &b, "POV output differed for {:?}", args);
            for forbidden in ["ZZSECRET", "ZZGROUND", "zz_secret", "zz_local", "zz_tube", "zz_img", "unknowing", "\"colored_by\":\"", "denies", "likens"] {
                prop_assert!(!b.contains(forbidden), "POV leaked {forbidden}: {b}");
            }
        }

        let reader_cmds: &[&[&str]] = &[
            &["recall", "^heard", "--mode", "reader", "--page", "5", "--json"],
            &["recall", "^nar_strange", "--mode", "reader", "--page", "5", "--json"],
            &["find", "flute", "--mode", "reader", "--page", "5", "--json"],
            &["find", "ZZSECRET", "--mode", "reader", "--page", "5", "--json"],
        ];
        for args in reader_cmds {
            let a = base.ikb(args).exits(0).stdout;
            let b = reader_mut.ikb(args).exits(0).stdout;
            prop_assert_eq!(&a, &b, "Reader output differed for {:?}", args);
            for forbidden in ["ZZSECRET", "ZZGROUND", "zz_secret", "zz_local", "zz_tube", "zz_img", "unknowing", "\"colored_by\":\"", "denies", "likens"] {
                prop_assert!(!b.contains(forbidden), "Reader leaked {forbidden}: {b}");
            }
        }
    }
}

#[test]
fn saying_non_interference_holds_on_cli_and_locked_mcp() {
    let story_a = saying_story(
        "f:zz_secret",
        "denies",
        ",\"angle\":\"refusing\",\"colored_by\":\"c:bo\"",
        "o:zz_tube",
        "asserts",
        ",\"angle\":\"unknowing\",\"recognized_at\":7,\"colored_by\":\"c:ann\"",
        "delivery(c:bo, initial_fact) ^d_bo [committed] {\"fact_id\":\"f:zz_secret\",\"summary\":\"ZZSECRET\"}\n\
         believes(c:bo, f:zz_secret, knows_true) ^b_bo [committed] {\"acquisition\":\"initial\",\"delivery_id\":\"^d_bo\"}\n\
         says(c:bo, f:zz_secret, hides) ^hide_bo [committed] {\"event_id\":\"e:talk\"}\n\
         says(v:nar, f:zz_secret, hides) ^hide_nar [committed] {\"t_page\":3}\n\
         says(v:bo, f:zz_secret, asserts) ^bo_nar [committed] {\"event_id\":\"e:talk\",\"words\":\"ZZSECRET bo narration\"}\n\
         c:ann -depends_on-> c:bo + e:talk ^step [committed] {\"props\":{\"ground\":\"ZZSECRET\"},\"valid_from_page\":1}\n\
         c:ann -caused_by-> c:bo + e:talk ^jc [committed] {\"valid_from_page\":1}\n\
         c:ann -counts_against-> e:talk ^objection [committed] {\"valid_from_page\":1}\n\
         c:bo -counts_against-> ^objection ^rebut [committed] {\"valid_from_page\":1}\n\
         says(c:bo, ^step, denies) ^dissent [committed] {\"event_id\":\"e:talk\",\"words\":\"ZZSECRET\"}\n\
         :: k:style [Constraint committed] {\"name\":\"ZZSECRET\",\"statement\":\"ZZSECRET\",\"layer\":\"style\"}\n\
         v:nar -bound_by-> k:style ^style [committed] {}\n\
         e:talk -violates-> k:style ^v_style [committed] {\"props\":{\"public\":true},\"valid_from_page\":1}\n",
    );
    let story_b = saying_story(
        "o:zz_other",
        "asserts",
        "",
        "f:zz_local",
        "likens",
        ",\"as\":\"i:zz_img\",\"form\":\"metaphor\",\"ground\":\"ZZGROUND\"",
        "",
    );
    // For reader mode, exclude ^bo_nar (which IS a dated narrator saying shown to readers) so the
    // two stories differ only in hidden fields, hides, targets, and how.
    let story_a_reader = story_a.replace(
        "says(v:bo, f:zz_secret, asserts) ^bo_nar [committed] {\"event_id\":\"e:talk\",\"words\":\"ZZSECRET bo narration\"}\n",
        "",
    );

    let dir_a = Dir::new(&[("iceberg.toml", ""), ("world.ikb", &story_a)]);
    let dir_a_reader = Dir::new(&[("iceberg.toml", ""), ("world.ikb", &story_a_reader)]);
    let dir_b = Dir::new(&[("iceberg.toml", ""), ("world.ikb", &story_b)]);

    // Asking for hidden targets directly fails identically in both stories on CLI.
    for target in [
        "f:zz_secret",
        "o:zz_tube",
        "o:zz_other",
        "i:zz_img",
        "^hide_bo",
        "^step",
        "^jc",
        "^objection",
        "^rebut",
        "^dissent",
        "k:style",
        "^v_style",
        "^hide_nar",
        "^bo_nar",
    ] {
        let a = dir_a.ikb(&[
            "recall", target, "--mode", "pov", "--pov", "c:ann", "--page", "5", "--json",
        ]);
        let b = dir_b.ikb(&[
            "recall", target, "--mode", "pov", "--pov", "c:ann", "--page", "5", "--json",
        ]);
        assert_ne!(a.code, 0, "POV unexpectedly recalled {target}");
        assert_eq!(a.code, b.code, "exit code differed for {target}");
        assert_eq!(a.stdout, b.stdout, "refusal differed for {target}");
    }

    // Locked MCP in POV mode: byte-for-byte identical across all tools, including probing hidden IDs.
    let pov_lock = [
        "--profile",
        "pov-read",
        "--lock-mode",
        "pov",
        "--lock-pov",
        "c:ann",
        "--lock-page",
        "5",
    ];
    let mut mcp_pov_a = McpClient::start(&dir_a, &pov_lock);
    let mut mcp_pov_b = McpClient::start(&dir_b, &pov_lock);
    for (tool, args) in [
        ("ikb_pov", json!({})),
        ("ikb_pov", json!({"place_id":"p:wall","limit":2})),
        ("ikb_pov", json!({"place_id":"v:bo","limit":1})),
        (
            "ikb_slice",
            json!({"slice_name":"trace_back","target_id":"^heard","limit":2}),
        ),
        (
            "ikb_slice",
            json!({"slice_name":"trace_forward","target_id":"f:zz_secret"}),
        ),
        ("ikb_find", json!({"query": "gate"})),
        ("ikb_find", json!({"query": "ZZSECRET"})),
        (
            "ikb_slice",
            json!({"slice_name": "what_knows", "target_id": "c:ann"}),
        ),
        ("ikb_mermaid", json!({})),
    ] {
        let a = mcp_pov_a.call(tool, args.clone());
        let b = mcp_pov_b.call(tool, args.clone());
        assert_eq!(a, b, "locked POV MCP differed for {tool} {args}");
        let raw = a.to_string();
        for forbidden in [
            "ZZSECRET",
            "ZZGROUND",
            "f:zz_secret",
            "o:zz_other",
            "denies",
            "refusing",
        ] {
            assert!(
                !raw.contains(forbidden),
                "locked POV MCP leaked {forbidden}: {raw}"
            );
        }
    }

    // Locked MCP in Reader mode: byte-for-byte identical, including probing hidden targets behind heard/read words.
    let reader_lock = [
        "--profile",
        "pov-read",
        "--lock-mode",
        "reader",
        "--lock-page",
        "5",
    ];
    let mut mcp_r_a = McpClient::start(&dir_a_reader, &reader_lock);
    let mut mcp_r_b = McpClient::start(&dir_b, &reader_lock);
    for (tool, args) in [
        ("ikb_recall", json!({"record_id": "^heard"})),
        ("ikb_recall", json!({"record_id": "^nar_strange"})),
        ("ikb_recall", json!({"record_id": "o:zz_tube"})),
        ("ikb_recall", json!({"record_id": "f:zz_local"})),
        ("ikb_recall", json!({"record_id": "^hide_nar"})),
        ("ikb_find", json!({"query": "flute"})),
        ("ikb_find", json!({"query": "ZZSECRET"})),
        ("ikb_slice", json!({"slice_name": "reader_knows"})),
        ("ikb_mermaid", json!({})),
    ] {
        let a = mcp_r_a.call(tool, args.clone());
        let b = mcp_r_b.call(tool, args.clone());
        assert_eq!(a, b, "locked Reader MCP differed for {tool} {args}");
        let raw = a.to_string();
        for forbidden in [
            "ZZSECRET",
            "ZZGROUND",
            "o:zz_tube",
            "f:zz_local",
            "i:zz_img",
            "unknowing",
            "colored_by",
            "denies",
            "likens",
        ] {
            assert!(
                !raw.contains(forbidden),
                "locked Reader MCP leaked {forbidden}: {raw}"
            );
        }
    }
}
