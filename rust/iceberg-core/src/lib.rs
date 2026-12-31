#![doc = include_str!("../README.md")]
mod allow;
mod codes;
mod dsl;
mod graph;
mod merge;
mod schema;
mod transaction;

pub use allow::*;
use codes::*;
pub use codes::{Code, CODES};
pub use dsl::{
    parse_dsl_files, AllowDirective, AllowedBy, ParseDiagnostic, ParseResult, ReviewedAtDirective,
    SourceLocation,
};
pub use merge::*;
use schema::{Body, Record, Status};
pub use schema::{Provenance, RawKbMaps};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
pub use transaction::*;

pub const ABI_VERSION: u32 = 6;
pub type Strings = BTreeMap<String, String>;
type Records = BTreeMap<String, Record>;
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

fn ingest(maps: &RawKbMaps, texts: Option<&Strings>, report: &mut Report) -> Records {
    let mut records = Records::new();
    let mut seen = HashMap::new();
    let mut lengths = HashMap::new();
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
            for (i, s) in r.spans.iter().enumerate() {
                let resolved_text = texts.map(|texts| {
                    s.block_id
                        .as_ref()
                        .and_then(|block| {
                            texts
                                .get(block)
                                .or_else(|| texts.get(&format!("{}:{block}", s.doc_id)))
                        })
                        .or_else(|| texts.get(&s.doc_id))
                });
                let offsets = match (s.start, s.end) {
                    (None, None) => true,
                    (Some(a), Some(b)) if a >= 0 && a < b => resolved_text.is_none_or(|text| {
                        text.is_some_and(|text| {
                            let size = lengths
                                .entry((text.as_ptr(), s.block_id.is_some()))
                                .or_insert_with(|| {
                                    if s.block_id.is_some() {
                                        text.encode_utf16().count()
                                    } else {
                                        text.chars().count()
                                    }
                                });
                            b <= *size as i64
                        })
                    }),
                    _ => false,
                };
                let quote_ok = match (resolved_text, s.quote.as_deref().filter(|q| !q.is_empty())) {
                    (Some(text), Some(q)) => text.is_some_and(|text| match (s.start, s.end) {
                        (Some(a), Some(b)) if offsets => {
                            let (a, b) = (a as usize, b as usize);
                            if s.block_id.is_some() {
                                text.encode_utf16().skip(a).take(b - a).eq(q.encode_utf16())
                            } else {
                                text.chars().skip(a).take(b - a).eq(q.chars())
                            }
                        }
                        (None, None) => text.contains(q),
                        _ => false,
                    }),
                    _ => true,
                };
                let cursors = match (&s.cursor_start, &s.cursor_end) {
                    (None, None) => true,
                    (Some(a), Some(b)) => !a.is_empty() && !b.is_empty(),
                    _ => false,
                };
                if s.doc_id.is_empty()
                    || !offsets
                    || !quote_ok
                    || !cursors
                    || (s.start.is_none()
                        && s.cursor_start.is_none()
                        && s.quote.as_deref().is_none_or(str::is_empty))
                {
                    report.emit(
                        SPAN_INVALID,
                        id,
                        &format!("spans[{i}]"),
                        &[&s.doc_id],
                        "Span has no usable anchor",
                        format!("Set spans[{i}] on {id} to paired in-bounds start/end offsets, paired cursor_start/cursor_end or a quote from {}", s.doc_id),
                    );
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
