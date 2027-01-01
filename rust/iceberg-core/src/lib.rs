#![doc = include_str!("../README.md")]
mod allow;
mod codes;
mod docs;
mod dsl;
mod dsl_render;
mod graph;
mod markdown;
mod merge;
mod mermaid;
mod parts;
mod passage;
mod projections;
mod prose;
mod redaction;
pub mod schema;
mod slices;
mod snapshot;
mod transaction;

pub use allow::*;
use codes::*;
pub use codes::{Code, CODES};
pub use docs::{
    error_rules, lookup_error, lookup_schema, skill_help, ERRORS_MD, SCHEMA_MD, SCHEMA_TOPICS,
};
pub use dsl::{
    nfc, parse_dsl_files, AllowDirective, AllowedBy, ParseDiagnostic, ParseResult, Passage,
    SourceLocation,
};
pub use dsl_render::*;
pub use markdown::*;
pub use merge::*;
pub use mermaid::*;
pub use passage::*;
pub use projections::*;
pub use prose::*;
pub use redaction::*;
use schema::{Body, Record, Status};
pub use schema::{ContentRating, Provenance, RawKbMaps};
use serde::{Deserialize, Serialize};
pub use slices::*;
pub use snapshot::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
pub use transaction::*;

pub const ABI_VERSION: u32 = 6;
pub type Strings = BTreeMap<String, String>;
type History = BTreeMap<String, Historical>;
/// Fiction adds R4, R5, R6, R8, R10 decay and F1–F4 to the common envelope and graph rules.
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pack {
    Core,
    #[default]
    Fiction,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Historical {
    Rejected,
    Shelved,
    Superseded,
}

impl Historical {
    fn name(self) -> &'static str {
        match self {
            Historical::Rejected => "rejected",
            Historical::Shelved => "shelved",
            Historical::Superseded => "superseded",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct ValidationResponse {
    pub abi_version: u32,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub struct Diagnostic {
    pub rule_id: String,
    pub code: String,
    pub severity: String,
    pub subject_id: String,
    pub op_index: Option<usize>,
    pub field: Option<String>,
    pub actual_kind: Option<String>,
    pub expected_kinds: Vec<String>,
    pub witness_ids: Vec<String>,
    pub message: String,
    /// One imperative clause that names the records and fields to change.
    pub advice: Option<String>,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Pass {
    #[default]
    Envelope,
    Committed,
    Full,
}

#[derive(Default)]
struct Report {
    pass: Pass,
    items: Vec<(Pass, Diagnostic)>,
}

impl Report {
    fn emit(
        &mut self,
        code: Code,
        id: &str,
        field: &str,
        witnesses: &[&str],
        message: impl Into<String>,
        advice: impl Into<String>,
    ) -> &mut Diagnostic {
        let mut witness_ids: Vec<_> = witnesses.iter().map(|s| s.to_string()).collect();
        witness_ids.sort_unstable();
        self.items.push((
            self.pass,
            Diagnostic {
                rule_id: code.rule.into(),
                code: code.code.into(),
                severity: code.severity.into(),
                subject_id: id.into(),
                op_index: None,
                field: Some(field.into()),
                actual_kind: None,
                expected_kinds: vec![],
                witness_ids,
                message: message.into(),
                advice: Some(advice.into()),
            },
        ));
        &mut self.items.last_mut().unwrap().1
    }
}

impl Diagnostic {
    fn kinds(&mut self, actual: &str, expected: &[&str]) {
        self.actual_kind = Some(actual.into());
        self.expected_kinds = expected.iter().map(|k| k.to_string()).collect();
    }
    fn key(&self) -> (&str, &str, Option<&str>, &[String]) {
        (
            &self.rule_id,
            &self.subject_id,
            self.field.as_deref(),
            &self.witness_ids,
        )
    }
}

fn dedup(mut items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    items.sort_by(|a, b| (a.key(), &a.severity).cmp(&(b.key(), &b.severity)));
    items.dedup_by(|a, b| a.key() == b.key() && a.severity == b.severity);
    items
}

/// What is wrong with a record by itself: a span without doc_id/quote, a quote missing or ambiguous in source texts, or an interval that ends before it starts.
fn check_record<'a>(
    r: &Record,
    texts: Option<&'a Strings>,
    parsed: &mut HashMap<&'a str, ParsedMarkdown>,
    report: &mut Report,
) {
    let id = r.id.as_str();
    for (i, s) in r.spans.iter().enumerate() {
        let field = format!("spans[{i}]");
        if s.doc_id.is_empty() || s.quote.as_deref().is_none_or(|q| q.trim().is_empty()) {
            report.emit(
                SPAN_INVALID,
                id,
                &field,
                &[&s.doc_id],
                "Span needs doc_id and a non-empty quote",
                format!(
                    "Set {field} on {id} to doc_id and a quote from {}",
                    s.doc_id
                ),
            );
            continue;
        }
        if r.canon_status.retired().is_some() {
            continue;
        }
        if let Some(texts) = texts {
            let Some((doc_key, raw)) = texts.get_key_value(&s.doc_id) else {
                report.emit(
                    SPAN_QUOTE_MISSING,
                    id,
                    &field,
                    &[],
                    format!("Document {} not found for quote", s.doc_id),
                    format!("Fix doc_id in {field} on {id} or update its quote"),
                );
                continue;
            };
            let doc = parsed
                .entry(doc_key.as_str())
                .or_insert_with(|| parse_markdown(raw));
            match resolve_span(doc, s) {
                SpanResolution::Unique(_) => {}
                SpanResolution::Missing => {
                    report.emit(
                        SPAN_QUOTE_MISSING,
                        id,
                        &field,
                        &[],
                        format!("Quote not found in {}", s.doc_id),
                        format!(
                            "Update {field}.quote on {id} to match {}, or move the record into a hidden <!-- ikb --> block above its paragraph",
                            s.doc_id
                        ),
                    );
                }
                SpanResolution::Ambiguous { count } => {
                    report.emit(
                        SPAN_QUOTE_AMBIGUOUS,
                        id,
                        &field,
                        &[],
                        format!("Quote appears {count} times in {}", s.doc_id),
                        format!(
                            "Use a longer quote in {field} on {id} so it matches one passage in {}",
                            s.doc_id
                        ),
                    );
                }
            }
        }
    }
    for (from, field, a, b) in [
        (
            "valid_from_story",
            "valid_until_story",
            r.valid_from_story,
            r.valid_until_story,
        ),
        (
            "valid_from_page",
            "valid_until_page",
            r.valid_from_page,
            r.valid_until_page,
        ),
    ] {
        if let (Some(a), Some(b)) = (a, b) {
            if a >= b {
                report.emit(
                    INTERVAL_INVERTED,
                    id,
                    field,
                    &[],
                    "Interval start must precede end",
                    format!("Set {field} on {id} later than {from} ({a})"),
                );
            }
        }
    }
}

fn ingest(maps: &RawKbMaps, texts: Option<&Strings>, report: &mut Report) -> Records {
    let mut records = Records::new();
    let mut seen = HashMap::new();
    let mut parsed: HashMap<&str, ParsedMarkdown> = HashMap::new();
    for (map, entries) in maps.maps() {
        for (id, json) in entries {
            if let Some(previous) = seen.insert(id, map) {
                report
                    .emit(
                        ID_DUPLICATED,
                        id,
                        "id",
                        &[previous, map],
                        "ID must be unique across maps",
                        format!("Give the {map} record {id} an ID that {previous} does not use"),
                    )
                    .kinds(map, &[previous]);
                continue;
            }
            let r = match Record::parse(map, id, json) {
                Ok(r) => r,
                Err(e) => {
                    let field = Record::invalid_field(map, json);
                    report.emit(
                        if field == "spans" {
                            SPAN_INVALID
                        } else {
                            RECORD_INVALID
                        },
                        id,
                        field,
                        &[],
                        format!("Invalid {map} record: {e}"),
                        if field == map {
                            format!("Rewrite {id} to match the {map} record schema")
                        } else {
                            format!("Correct {field} on {id}")
                        },
                    );
                    continue;
                }
            };
            check_record(&r, texts, &mut parsed, report);
            records.insert(id.clone(), r);
        }
    }
    records
}

fn lineage(records: &Records, history: &History, report: &mut Report) {
    let mut successors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut checked = HashSet::new();
    for r in records.values() {
        let Some(old) = r.supersedes.as_deref() else {
            continue;
        };
        if r.canon_status.retired().is_none() {
            successors.entry(old).or_default().push(&r.id);
            let retired = records
                .get(old)
                .and_then(|r| r.canon_status.retired())
                .or(history.get(old).copied())
                .filter(|h| *h != Historical::Superseded);
            if retired.is_some() || (!records.contains_key(old) && !history.contains_key(old)) {
                let (state, advice) = match retired {
                    Some(h) => (
                        "inactive",
                        format!(
                            "Restore {old} from {} before superseding it, or clear supersedes on {}",
                            h.name(),
                            r.id
                        ),
                    ),
                    None => (
                        "missing",
                        format!("Point supersedes on {} at an existing record", r.id),
                    ),
                };
                report
                    .emit(
                        PREDECESSOR_UNUSABLE,
                        &r.id,
                        "supersedes",
                        &[old],
                        "Unknown, shelved or rejected predecessor",
                        advice,
                    )
                    .kinds(state, &[]);
            }
        }
        let mut path = Vec::new();
        let mut cur = r.id.as_str();
        while checked.insert(cur) {
            path.push(cur);
            let Some(next) = records.get(cur).and_then(|r| r.supersedes.as_deref()) else {
                path.clear();
                break;
            };
            cur = next;
        }
        if let Some(start) = path.iter().position(|&id| id == cur) {
            let cycle = &path[start..];
            for (i, id) in cycle.iter().enumerate() {
                let next = cycle[(i + 1) % cycle.len()];
                report.emit(
                    SUPERSESSION_CYCLE,
                    id,
                    "supersedes",
                    &[next],
                    "Supersession cycle",
                    format!("Clear supersedes on {id} or on {next}"),
                );
            }
        }
    }
    for (old, ids) in successors {
        if ids.len() > 1 {
            for &id in &ids {
                let rival = if id == ids[0] { ids[1] } else { ids[0] };
                report.emit(
                    TWO_SUCCESSORS,
                    id,
                    "supersedes",
                    &[old, rival],
                    format!("{rival} also supersedes {old}"),
                    format!("Shelve or reject {id} or {rival} so one record supersedes {old}"),
                );
            }
        }
    }
}

fn check_graph(
    records: &Records,
    pack: Pack,
    history: Option<&History>,
    seeds: &[String],
    report: &mut Report,
) {
    let empty = History::new();
    let history = history.unwrap_or(&empty);
    lineage(records, history, report);
    let drafts = records
        .values()
        .any(|r| matches!(r.canon_status, Status::Hypothetical | Status::Tentative));
    for pass in [Pass::Committed, Pass::Full] {
        report.pass = pass;
        if !drafts && pass == Pass::Full {
            // Preserve both identities for the delta even when the graphs coincide.
            let errors: Vec<_> = report
                .items
                .iter()
                .filter(|(p, d)| *p == Pass::Committed && d.severity == "error")
                .map(|(_, d)| (pass, d.clone()))
                .collect();
            report.items.extend(errors);
            break;
        }
        graph::validate(records, pack, history, seeds, report);
    }
}

pub fn validate_raw_maps(
    maps: &RawKbMaps,
    pack: Pack,
    source_texts: Option<&Strings>,
    historical_status: Option<&History>,
    changed_seeds: Option<&[String]>,
) -> ValidationResponse {
    let mut report = Report::default();
    let records = ingest(maps, source_texts, &mut report);
    check_graph(
        &records,
        pack,
        historical_status,
        changed_seeds.unwrap_or_default(),
        &mut report,
    );
    ValidationResponse {
        abi_version: ABI_VERSION,
        diagnostics: dedup(report.items.into_iter().map(|(_, d)| d).collect()),
    }
}
