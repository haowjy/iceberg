//! Every literary idea in `tests/ideas/` runs end-to-end through the compiled `ikb` CLI.
mod common;
use common::Dir;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Spec {
    include: Option<String>,
    #[serde(default)]
    expected_warnings: usize,
    checks: Vec<Check>,
}

#[derive(Deserialize)]
struct Check {
    args: Vec<String>,
    assertions: Vec<Assertion>,
}

#[derive(Deserialize)]
struct Assertion {
    path: Option<String>,
    eq: Option<Value>,
    contains: Option<Value>,
    absent: Option<bool>,
    raw_contains: Option<String>,
    raw_not_contains: Option<String>,
}

fn extract_spec(text: &str, name: &str) -> Spec {
    let (_, after) = text
        .split_once("<!-- expect")
        .unwrap_or_else(|| panic!("{name}: missing `<!-- expect` block"));
    let (body, _) = after
        .split_once("-->")
        .unwrap_or_else(|| panic!("{name}: unclosed `<!-- expect` block"));
    serde_json::from_str(body.trim())
        .unwrap_or_else(|e| panic!("{name}: invalid `<!-- expect` JSON: {e}\n{body}"))
}

fn resolve<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = root;
    for seg in path.split('.') {
        cur = match cur {
            Value::Object(map) => map.get(seg)?,
            Value::Array(arr) => arr.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

#[test]
fn every_idea_in_tests_ideas_checks_and_answers() {
    let ideas_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ideas");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&ideas_dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", ideas_dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|s| s.to_str()) == Some("md"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 19,
        "expected at least 19 idea files in {}, found {}",
        ideas_dir.display(),
        files.len()
    );

    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let content = std::fs::read_to_string(&path).unwrap();
        let spec = extract_spec(&content, &name);

        let mut project = vec![
            ("iceberg.toml", "pack = \"fiction\"\n"),
            (name.as_str(), content.as_str()),
        ];
        let example;
        if let Some(file) = &spec.include {
            example = std::fs::read_to_string(ideas_dir.join("../../examples").join(file)).unwrap();
            project.push((file, &example));
        }
        let dir = Dir::new(&project);

        // 1. Clean check (no errors, expected warning count).
        let check = dir.ikb(&["check", "--json"]).exits(0).json();
        assert_eq!(check["error_count"], 0, "{name}: {check}");
        assert_eq!(
            check["warning_count"], spec.expected_warnings,
            "{name}: unexpected warnings: {check}"
        );

        // 2. `ikb prose` strips every hidden `<!-- ikb` block cleanly while keeping prose.
        let prose = dir.ikb(&["prose", &name]).exits(0);
        assert!(
            !prose.stdout.contains("<!-- ikb"),
            "{name}: `ikb prose` left a hidden record"
        );
        assert!(
            prose.stdout.trim().starts_with("# "),
            "{name}: `ikb prose` lost chapter heading"
        );

        // 3. Every question returns the expected answer.
        for (idx, q) in spec.checks.iter().enumerate() {
            let argv: Vec<&str> = q.args.iter().map(String::as_str).collect();
            let out = dir.ikb(&argv);
            assert_eq!(
                out.code, 0,
                "{name} check #{idx} ({:?}) exited {}: {}",
                q.args, out.code, out.text
            );
            let parsed: Value = serde_json::from_str(&out.stdout).unwrap_or_else(|e| {
                panic!(
                    "{name} check #{idx} ({:?}) did not return JSON: {e}\n{}",
                    q.args, out.stdout
                )
            });
            for a in &q.assertions {
                if let Some(needle) = &a.raw_contains {
                    assert!(
                        out.stdout.contains(needle),
                        "{name} check #{idx}: output missing {needle:?}\n{}",
                        out.stdout
                    );
                }
                if let Some(needle) = &a.raw_not_contains {
                    assert!(
                        !out.stdout.contains(needle),
                        "{name} check #{idx}: output unexpectedly contained {needle:?}\n{}",
                        out.stdout
                    );
                }
                if let Some(p) = &a.path {
                    if a.absent == Some(true) {
                        assert!(
                            resolve(&parsed, p).is_none(),
                            "{name} check #{idx}: path `{p}` should be absent in:\n{}",
                            out.stdout
                        );
                        continue;
                    }
                    let got = resolve(&parsed, p).unwrap_or_else(|| {
                        panic!(
                            "{name} check #{idx}: missing path `{p}` in:\n{}",
                            out.stdout
                        )
                    });
                    if let Some(expected) = &a.eq {
                        assert_eq!(
                            got, expected,
                            "{name} check #{idx}: path `{p}` mismatch\nfull output: {}",
                            out.stdout
                        );
                    }
                    if let Some(needle) = &a.contains {
                        if let Some(s) = got.as_str() {
                            let sub = needle.as_str().unwrap_or_else(|| {
                                panic!("{name} check #{idx}: string path `{p}` expects string needle, got {needle}")
                            });
                            assert!(
                                s.contains(sub),
                                "{name} check #{idx}: path `{p}` missing {sub:?} in:\n{s}"
                            );
                        } else {
                            let arr = got.as_array().unwrap_or_else(|| {
                                panic!("{name} check #{idx}: path `{p}` is not an array or string: {got}")
                            });
                            assert!(
                                arr.contains(needle),
                                "{name} check #{idx}: path `{p}` ({arr:?}) missing {needle}"
                            );
                        }
                    }
                }
            }
        }
    }
}
