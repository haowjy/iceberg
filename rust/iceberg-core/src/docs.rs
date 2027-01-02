//! Embedded `schema.md` and `errors.md` reference docs with deterministic section lookup.
//!
//! Pure Rust and `wasm32-unknown-unknown` clean: shared by the CLI (`ikb skill show`),
//! the `read` MCP profile (`ikb_help`), and the WebAssembly package (`skillHelp`).
use crate::codes::CODES;
use crate::schema::{ASSERTION_KINDS, NODE_KINDS};

pub const SCHEMA_MD: &str = include_str!("../docs/schema.md");
pub const ERRORS_MD: &str = include_str!("../docs/errors.md");

const STATIC_SCHEMA_TOPICS: &[&str] = &[
    "line-dsl",
    "directives",
    "every-record",
    "nodes",
    "assertions",
    "relations",
    "visibility",
    "spans",
];

/// Canonical schema lookup topics listed in error hints, derived from `NODE_KINDS`.
pub fn schema_topics() -> Vec<&'static str> {
    NODE_KINDS
        .iter()
        .chain(ASSERTION_KINDS)
        .chain(STATIC_SCHEMA_TOPICS)
        .copied()
        .collect()
}

/// Structured failure from `resolve_help`, shared by the CLI, MCP, and WASM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpError {
    pub message: String,
    pub advice: &'static str,
    pub options: Vec<&'static str>,
}

/// Every rule ID in `ERRORS_MD`, in document order (most common first).
pub fn error_rules() -> Vec<&'static str> {
    ERRORS_MD
        .lines()
        .filter_map(|line| {
            line.strip_prefix("## ")
                .map(|title| title.trim().trim_matches('`'))
        })
        .collect()
}

/// Extract a single `## <heading>` section from a Markdown document (CRLF-safe).
fn extract_h2_section(doc: &str, match_title: impl Fn(&str) -> bool) -> Option<String> {
    let mut collecting = false;
    let mut out = Vec::new();
    for line in doc.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            if collecting {
                break;
            }
            let normalized = title.trim().trim_matches('`');
            if match_title(normalized) {
                collecting = true;
                out.push(line);
            }
        } else if collecting {
            out.push(line);
        }
    }
    if out.is_empty() {
        return None;
    }
    while out.last().is_some_and(|line| line.trim().is_empty()) {
        out.pop();
    }
    Some(out.join("\n"))
}

/// Return the first cell of a Markdown table row, trimmed and stripped of backticks.
fn table_first_cell(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix('|')?;
    let (cell, _) = rest.split_once('|')?;
    let cell = cell.trim();
    if cell.is_empty() || cell.chars().all(|c| matches!(c, '-' | ':')) {
        return None;
    }
    Some(cell)
}

/// Find a rule's `## \`RULE_ID\`` section in `ERRORS_MD` by `rule_id` or diagnostic `code`
/// (case-insensitive, CRLF-safe).
pub fn lookup_error(query: &str) -> Option<String> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let target_rule = CODES
        .iter()
        .find(|c| c.rule.eq_ignore_ascii_case(q) || c.code.eq_ignore_ascii_case(q))
        .map(|c| c.rule)?;
    extract_h2_section(ERRORS_MD, |title| title.eq_ignore_ascii_case(target_rule))
}

/// Find a record kind, section, field, directive, or relation in `SCHEMA_MD`
/// (case-insensitive, CRLF-safe).
pub fn lookup_schema(query: &str) -> Option<String> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let lower = q.to_ascii_lowercase();

    // 1. Whole sections
    let section_name = match lower.as_str() {
        "line-dsl" | "line_dsl" | "dsl" => Some("Line-DSL"),
        "every record" | "every-record" | "every_record" | "common" | "envelope" => {
            Some("Every record")
        }
        "nodes" => Some("Nodes"),
        "assertions" => Some("Assertions"),
        "relations" => Some("Relations"),
        _ => None,
    };
    if let Some(heading) = section_name {
        return extract_h2_section(SCHEMA_MD, |title| title.eq_ignore_ascii_case(heading));
    }

    // 2. Directives (`@allow`) inside `## Line-DSL`
    if matches!(
        lower.as_str(),
        "directives" | "directive" | "@allow" | "allow"
    ) {
        let dsl = extract_h2_section(SCHEMA_MD, |title| title.eq_ignore_ascii_case("Line-DSL"))?;
        let lines: Vec<&str> = dsl.lines().collect();
        let start = lines
            .iter()
            .position(|l| l.contains("`@allow`"))
            .unwrap_or(0);
        let mut out = vec!["## Directives", ""];
        out.extend_from_slice(&lines[start..]);
        return Some(out.join("\n"));
    }

    // 3. `visibility` across Node kinds (`Fact`, `Thread`)
    if lower == "visibility" {
        let nodes = extract_h2_section(SCHEMA_MD, |title| title.eq_ignore_ascii_case("Nodes"))?;
        let rows: Vec<&str> = nodes
            .lines()
            .filter(|line| {
                table_first_cell(line).is_some_and(|cell| cell != "Kind")
                    && line.contains("`visibility`")
            })
            .collect();
        if !rows.is_empty() {
            let mut out = vec![
                "## Nodes (`visibility`)",
                "",
                "| Kind | Fields |",
                "|---|---|",
            ];
            out.extend(rows);
            return Some(out.join("\n"));
        }
    }

    // 4. Individual rows in the four reference tables (Nodes, Assertions, Every record, Relations)
    for (heading, skip, cols) in [
        ("Nodes", "Kind", "| Kind | Fields |\n|---|---|"),
        ("Assertions", "Record", "| Record | Fields |\n|---|---|"),
        ("Every record", "Field", "| Field | Holds |\n|---|---|"),
        (
            "Relations",
            "rel",
            "| `rel` | `src` | `dst` | `props` |\n|---|---|---|---|",
        ),
    ] {
        let Some(section) = extract_h2_section(SCHEMA_MD, |t| t.eq_ignore_ascii_case(heading))
        else {
            continue;
        };
        if heading == "Relations" && lower == "anachrony" {
            if let Some(note) = section.lines().rev().find(|l| l.starts_with("`anachrony`")) {
                return Some(format!("## Relations\n\n{note}"));
            }
        }
        let Some(row) = section.lines().find(|line| {
            table_first_cell(line).is_some_and(|cell| {
                cell.trim_matches('`') != skip
                    && cell
                        .split(',')
                        .any(|item| item.trim().trim_matches('`').eq_ignore_ascii_case(q))
            })
        }) else {
            continue;
        };
        let mut out = vec![format!("## {heading}"), String::new()];
        if heading == "Nodes" {
            out.extend(
                section
                    .lines()
                    .skip(2)
                    .take_while(|l| !l.starts_with('|'))
                    .map(str::to_owned),
            );
        }
        out.extend([cols.into(), row.into()]);
        if heading == "Nodes" && (row.contains("`track`") || row.contains("`truth_mode`")) {
            if let Some(footer) = section.lines().rev().find(|l| l.starts_with("`track`:")) {
                out.extend([String::new(), footer.into()]);
            }
        }
        return Some(out.join("\n"));
    }

    None
}

/// Progressive-disclosure lookup with structured advice and valid options on failure.
pub fn resolve_help(topic: &str) -> Result<String, HelpError> {
    let topic = topic.trim();
    if topic.eq_ignore_ascii_case("schema") {
        return Ok(SCHEMA_MD.replace("\r\n", "\n").trim_end().to_string());
    }
    if topic.eq_ignore_ascii_case("errors") {
        return Ok(ERRORS_MD.replace("\r\n", "\n").trim_end().to_string());
    }
    if let Some((prefix, rest)) = topic.split_once(':') {
        let query = rest.trim();
        if prefix.eq_ignore_ascii_case("schema") {
            let options = schema_topics();
            return lookup_schema(query).ok_or_else(|| HelpError {
                message: format!(
                    "Unknown schema topic `{query}`. Valid options: {}",
                    options.join(", ")
                ),
                advice: "Use one of the valid options",
                options,
            });
        }
        if prefix.eq_ignore_ascii_case("errors") {
            let options = error_rules();
            return lookup_error(query).ok_or_else(|| HelpError {
                message: format!(
                    "Unknown error rule or code `{query}`. Valid rules: {}",
                    options.join(", ")
                ),
                advice: "Use one of the valid rule IDs (or any diagnostic code from ikb check)",
                options,
            });
        }
    }
    Err(HelpError {
        message: format!(
            "Unknown help topic `{topic}`. Use \"schema\", \"schema:<kind>\", \"errors\", or \"errors:<rule_or_code>\"."
        ),
        advice: "Use \"schema\", \"schema:<kind>\", \"errors\", or \"errors:<rule_or_code>\"",
        options: vec![
            "schema",
            "schema:<kind>",
            "errors",
            "errors:<rule_or_code>",
        ],
    })
}

/// Progressive-disclosure lookup for `"schema"`, `"schema:<query>"`, `"errors"`,
/// or `"errors:<rule_or_code>"`.
pub fn skill_help(topic: &str) -> Result<String, String> {
    resolve_help(topic).map_err(|e| e.message)
}
