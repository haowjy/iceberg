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
        let hidden = Dir::new(&[
            ("iceberg.toml", ""),
            ("world.ikb", &world),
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
