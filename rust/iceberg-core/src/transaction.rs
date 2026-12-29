use super::*;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommitContext {
    pub branch_id: String,
    pub max_provenance: Provenance,
    pub allow_trust_override: bool,
    pub allow_formal_spec_write: bool,
    pub allow_anachrony_exemption: bool,
}
impl Default for CommitContext {
    fn default() -> Self {
        Self {
            branch_id: "main".into(),
            max_provenance: Provenance::ModelInferred,
            allow_trust_override: false,
            allow_formal_spec_write: false,
            allow_anachrony_exemption: false,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TransactionValidationResult {
    pub ok: bool,
    pub new_errors: Vec<Diagnostic>,
    pub pre_existing_errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
    pub all_diagnostics: Vec<Diagnostic>,
}

pub(super) fn equal(a: Option<&String>, b: Option<&String>) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        (Some(a), Some(b)) => {
            matches!((serde_json::from_str::<Value>(a),serde_json::from_str::<Value>(b)),(Ok(a),Ok(b)) if a==b)
        }
        _ => false,
    }
}

fn trust(ctx: &CommitContext, r: &Record, old: &Record, report: &mut Report) {
    if r.provenance < old.provenance && !ctx.allow_trust_override {
        report.emit(
            E1,
            &r.id,
            "provenance",
            &[&old.id],
            "Cannot overwrite higher provenance without override",
        );
    }
    if old.provenance == Provenance::FromMemory && r.provenance < Provenance::TextExplicit {
        report.emit(
            E1,
            &r.id,
            "provenance",
            &[&old.id],
            "Replacing from_memory requires author_stated or text_explicit",
        );
    }
}

// A status transition does not rewrite what was delivered.
fn same_content(a: &str, b: &str) -> bool {
    let content = |s: &str| {
        let mut value = serde_json::from_str::<serde_json::Map<String, Value>>(s).ok()?;
        value.remove("canon_status");
        value.remove("provenance");
        Some(value)
    };
    content(a) == content(b)
}

fn envelope(
    before: &RawKbMaps,
    after: &RawKbMaps,
    records: &Records,
    ctx: &CommitContext,
    report: &mut Report,
) -> Vec<String> {
    let mut seeds = Vec::new();
    for ((map, previous), (_, entries)) in before.maps().into_iter().zip(after.maps()) {
        for (id, raw) in previous {
            if entries.contains_key(id) {
                continue;
            }
            if let Ok(old) = Record::parse(map, id, raw) {
                if old.provenance > ctx.max_provenance && !ctx.allow_trust_override
                    || old.formal().is_some() && !ctx.allow_formal_spec_write
                {
                    report.emit(E1, id, "id", &[], "Cannot remove protected record");
                }
            }
        }
        for (id, json) in entries {
            let old = previous.get(id);
            if equal(Some(json), old) {
                continue;
            }
            if old.is_some() {
                seeds.push(id.clone());
            } else if let Some((name, _)) =
                before.maps().into_iter().find(|(_, m)| m.contains_key(id))
            {
                report
                    .emit(E4, id, "kind", &[id], "Record map is immutable")
                    .kinds(map, &[name]);
            }
            // Graph ingestion keeps only one record per ID; never authorize an edit
            // against a different map's record when a live peer duplicated an ID.
            if after
                .maps()
                .into_iter()
                .any(|(name, m)| name != map && m.contains_key(id))
            {
                report.emit(E4, id, "kind", &[id], "Resolve duplicate ID before editing");
                continue;
            }
            let Some(r) = records.get(id) else { continue };
            let prior = old.and_then(|raw| Record::parse(map, id, raw).ok());
            if r.provenance > ctx.max_provenance {
                report.emit(
                    E1,
                    id,
                    "provenance",
                    &[],
                    "Incoming provenance exceeds caller ceiling",
                );
            }
            if r.provenance == Provenance::FromMemory && r.canon_status == Status::Committed {
                report.emit(E1, id, "provenance", &[], "Cannot commit unverified memory");
            }
            if !ctx.allow_anachrony_exemption
                && matches!(&r.body,Body::Edge(e) if e.flag("anachrony"))
            {
                report.emit(
                    E1,
                    id,
                    "props.anachrony",
                    &[],
                    "Anachrony requires author confirmation",
                );
            }
            if !ctx.allow_formal_spec_write && r.formal() != prior.as_ref().and_then(Record::formal)
            {
                report.emit(
                    E1,
                    id,
                    "formal_spec",
                    &[],
                    "Changing formal_spec requires author permission",
                );
            }
            if let Some(old) = prior.as_ref() {
                if !ctx.allow_formal_spec_write
                    && old.formal().is_some()
                    && r.canon_status != old.canon_status
                {
                    report.emit(
                        E1,
                        id,
                        "canon_status",
                        &[],
                        "Changing formal constraint status requires author permission",
                    );
                }
                if old.kind() != r.kind() {
                    report
                        .emit(E4, id, "kind", &[id], "Record kind is immutable")
                        .kinds(r.kind(), &[old.kind()]);
                } else if matches!(old.body, Body::Delivery(_))
                    && !same_content(&previous[id], json)
                {
                    report.emit(
                        E4,
                        id,
                        "content",
                        &[id],
                        "Delivery is immutable; supersede with a new ID",
                    );
                }
                if old.formal().is_some()
                    && r.supersedes.is_some()
                    && r.supersedes != old.supersedes
                {
                    report.emit(
                        E1,
                        id,
                        "supersedes",
                        &[],
                        "Cannot reuse a formalized constraint as replacement",
                    );
                }
                if !(old.provenance == Provenance::FromMemory
                    && r.provenance == Provenance::FromMemory
                    && same_content(&previous[id], json))
                {
                    trust(ctx, r, old, report);
                }
            }
            if let Some(old) = r.supersedes.as_ref().and_then(|k| records.get(k)) {
                if !ctx.allow_formal_spec_write && old.formal().is_some() {
                    report.emit(
                        E1,
                        id,
                        "supersedes",
                        &[&old.id],
                        "Superseding formal constraint requires author permission",
                    );
                }
                if r.canon_status != Status::Rejected {
                    trust(ctx, r, old, report);
                }
            }
        }
    }
    seeds
}

pub fn validate_transaction(
    before: &RawKbMaps,
    after: &RawKbMaps,
    ctx: &CommitContext,
    pack: Pack,
    source_texts: Option<&Strings>,
    op_indices: Option<&BTreeMap<String, usize>>,
    historical_status: Option<&History>,
) -> TransactionValidationResult {
    let mut report = Report::default();
    let records = ingest(after, source_texts, &mut report);
    let seeds = envelope(before, after, &records, ctx, &mut report);
    check_graph(&records, pack, historical_status, &seeds, &mut report);
    let mut base = Report::default();
    if report.items.iter().any(|(_, d)| d.severity == "error") {
        let records = ingest(before, source_texts, &mut base);
        check_graph(&records, pack, historical_status, &[], &mut base);
    }
    let existing: HashSet<_> = base
        .items
        .iter()
        .filter(|(_, d)| d.severity == "error")
        .map(|(pass, d)| (*pass, d.key()))
        .collect();
    let mut new_errors = vec![];
    let mut pre_existing_errors = vec![];
    let mut warnings = vec![];
    for (pass, d) in &mut report.items {
        if let Some(ops) = op_indices {
            d.op_index = ops.get(&d.subject_id).copied().or_else(|| {
                d.witness_ids
                    .iter()
                    .filter_map(|w| ops.get(w))
                    .copied()
                    .max()
            });
        }
        if d.severity == "warning" {
            warnings.push(d.clone())
        } else if !existing.contains(&(*pass, d.key())) {
            new_errors.push(d.clone())
        } else {
            pre_existing_errors.push(d.clone())
        }
    }
    TransactionValidationResult {
        ok: new_errors.is_empty(),
        new_errors: dedup(new_errors),
        pre_existing_errors: dedup(pre_existing_errors),
        warnings: dedup(warnings),
        all_diagnostics: dedup(report.items.into_iter().map(|(_, d)| d).collect()),
    }
}
