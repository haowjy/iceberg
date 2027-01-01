//! Embedded `schema.md` and `errors.md` reference docs with deterministic section lookup.
//!
//! Pure Rust and `wasm32-unknown-unknown` clean: shared by the CLI (`ikb skill show`),
//! the `read` MCP profile (`ikb_help`), and the WebAssembly package (`skillHelp`).
use crate::codes::CODES;

pub const SCHEMA_MD: &str = include_str!("../docs/schema.md");
pub const ERRORS_MD: &str = include_str!("../docs/errors.md");

/// Canonical schema lookup topics listed in error hints.
pub const SCHEMA_TOPICS: &[&str] = &[
    "Char",
    "Place",
    "Object",
    "Event",
    "Fact",
    "Thread",
    "Group",
    "Constraint",
    "Part",
    "Edge",
    "Delivery",
    "Belief",
    "Reader",
    "Signal",
    "line-dsl",
    "directives",
    "every-record",
    "nodes",
    "assertions",
    "relations",
    "visibility",
    "spans",
];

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
    if cell.is_empty() || cell.chars().all(|c| c == '-') {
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

    // 2. Directives (`@reviewed-at`, `@allow`) inside `## Line-DSL`
    if matches!(
        lower.as_str(),
        "directives" | "directive" | "@reviewed-at" | "reviewed-at" | "@allow" | "allow"
    ) {
        let dsl = extract_h2_section(SCHEMA_MD, |title| title.eq_ignore_ascii_case("Line-DSL"))?;
        let lines: Vec<&str> = dsl.lines().collect();
        let start = lines
            .iter()
            .position(|l| l.contains("Two directives"))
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

    // 4. Individual Node kinds (`Char`, `Place`, `Object`, `Event`, `Fact`, `Thread`, `Group`, `Constraint`, `Part`)
    if let Some(nodes) = extract_h2_section(SCHEMA_MD, |title| title.eq_ignore_ascii_case("Nodes"))
    {
        let lines: Vec<&str> = nodes.lines().collect();
        if let Some(row) = lines.iter().copied().find(|line| {
            table_first_cell(line)
                .map(|c| c.trim_matches('`'))
                .is_some_and(|c| c != "Kind" && c.eq_ignore_ascii_case(q))
        }) {
            let mut out = vec![
                "## Nodes",
                "",
                "All also take `description` and `tags`. **Bold** is required.",
                "",
                "| Kind | Fields |",
                "|---|---|",
                row,
            ];
            if row.contains("`track`") || row.contains("`truth_mode`") {
                if let Some(footer) = lines
                    .iter()
                    .rev()
                    .copied()
                    .find(|l| l.starts_with("`track`:"))
                {
                    out.push("");
                    out.push(footer);
                }
            }
            return Some(out.join("\n"));
        }
    }

    // 5. Individual Assertion kinds (`Edge`, `Delivery`, `Belief`, `Reader`, `Signal`)
    if let Some(assertions) =
        extract_h2_section(SCHEMA_MD, |title| title.eq_ignore_ascii_case("Assertions"))
    {
        if let Some(row) = assertions.lines().find(|line| {
            table_first_cell(line)
                .map(|c| c.trim_matches('`'))
                .is_some_and(|c| c != "Record" && c.eq_ignore_ascii_case(q))
        }) {
            return Some(["## Assertions", "", "| Record | Fields |", "|---|---|", row].join("\n"));
        }
    }

    // 6. Common record fields in `## Every record` (e.g. `spans`, `canon_status`, `provenance`)
    if let Some(every) = extract_h2_section(SCHEMA_MD, |title| {
        title.eq_ignore_ascii_case("Every record")
    }) {
        if let Some(row) = every.lines().find(|line| {
            table_first_cell(line).is_some_and(|cell| {
                cell != "Field"
                    && cell
                        .split(',')
                        .any(|item| item.trim().trim_matches('`').eq_ignore_ascii_case(q))
            })
        }) {
            return Some(["## Every record", "", "| Field | Holds |", "|---|---|", row].join("\n"));
        }
    }

    // 7. Individual relations (or `anachrony`) in `## Relations`
    if let Some(relations) =
        extract_h2_section(SCHEMA_MD, |title| title.eq_ignore_ascii_case("Relations"))
    {
        if lower == "anachrony" {
            if let Some(note) = relations
                .lines()
                .rev()
                .find(|l| l.starts_with("`anachrony`"))
            {
                return Some(format!("## Relations\n\n{note}"));
            }
        }
        if let Some(row) = relations.lines().find(|line| {
            table_first_cell(line)
                .map(|c| c.trim_matches('`'))
                .is_some_and(|c| c != "rel" && c.eq_ignore_ascii_case(q))
        }) {
            return Some(
                [
                    "## Relations",
                    "",
                    "| `rel` | `src` | `dst` | `props` |",
                    "|---|---|---|---|",
                    row,
                ]
                .join("\n"),
            );
        }
    }

    None
}

/// Progressive-disclosure lookup for `"schema"`, `"schema:<query>"`, `"errors"`,
/// or `"errors:<rule_or_code>"`.
pub fn skill_help(topic: &str) -> Result<String, String> {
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
            return lookup_schema(query).ok_or_else(|| {
                format!(
                    "Unknown schema topic `{query}`. Valid options: {}",
                    SCHEMA_TOPICS.join(", ")
                )
            });
        }
        if prefix.eq_ignore_ascii_case("errors") {
            return lookup_error(query).ok_or_else(|| {
                format!(
                    "Unknown error rule or code `{query}`. Valid rules: {}",
                    error_rules().join(", ")
                )
            });
        }
    }
    Err(format!(
        "Unknown help topic `{topic}`. Use \"schema\", \"schema:<kind>\", \"errors\", or \"errors:<rule_or_code>\"."
    ))
}
