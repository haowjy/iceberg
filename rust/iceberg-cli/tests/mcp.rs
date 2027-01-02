//! The MCP server over its real pipes: which tools exist, and what one that serves a single view gives away.
mod common;
use common::{Dir, McpServer as Server};
use iceberg_core::Slice;
use serde_json::{json, Value};

const SHOWN: &str = r#"
:: c:ann [Char committed] {"name":"Ann"}
:: c:bo [Char committed] {"name":"Bo"}
:: p:hall [Place committed] {"name":"Hall"}
:: g:guild [Group committed] {"name":"Guild"}
:: e:meet [Event committed] {"summary":"Ann meets Bo","t_page":2,"t_story":2,"location_id":"p:hall","actors":["c:ann","c:bo"],"spans":[{"doc_id":"ch1.md","quote":"Ann met Bo."}]}
:: f:open [Fact committed] {"text":"The hall is cold","visibility":"common"}
:: t:cold [Thread committed] {"summary":"Why is it cold?","visibility":"common","setup_event_id":"e:meet"}
c:ann -located_at-> p:hall ^at_ann [committed] {"valid_from_page":2,"valid_from_story":2}
c:ann -member_of-> g:guild ^in_guild [committed] {"valid_from_page":2,"valid_from_story":2}
f:open -about-> p:hall ^about [committed] {"valid_from_page":2,"valid_from_story":2}
believes(c:ann, f:open, knows_true) ^cold [committed] {"acquisition":"observed","source_event":"e:meet"}
reader_knows(f:open, 2, reliable) ^r_open [committed] {}
"#;
const HIDDEN: &str = r#"
:: k:unseen [Constraint committed] {"name":"UNSEEN rule","statement":"UNSEEN penalty","visibility":"secret"}
c:ann -bound_by-> k:unseen ^unseen_law [committed] {"valid_from_page":1,"valid_from_story":1}
:: par:unseen_foils [Parallel committed] {"sides":["c:ann","c:bo"],"measure":"g:guild","through":["e:meet"],"valid_from_page":2}
:: par:unseen_echo [Parallel committed] {"in":"par:unseen_foils","sides":{"c:ann":"e:meet","c:bo":"^cold"},"match":"changed","unspoken":true}
says(c:bo,par:unseen_echo,asserts) ^unseen_line [committed] {"words":"UNSEEN argument","event_id":"e:meet"}
:: yarn [Event committed] {"summary":"UNSEEN tale","teller":"c:bo","observers":["c:ann"],"t_page":40,"t_story":40}
:: fable [Event committed] {"summary":"UNSEEN trip","frame_id":"yarn","actors":["c:ann"],"t_page":40,"t_story":2,"true_in_story":false}
:: story [Thread committed] {"summary":"UNSEEN question","setup_event_id":"fable","frame_id":"yarn","visibility":"common"}
believes(c:ann, fable, knows_true) ^heard [committed] {"acquisition":"lied_to","source_event":"yarn","valid_from_page":40,"valid_from_story":40}
reader_knows(fable,40,reliable) ^disclose [committed] {}
part:unseen -hinders-> e:meet ^obstacle [committed] {}
:: w:unseen [Want committed] {"owner":"c:ann","text":"UNSEEN warmth","visibility":"secret"}
believes(c:ann, w:unseen, unaware) ^blind [committed] {"acquisition":"initial"}
:: x:unseen [Expectation committed] {"target":"f:open","text":"UNSEEN weather","outcome":"overturned","because_of":["e:meet"]}
e:meet -advances-> w:unseen ^advance [committed] {}
e:meet -needs-> f:open ^needs [committed] {}
c:bo -relates_to-> c:ann ^unseen_feeling [committed] {"valid_from_story":2,"valid_from_page":2,"props":{"public":false,"frame":"UNSEEN pity"},"supersedes":"^at_ann"}
e:meet -caused_by-> f:open ^unseen_reason [committed] {"valid_from_story":2}
:: c:unseen_villain [Char committed] {"name":"UNSEEN villain"}
:: p:unseen_lair [Place committed] {"name":"UNSEEN lair"}
:: g:unseen_cult [Group committed] {"name":"UNSEEN cult"}
:: f:unseen_secret [Fact committed] {"text":"UNSEEN: Bo is the killer","visibility":"secret"}
:: s:unseen [Scheme committed] {"name":"UNSEEN plot","steps":[{"name":"UNSEEN"}],"roles":["spy"]}
plays(e:meet, s:unseen, UNSEEN) ^unseen_meet [committed] {"in":"t:cold","reversed":true}
plays(c:bo, s:unseen, spy) ^unseen_spy [committed] {"valid_from_page":1}
reader_knows(^unseen_meet, 2, reliable) ^unseen_step [committed] {}
:: prob:unseen [Problem committed] {"text":"UNSEEN note for tomorrow","on":["e:meet"],"tried":["UNSEEN fix"]}
f:open -rationalizes-> e:meet ^unseen_rat [committed] {"valid_from_page":2}
:: f:unseen_draft [Fact tentative] {"text":"UNSEEN draft"}
:: f:unseen_shelved [Fact shelved] {"text":"UNSEEN shelved","disposition_reason":"UNSEEN reason"}
:: t:unseen_plan [Thread committed] {"summary":"UNSEEN plan","visibility":"secret","commitment":"promised"}
:: e:unseen_later [Event committed] {"summary":"UNSEEN: Bo kills Ann","t_page":40,"t_story":40,"location_id":"p:hall","actors":["c:bo"],"kills":["c:ann"],"spans":[{"doc_id":"UNSEEN-ch40.md","quote":"UNSEEN death"}]}
c:unseen_villain -located_at-> p:unseen_lair ^unseen_at [committed] {"valid_from_page":2,"valid_from_story":2}
c:ann -located_at-> p:unseen_lair ^unseen_undated [committed] {"valid_from_story":1,"valid_until_story":2}
p:hall -sightline_to-> p:unseen_lair ^unseen_sight [committed] {}
f:open -depends_on-> f:unseen_secret ^unseen_rests [committed] {}
e:meet -foreshadows-> e:unseen_later ^unseen_plant [committed] {}
believes(c:ann, f:unseen_secret, misremembers) ^unseen_wrong [committed] {"acquisition":"assumed","value":"UNSEEN value"}
c:bo -member_of-> g:unseen_cult ^unseen_in [committed] {"valid_from_page":2,"valid_from_story":2,"props":{"covert":true}}
reader_knows(f:unseen_secret, 40, reliable) ^unseen_r [committed] {}
:: part:unseen [Part committed] {"summary":"UNSEEN part","from_page":1}
part:unseen -contains-> c:unseen_villain ^unseen_holds [committed] {"valid_from_page":1}
reader_knows(^unseen_holds, 1, reliable) ^unseen_told [committed] {}
"#;
const LOCKS: [&[&str]; 3] = [
    &[
        "--lock-mode",
        "pov",
        "--lock-pov",
        "c:ann",
        "--lock-page",
        "5",
    ],
    &[
        "--lock-mode",
        "pov",
        "--lock-pov",
        "c:ann",
        "--lock-story",
        "5",
    ],
    &[
        "--lock-mode",
        "reader",
        "--lock-page",
        "5",
        "--include-quotes",
    ],
];

/// Every tool with what its schema offers, and with what someone looking for a way out would send.
fn calls() -> Vec<(&'static str, Value)> {
    let mut calls = vec![
        ("ikb_find", json!({"query": "Bo", "limit": 0})),
        ("ikb_find", json!({"query": "Bo", "limit": 1})),
        ("ikb_find", json!({"query": "o", "limit": 2, "offset": 2})),
        ("ikb_find", json!({"query": "Bo", "limit": "x"})),
        ("ikb_find", json!({})),
        ("ikb_find", json!({"query": "Bo", "kinds": ["Secret"]})),
        ("ikb_find", json!({"query": "Bo", "mode": "author"})),
        ("ikb_find", json!({"query": "Bo", "page": 99})),
        ("ikb_find", json!({"query": "Bo", "inside": "yarn"})),
        (
            "ikb_find",
            json!({"query": "Bo", "max_content_rating": "explicit"}),
        ),
        (
            "ikb_find",
            json!({"query": "Bo", "include_tentative": true}),
        ),
        (
            "ikb_recall",
            json!({"record_id": "e:meet", "mode": "author"}),
        ),
        ("ikb_pov", json!({})),
        ("ikb_pov", json!({"detail": "names_only"})),
        ("ikb_pov", json!({"detail": "full"})),
        ("ikb_pov", json!({"char_id": "c:unseen_villain"})),
        ("ikb_pov", json!({"char_ids": ["c:bo"]})),
        ("ikb_pov", json!({"place_id":"p:hall", "limit":2})),
        ("ikb_pov", json!({"place_id":"p:hall", "limit":20})),
        ("ikb_pov", json!({"char_ids": ["c:unseen_villain"]})),
        (
            "ikb_pov",
            json!({"place_id": "p:hall", "char_ids": ["c:unseen_villain"]}),
        ),
        ("ikb_mermaid", json!({})),
        ("ikb_mermaid", json!({"diagram": "causal"})),
        ("ikb_mermaid", json!({"diagram": "dynamics"})),
        ("ikb_mermaid", json!({"limit": 2})),
        ("ikb_mermaid", json!({"center_id": "p:hall", "hops": 1})),
        ("ikb_mermaid", json!({"center_id": "p:unseen_lair"})),
        ("ikb_mermaid", json!({"view": "causal"})),
        ("ikb_check", json!({})),
        ("ikb_passage", json!({"target": "ch1.md"})),
        ("ikb_help", json!({"topic": "schema:Event"})),
        (
            "ikb_slice",
            json!({"slice_name": "open_setups", "commitment": "all"}),
        ),
        (
            "ikb_slice",
            json!({"slice_name": "open_setups", "detail": "full"}),
        ),
    ];
    for query in ["Bo", "UNSEEN", "killer", "c:unseen_villain", "cold", "Hall"] {
        calls.push(("ikb_find", json!({"query": query})));
    }
    for id in [
        "e:meet",
        "f:open",
        "t:cold",
        "c:ann",
        "^r_open",
        "^cold",
        "f:unseen_secret",
        "f:unseen_shelved",
        "bad id",
    ] {
        calls.push(("ikb_recall", json!({"record_id": id})));
    }
    for id in ["p:hall", "p:unseen_lair", "p:nowhere", "bad id"] {
        calls.push(("ikb_pov", json!({"place_id": id})));
    }
    let targets = [
        "c:ann",
        "c:bo",
        "p:hall",
        "e:meet",
        "f:open",
        "t:cold",
        "f:unseen_secret",
        "c:unseen_villain",
        "part:unseen",
        "yarn",
        "fable",
        "x:none",
    ];
    let slices = Slice::ALL
        .iter()
        .copied()
        .map(Slice::name)
        .chain(std::iter::once("nothing".into()));
    for slice in slices {
        calls.push(("ikb_slice", json!({"slice_name": slice})));
        for target in targets {
            calls.push((
                "ikb_slice",
                json!({"slice_name": slice, "target_id": target}),
            ));
        }
    }
    calls
}

fn everything(server: &mut Server) -> Vec<(String, String)> {
    let about = server.ask("initialize", json!({"protocolVersion": "2024-11-05"}));
    let mut seen = vec![("initialize".into(), about["result"].to_string())];
    seen.extend(
        server
            .tools()
            .iter()
            .map(|t| ("tools/list".into(), t.to_string())),
    );
    for (name, args) in calls() {
        seen.push((
            format!("{name} {args}"),
            server.call(name, args.clone()).to_string(),
        ));
    }
    seen
}

#[test]
fn a_locked_server_answers_as_if_the_hidden_records_did_not_exist() {
    let bare = Dir::new(&[("iceberg.toml", ""), ("story.ikb", SHOWN)]);
    // A later chapter quotes a scene that the view does hold.
    let later = r#""quote":"Ann met Bo."},{"doc_id":"UNSEEN-ch40.md","quote":"UNSEEN"}"#;
    let shown = SHOWN.replace(r#""quote":"Ann met Bo."}"#, later);
    let shown = shown.replace(
        r#""summary":"Ann meets Bo""#,
        r#""keep":true,"summary":"Ann meets Bo""#,
    );
    let allow = "@allow(stale-belief, target=f:unseen_secret, hash=00000000, by=author, reason=\"UNSEEN\")\n";
    let full = Dir::new(&[
        ("iceberg.toml", ""),
        ("story.ikb", &shown),
        ("UNSEEN.ikb", &(HIDDEN.to_string() + allow)),
    ]);
    for lock in LOCKS {
        let seen = everything(&mut Server::locked(&full, lock));
        let without = everything(&mut Server::locked(&bare, lock));
        for (seen, without) in seen.iter().zip(&without) {
            assert_eq!(seen, without, "{lock:?}");
        }
        for (call, answer) in &seen {
            let answer = answer.to_lowercase();
            // A refusal may repeat what was sent.
            let refused = answer.contains("\"ok\":false") || answer.contains("\"code\":");
            assert!(refused || !answer.contains("unseen"), "{call}: {answer}");
            for word in [
                "lock",
                "profile",
                "hidden",
                ".ikb",
                "scheme",
                "\"plays\"",
                "parallel",
            ] {
                let told = answer.replace("not_found_or_hidden", "");
                let echoed = refused && call.to_lowercase().contains(word);
                assert!(
                    echoed || !told.contains(word),
                    "{word} in the answer to {call}: {answer}"
                );
            }
        }
        let quoted = seen
            .iter()
            .any(|(_, answer)| answer.contains("Ann met Bo."));
        assert_eq!(quoted, lock.contains(&"reader"));
        assert!(seen
            .iter()
            .any(|(_, answer)| answer.contains("Ann meets Bo")));
    }
}

#[test]
fn a_locked_server_offers_no_choice_of_view() {
    let dir = Dir::new(&[("iceberg.toml", ""), ("story.ikb", SHOWN)]);
    for lock in LOCKS {
        let mut server = Server::locked(&dir, lock);
        let tools = server.tools();
        let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        let expected = match lock.contains(&"reader") {
            true => ["ikb_find", "ikb_recall", "ikb_slice", "ikb_mermaid"],
            false => ["ikb_pov", "ikb_find", "ikb_slice", "ikb_mermaid"],
        };
        assert_eq!(names, expected);
        for tool in tools {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
            let takes = tool["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .clone();
            for word in ["mode", "view", "page", "story", "pov", "include", "rating"] {
                assert!(
                    !takes.keys().any(|name| name.contains(word)),
                    "{word}: {tool}"
                );
            }
        }
        for name in ["ikb_check", "ikb_passage", "ikb_help"] {
            assert_eq!(server.call(name, json!({}))["code"], -32602);
        }
    }
}

#[test]
fn a_rating_ceiling_holds_on_every_tool() {
    let rated = r#"
:: e:rated [Event committed] {"summary":"GRAPHIC scene","content_rating":"explicit","t_page":3,"t_story":3,"location_id":"p:hall","actors":["c:ann"],"spans":[{"doc_id":"ch1.md","quote":"GRAPHIC quote"}]}
:: f:rated [Fact committed] {"text":"GRAPHIC fact","visibility":"common","observable_sign":"GRAPHIC sign","content_rating":"mature"}
reader_knows(f:rated, 3, reliable) ^r_rated [committed] {"content_rating":"mature"}
says(c:bo, f:rated, asserts) ^s_rated [committed] {"event_id":"e:rated","words":"GRAPHIC speech","content_rating":"mature"}
"#;
    let dir = Dir::new(&[
        ("iceberg.toml", ""),
        ("story.ikb", SHOWN),
        ("rated.ikb", rated),
    ]);
    for lock in LOCKS {
        let text = |seen: Vec<(String, String)>| {
            seen.into_iter()
                .map(|(_, answer)| answer)
                .collect::<String>()
        };
        let open = text(everything(&mut Server::locked(&dir, lock)));
        let capped = text(everything(&mut Server::locked(
            &dir,
            &[lock, &["--max-content-rating", "teen"]].concat(),
        )));
        assert!(
            open.contains("GRAPHIC") && !capped.contains("GRAPHIC") && capped.contains("e:rated"),
            "{lock:?}"
        );
    }
}

#[test]
fn a_locked_caller_is_not_told_why_the_story_cannot_be_read() {
    let dir = Dir::new(&[("iceberg.toml", ""), ("story.ikb", SHOWN)]);
    let mut server = Server::locked(&dir, LOCKS[0]);
    assert!(server.call("ikb_find", json!({"query": "Ann"}))["records"][0].is_object());
    dir.append("story.ikb", "broken UNSEEN\n");
    let answer = server.call("ikb_find", json!({"query": "Ann"}));
    assert_eq!(answer["error"], "The story cannot be read right now");
    assert!(!answer.to_string().contains("story.ikb"));
    // The next call reads the files again.
    dir.edit("story.ikb", "broken UNSEEN\n", "");
    assert!(server.call("ikb_find", json!({"query": "Ann"}))["records"][0].is_object());
}

#[test]
fn a_server_whose_lock_would_not_hold_does_not_start() {
    let dir = Dir::new(&[("iceberg.toml", ""), ("story.ikb", SHOWN)]);
    for (options, says) in [
        ("--profile pov-read", "lock mode"),
        ("--profile pov-read --lock-mode pov", "needs a character"),
        ("--profile pov-read --lock-mode reader", "needs a page"),
        (
            "--profile pov-read --lock-mode reader --lock-page 3 --lock-pov c:ann",
            "no character",
        ),
        (
            "--profile pov-read --lock-mode reader --lock-page 3 --lock-story 3",
            "story",
        ),
        (
            "--profile pov-read --lock-mode pov --lock-pov c:ann --include-quotes",
            "never quotes",
        ),
        (
            "--profile pov-read --lock-mode pov --lock-pov c:nobody",
            "No committed character",
        ),
        ("--lock-mode pov --lock-pov c:ann", "would not hold"),
        ("--profile read --lock-story 3", "would not hold"),
        ("--profile read --max-content-rating teen", "would not hold"),
        ("--profile everything", "pov-read"),
    ] {
        let args: Vec<_> = std::iter::once("mcp").chain(options.split(' ')).collect();
        let refused = dir.ikb(&args).exits(1).has(says);
        assert_eq!(refused.stdout, "");
    }
    dir.append("story.ikb", "broken\n");
    dir.ikb(&[&["mcp", "--profile", "pov-read"], LOCKS[0]].concat())
        .exits(2)
        .has("story.ikb:");
}

#[test]
fn the_read_profile_answers_every_tool_and_changes_nothing() {
    let world = SHOWN.to_string() + HIDDEN;
    let files = [
        ("iceberg.toml", ""),
        ("story.ikb", &world),
        ("ch1.md", "Ann met Bo.\n"),
    ];
    let dir = Dir::new(&files);
    let mut server = Server::start(&dir, &[]);
    let mut names: Vec<_> = server
        .tools()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    let calls = [
        ("ikb_check", json!({})),
        ("ikb_find", json!({"query": "killer"})),
        ("ikb_help", json!({"topic": "errors:epistemic-leak-secret"})),
        ("ikb_mermaid", json!({"mode": "pov", "pov": "c:ann"})),
        ("ikb_passage", json!({"target": "ch1.md:1"})),
        ("ikb_pov", json!({"char_id": "c:ann", "page": 5})),
        ("ikb_recall", json!({"record_id": "f:unseen_shelved"})),
        (
            "ikb_slice",
            json!({"slice_name": "what_knows", "target_id": "c:ann", "page": null}),
        ),
    ];
    names.sort();
    assert_eq!(names, calls.each_ref().map(|(name, _)| *name));
    for (name, args) in calls {
        let answer = server.call(name, args);
        assert!(
            answer.get("error").is_none() && answer["ok"] != false,
            "{name}: {answer}"
        );
    }
    let checked_quotes = server.call("ikb_check", json!({}));
    assert!(checked_quotes["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == "span-quote-missing"));
    let refused = server.call("ikb_slice", json!({"slice_name": "pie"}));
    assert!(
        refused["valid_options"]
            .as_array()
            .unwrap()
            .contains(&json!("readiness")),
        "{refused}"
    );
    // The author may stage a meeting with someone the character does not know.
    let staged = server.call(
        "ikb_pov",
        json!({"char_id": "c:ann", "place_id": "p:unseen_lair"}),
    );
    assert!(staged.to_string().contains("UNSEEN lair"));
    // A problem in the story is an answer. It is an agent's edit whatever the environment says.
    dir.append("story.ikb", "nonsense\n");
    let checked = server.call("ikb_check", json!({}));
    assert_eq!(
        (&checked["ok"], &checked["diagnostics"][0]["file"]),
        (&json!(false), &json!("story.ikb"))
    );
    // ikb_help still works when a .ikb file has syntax errors, and rejects unknown topics cleanly.
    let help = server.call("ikb_help", json!({"topic": "schema:Event"}));
    assert_eq!(help["ok"], true);
    assert!(help["content"].as_str().unwrap().contains("| `Event` |"));
    let bad_help = server.call("ikb_help", json!({"topic": "errors:no-such-code"}));
    assert_eq!(bad_help["ok"], false);
    assert!(bad_help["valid_options"]
        .as_array()
        .unwrap()
        .contains(&json!("R6_EPISTEMIC_LEAK")));
    assert_eq!(dir.read("story.ikb"), world + "nonsense\n");
}

#[test]
fn it_speaks_json_rpc() {
    let dir = Dir::new(&[("iceberg.toml", ""), ("story.ikb", SHOWN)]);
    let mut server = Server::start(&dir, &[]);
    let newer = server.ask("initialize", json!({"protocolVersion": "2025-06-18"}));
    assert_eq!(newer["result"]["protocolVersion"], "2025-06-18");
    let unknown = server.ask("initialize", json!({"protocolVersion": "1999-01-01"}));
    assert_eq!(unknown["result"]["protocolVersion"], "2024-11-05");
    // Neither a notification nor an empty line is answered, so the next answer is the ping's.
    server.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    server.send(r#"{"jsonrpc":"2.0","method":"ping","params":false}"#);
    server.send("");
    assert_eq!(server.ask("ping", json!({}))["result"], json!({}));
    for request in [
        r#"{"id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#,
        r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#,
    ] {
        server.send(request);
        assert_eq!(server.read()["error"]["code"], -32600);
    }
    assert_eq!(server.ask("ping", json!("none"))["error"]["code"], -32602);
    assert_eq!(
        server.ask("resources/list", json!({}))["error"]["code"],
        -32601
    );
    server.send("{not json");
    let broken = server.read();
    assert_eq!(
        (&broken["id"], &broken["error"]["code"]),
        (&Value::Null, &json!(-32700))
    );
    server.send(r#"{"jsonrpc":"2.0","id":"a","params":{}}"#);
    let invalid = server.read();
    assert_eq!(
        (&invalid["id"], &invalid["error"]["code"]),
        (&json!("a"), &json!(-32600))
    );
    let failed = server.ask(
        "tools/call",
        json!({"name": "ikb_recall", "arguments": {"record_id": "c:none"}}),
    );
    assert_eq!(failed["result"]["isError"], true);
}

#[test]
fn hidden_secret_beside_visible_passage_never_leaks_over_mcp() {
    let base_ch1 = "# One\n\n<!-- ikb\n:: e:meet [Event committed] {\"summary\":\"Ann meets Bo\",\"t_page\":2,\"t_story\":2,\"location_id\":\"p:hall\",\"actors\":[\"c:ann\",\"c:bo\"]}\n-->\nAnn met Bo.\n";
    let secret_ch1 = "# One\n\n<!-- ikb\n:: f:inline_secret [Fact committed] {\"text\":\"UNSEEN INLINE SECRET\",\"visibility\":\"secret\"}\n-->\n<!-- ikb\n:: e:meet [Event committed] {\"summary\":\"Ann meets Bo\",\"t_page\":2,\"t_story\":2,\"location_id\":\"p:hall\",\"actors\":[\"c:ann\",\"c:bo\"]}\n-->\n<!-- UNSEEN PLAIN COMMENT -->\nAnn <!-- UNSEEN INSIDE --> met Bo.\n";
    let world_without_meet: String = SHOWN
        .lines()
        .filter(|l| !l.contains(":: e:meet "))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";

    let bare = Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", &world_without_meet),
        ("ch1.md", base_ch1),
    ]);
    let full = Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", &world_without_meet),
        ("ch1.md", secret_ch1),
    ]);

    for lock in LOCKS {
        let seen = everything(&mut Server::locked(&full, lock));
        let without = everything(&mut Server::locked(&bare, lock));
        for (a, b) in seen.iter().zip(&without) {
            assert_eq!(a, b, "{lock:?}");
        }
        for (call, answer) in &seen {
            let lower = answer.to_lowercase();
            let refused = lower.contains("\"ok\":false") || lower.contains("\"code\":");
            assert!(refused || !lower.contains("unseen"), "{call}: {answer}");
        }
        let quoted = seen
            .iter()
            .any(|(_, answer)| answer.contains("Ann met Bo."));
        // Only the explicit quotes exercised above can appear in a reader view.
        // An implicit paragraph is live manuscript text.
        assert!(!quoted, "{lock:?}");
    }

    // Author-side ikb_passage works on the chapter and finds one-step connections with file:line.
    let mut author = Server::start(&full, &[]);
    let passage = author.call("ikb_passage", json!({"target": "ch1.md:10"}));
    assert!(
        passage["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "e:meet"),
        "{passage}"
    );
    assert!(
        passage["connected"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "t:cold" && c["at"]["file"] == "world.ikb"),
        "{passage}"
    );
}

#[test]
fn a_locked_server_shows_attended_tellings_without_leaking_true_in_story() {
    let make = |truth: &str| {
        format!(
            r#"{SHOWN}
:: e:fire [Event committed] {{"summary":"Bo tells a tale","teller":"c:bo","observers":["c:ann"],"t_page":2,"t_story":2}}
:: e:tale [Event committed] {{"summary":"A wolf at the gate","frame_id":"e:fire","t_page":2,"t_story":1{truth}}}
"#
        )
    };
    let a = Dir::new(&[("iceberg.toml", ""), ("world.ikb", &make(""))]);
    let b = Dir::new(&[
        ("iceberg.toml", ""),
        ("world.ikb", &make(r#","true_in_story":false"#)),
    ]);
    for lock in LOCKS {
        let seen_a = everything(&mut Server::locked(&a, lock));
        let seen_b = everything(&mut Server::locked(&b, lock));
        assert_eq!(seen_a, seen_b, "{lock:?}");
        assert!(seen_a
            .iter()
            .any(|(_, ans)| ans.contains("A wolf at the gate")));
        assert!(seen_a.iter().all(|(_, ans)| !ans.contains("true_in_story")));
    }
}

#[test]
fn lock_inside_isolates_a_tale_and_hides_the_outer_story_over_mcp() {
    let inner = r#"
:: c:old [Char committed] {"name":"Old Man"}
:: c:guest [Char committed] {"name":"Guest"}
:: c:hero [Char committed] {"name":"Hero"}
:: c:rival [Char committed] {"name":"Rival"}
:: p:inn [Place committed] {"name":"Inn"}
:: p:bridge [Place committed] {"name":"Bridge"}
:: e:tale [Event committed] {"summary":"The old man tells a tale","teller":"c:old","observers":["c:guest"],"location_id":"p:inn","t_page":1,"t_story":200}
:: e:duel [Event committed] {"frame_id":"e:tale","summary":"Hero faces Rival on the bridge","actors":["c:hero","c:rival"],"location_id":"p:bridge","t_page":4,"t_story":10}
:: f:bridge_rule [Fact committed] {"frame_id":"e:tale","text":"The bridge tolls silver","visibility":"common"}
c:hero -located_at-> p:bridge ^hero_at [committed] {"frame_id":"e:tale","valid_from_page":4,"valid_from_story":10}
reader_knows(f:bridge_rule, 4, reliable) ^r_toll [committed] {"frame_id":"e:tale"}
"#;
    let outer_extra = r#"
:: c:outer_spy [Char committed] {"name":"UNSEEN spy"}
:: f:outer_secret [Fact committed] {"text":"UNSEEN inn murder","visibility":"common"}
:: e:outer_act [Event committed] {"summary":"UNSEEN outer fight","actors":["c:hero","c:outer_spy"],"location_id":"p:inn","t_page":2,"t_story":199}
c:hero -located_at-> p:inn ^outer_loc [committed] {"valid_from_page":2,"valid_from_story":199}
:: e:late_tale [Event committed] {"summary":"UNSEEN later tale","teller":"c:old","observers":["c:guest"],"t_page":40,"t_story":210}
"#;
    let bare = Dir::new(&[("iceberg.toml", ""), ("world.ikb", inner)]);
    let full = Dir::new(&[
        ("iceberg.toml", ""),
        (
            "world.ikb",
            &(inner.replace("\"t_story\":10}", "\"t_story\":10,\"true_in_story\":false}")
                + outer_extra),
        ),
    ]);

    // read profile refuses --lock-inside.
    full.ikb(&["mcp", "--profile", "read", "--lock-inside", "e:tale"])
        .exits(1);

    // pov-read refuses an unseen future --lock-inside at startup.
    full.ikb(&[
        "mcp",
        "--profile",
        "pov-read",
        "--lock-mode",
        "reader",
        "--lock-page",
        "5",
        "--lock-inside",
        "e:late_tale",
    ])
    .exits(1);

    let locks: &[&[&str]] = &[
        &[
            "--lock-mode",
            "pov",
            "--lock-pov",
            "c:hero",
            "--lock-page",
            "5",
            "--lock-inside",
            "e:tale",
        ],
        &[
            "--lock-mode",
            "pov",
            "--lock-pov",
            "c:hero",
            "--lock-story",
            "12",
            "--lock-inside",
            "e:tale",
        ],
        &[
            "--lock-mode",
            "reader",
            "--lock-page",
            "5",
            "--lock-inside",
            "e:tale",
        ],
    ];
    for lock in locks {
        let mut s_full = Server::locked(&full, lock);
        let mut s_bare = Server::locked(&bare, lock);
        // Tool schemas never expose `inside` or `lock`.
        let tools_json = json!(s_full.tools()).to_string();
        assert!(!tools_json.contains("inside"), "{lock:?}: {tools_json}");
        assert!(!tools_json.contains("lock"), "{lock:?}: {tools_json}");

        let probe_calls = [
            ("ikb_find", json!({"query": "Hero"})),
            ("ikb_find", json!({"query": "UNSEEN"})),
            ("ikb_find", json!({"query": "Hero", "inside": "e:tale"})),
            (
                "ikb_slice",
                json!({"slice_name": "relations", "target_id": "c:hero"}),
            ),
            ("ikb_mermaid", json!({})),
        ];
        for (tool, args) in &probe_calls {
            let a = s_bare.call(tool, args.clone());
            let b = s_full.call(tool, args.clone());
            assert_eq!(a, b, "{lock:?} {tool} {args}");
            let text = b.to_string();
            assert!(!text.contains("UNSEEN"), "{lock:?} {tool}: {text}");
            assert!(!text.contains("true_in_story"), "{lock:?} {tool}: {text}");
            assert!(!text.contains("e:tale"), "{lock:?} {tool}: {text}");
        }
        // The duel is visible inside the tale without frame_id.
        let found = s_full.call("ikb_find", json!({"query": "bridge"}));
        assert!(found.to_string().contains("e:duel"), "{lock:?}: {found}");
    }

    // Author `read` profile accepts `inside` on pov, find, recall, slice, and mermaid.
    let mut author = Server::start(&full, &[]);
    let pov = author.call(
        "ikb_pov",
        json!({"char_id": "c:hero", "inside": "e:tale", "page": 5}),
    );
    assert!(
        pov["rendered"].as_str().unwrap().contains("e:duel"),
        "{pov}"
    );
    assert!(
        !pov["rendered"].as_str().unwrap().contains("e:outer_act"),
        "{pov}"
    );
    let rec = author.call(
        "ikb_recall",
        json!({"record_id": "e:duel", "inside": "e:tale"}),
    );
    assert_eq!(rec["id"], "e:duel");
    let sl = author.call(
        "ikb_slice",
        json!({"slice_name": "what_knows", "target_id": "c:hero", "inside": "e:tale", "story": 10}),
    );
    assert!(sl["dsl"].as_str().unwrap().contains("e:duel"), "{sl}");
    let mm = author.call(
        "ikb_mermaid",
        json!({"mode": "pov", "pov": "c:hero", "inside": "e:tale", "page": 5}),
    );
    assert!(mm["mermaid"].as_str().unwrap().contains("Hero"), "{mm}");
}
