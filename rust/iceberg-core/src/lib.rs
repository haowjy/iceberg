mod graph;
mod merge;
mod schema;
mod transaction;

pub use merge::*;
use schema::{Body, Record, Status};
pub use schema::{Provenance, RawKbMaps};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
pub use transaction::*;

pub const ABI_VERSION: u32 = 3;
pub type Strings = BTreeMap<String, String>;
type Records = BTreeMap<String, Record>;
type History = BTreeMap<String, Historical>;
/// Fiction adds R4, R5, R6, R8 and F1–F3 to the common envelope and graph rules.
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
    Superseded,
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct ValidationResponse {
    pub abi_version: u32,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub struct Diagnostic {
    pub rule_id: String,
    pub severity: String,
    pub subject_id: String,
    pub op_index: Option<usize>,
    pub field: Option<String>,
    pub actual_kind: Option<String>,
    pub expected_kinds: Vec<String>,
    pub witness_ids: Vec<String>,
    pub message: String,
}
const R1: &str = "R1_DANGLING_REF";
const R2: &str = "R2_CAUSAL_CYCLE";
const R3: &str = "R3_TEMPORAL_PARADOX";
const R4: &str = "R4_SPATIAL_CYCLE_AND_MULTI_LOC";
const R5: &str = "R5_DEAD_ACTOR_ACTING";
const R6: &str = "R6_EPISTEMIC_LEAK";
const R7: &str = "R7_STALE_DEPENDENCY";
const REOPENABLE: &str = "R7_REOPENABLE_BRANCH";
const F1: &str = "F1_HARD_CONSTRAINT_BREACH";
const F2: &str = "F2_EXCLUSIVE_CONTROL_CONFLICT";
const F3: &str = "F3_DEAD_LEADER_OR_DISSOLVED_GROUP";
const R8: &str = "R8_DUPLICATE_UNIQUE_CUSTODY";
const E3: &str = "E3_INVALID_INTERVAL";
const E1: &str = "E1_TRUST_VIOLATION";
const E2: &str = "E2_INVALID_SPAN";
const E4: &str = "E4_KIND_IMMUTABILITY";
const DUP: &str = "R9_DUPLICATE_SUCCESSOR";
const CYCLE: &str = "R9_SUPERSESSION_CYCLE";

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
        rule: &str,
        id: &str,
        field: &str,
        witnesses: &[&str],
        message: impl Into<String>,
    ) -> &mut Diagnostic {
        let mut witness_ids: Vec<_> = witnesses.iter().map(|s| s.to_string()).collect();
        witness_ids.sort_unstable();
        self.items.push((
            self.pass,
            Diagnostic {
                rule_id: rule.into(),
                severity: if matches!(rule, R7 | REOPENABLE) {
                    "warning"
                } else {
                    "error"
                }
                .into(),
                subject_id: id.into(),
                op_index: None,
                field: Some(field.into()),
                actual_kind: None,
                expected_kinds: vec![],
                witness_ids,
                message: message.into(),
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
                        E4,
                        id,
                        "id",
                        &[previous, map],
                        "ID must be unique across maps",
                    )
                    .kinds(map, &[previous]);
                continue;
            }
            let r = match Record::parse(map, id, json) {
                Ok(r) => r,
                Err(e) => {
                    let field = Record::invalid_field(map, json);
                    report.emit(
                        if field == "spans" { E2 } else { R1 },
                        id,
                        field,
                        &[],
                        format!("Invalid {map} record: {e}"),
                    );
                    continue;
                }
            };
            for (i, s) in r.spans.iter().enumerate() {
                let offsets = match (s.start, s.end) {
                    (None, None) => true,
                    (Some(a), Some(b)) if a >= 0 && a < b => texts.is_none_or(|texts| {
                        let text = s
                            .block_id
                            .as_ref()
                            .and_then(|block| {
                                texts
                                    .get(block)
                                    .or_else(|| texts.get(&format!("{}:{block}", s.doc_id)))
                            })
                            .or_else(|| texts.get(&s.doc_id));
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
                let cursors = match (&s.cursor_start, &s.cursor_end) {
                    (None, None) => true,
                    (Some(a), Some(b)) => !a.is_empty() && !b.is_empty(),
                    _ => false,
                };
                if s.doc_id.is_empty()
                    || !offsets
                    || !cursors
                    || (s.start.is_none()
                        && s.cursor_start.is_none()
                        && s.quote.as_deref().is_none_or(str::is_empty))
                {
                    report.emit(
                        E2,
                        id,
                        &format!("spans[{i}]"),
                        &[&s.doc_id],
                        "Provide paired in-bounds offsets, paired nonempty cursors or a quote",
                    );
                }
            }
            for (field, a, b) in [
                ("valid_until_story", r.valid_from_story, r.valid_until_story),
                ("valid_until_page", r.valid_from_page, r.valid_until_page),
            ] {
                if matches!((a,b),(Some(a),Some(b)) if a>=b) {
                    report.emit(E3, id, field, &[], "Interval start must precede end");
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
        if r.canon_status != Status::Rejected {
            successors.entry(old).or_default().push(&r.id);
            let rejected = records
                .get(old)
                .is_some_and(|r| r.canon_status == Status::Rejected)
                || history.get(old) == Some(&Historical::Rejected);
            if rejected || (!records.contains_key(old) && !history.contains_key(old)) {
                report
                    .emit(
                        R1,
                        &r.id,
                        "supersedes",
                        &[old],
                        "Unknown or rejected predecessor",
                    )
                    .kinds(if rejected { "inactive" } else { "missing" }, &[]);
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
                report.emit(
                    CYCLE,
                    id,
                    "supersedes",
                    &[cycle[(i + 1) % cycle.len()]],
                    "Supersession cycle",
                );
            }
        }
    }
    for (old, ids) in successors {
        if ids.len() > 1 {
            for &id in &ids {
                let rival = if id == ids[0] { ids[1] } else { ids[0] };
                report.emit(
                    DUP,
                    id,
                    "supersedes",
                    &[old, rival],
                    format!("{rival} also supersedes {old}"),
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
