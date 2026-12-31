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
            PROVENANCE_DOWNGRADE,
            &r.id,
            "provenance",
            &[&old.id],
            "Cannot overwrite higher provenance without override",
            format!(
                "Leave {} as it is, or have the author make this change to it",
                old.id
            ),
        );
    }
    if let (Some(was), Some(now)) = (old.visibility(), r.visibility()) {
        if now > was && !ctx.allow_trust_override {
            report.emit(
                VISIBILITY_LOWERED,
                &r.id,
                "visibility",
                &[&old.id],
                format!(
                    "Opening a {} record to more characters requires author permission",
                    was.name()
                ),
                format!(
                    "Set visibility on {} to {}, or have the author make this change to it",
                    r.id,
                    was.name()
                ),
            );
        }
    }
    if old.provenance == Provenance::FromMemory && r.provenance < Provenance::TextExplicit {
        let advice = if ctx.max_provenance < Provenance::TextExplicit {
            format!(
                "Leave {} as tentative, or have the text or the author ground {}",
                old.id, r.id
            )
        } else {
            format!(
                "Set provenance on {} to text_explicit with a span that quotes the text, or to author_stated",
                r.id
            )
        };
        report.emit(
            MEMORY_UNGROUNDED,
            &r.id,
            "provenance",
            &[&old.id],
            "Replacing from_memory requires author_stated or text_explicit",
            advice,
        );
    }
}

/// What a record is filed as, not what it says. Relabelling rewrites nothing.
const LABELS: &[&str] = &[
    "canon_status",
    "provenance",
    "disposition_reason",
    "scaffolding",
    "content_rating",
];

fn same_content(a: &str, b: &str, also_ignored: &[&str]) -> bool {
    let content = |s: &str| {
        let mut value = serde_json::from_str::<serde_json::Map<String, Value>>(s).ok()?;
        for key in LABELS.iter().chain(also_ignored) {
            value.remove(*key);
        }
        Some(value)
    };
    content(a) == content(b)
}

/// The author-only field a Constraint carries that this caller may not disturb, and the
/// permission that would allow it.
fn sealed(ctx: &CommitContext, r: &Record) -> Option<(&'static str, &'static str)> {
    if r.formal().is_some() && !ctx.allow_formal_spec_write {
        Some(("formal_spec", "allow_formal_spec_write"))
    } else if r.locks().is_some() && !ctx.allow_trust_override {
        Some(("locked_hashes", "allow_trust_override"))
    } else {
        None
    }
}

/// The fields of a Constraint this edit changes without the author's permission.
fn sealed_edits(
    ctx: &CommitContext,
    r: &Record,
    prior: Option<&Record>,
) -> Vec<(&'static str, &'static str)> {
    let mut edits = Vec::new();
    if !ctx.allow_formal_spec_write && r.formal() != prior.and_then(Record::formal) {
        edits.push(("formal_spec", "allow_formal_spec_write"));
    }
    if ctx.allow_trust_override {
        return edits;
    }
    let locks = prior.and_then(Record::locks);
    let mut changed = Vec::new();
    if r.locks() != locks {
        changed.push("locked_hashes");
    }
    // What the lock guards, and how hard: loosening any of these opens the gate.
    if let (
        Some(_),
        Some(Body::Constraint {
            forbids_tags: tags,
            layer,
            rigor,
            ..
        }),
        Body::Constraint {
            forbids_tags: new_tags,
            layer: new_layer,
            rigor: new_rigor,
            ..
        },
    ) = (locks, prior.map(|p| &p.body), &r.body)
    {
        if tags != new_tags {
            changed.push("forbids_tags");
        }
        if layer != new_layer {
            changed.push("layer");
        }
        if rigor != new_rigor {
            changed.push("rigor");
        }
    }
    edits.extend(changed.into_iter().map(|f| (f, "allow_trust_override")));
    edits
}

/// How firmly a record displaces its predecessor.
fn displaces(r: &Record) -> u8 {
    match r.canon_status {
        Status::Committed => 2,
        s if s.retired().is_some() => 0,
        _ => 1,
    }
}

/// `invariant` facts change only when the author says so, and then leave a warning behind.
struct Retcon<'a> {
    allowed: bool,
    report: &'a mut Report,
}

impl Retcon<'_> {
    fn emit(&mut self, fact: &str, id: &str, field: &str, message: &str) {
        let advice = if self.allowed {
            format!("Check every scene that relies on {fact}, which was invariant")
        } else {
            format!("Leave the invariant fact {fact} as committed, or have the author retcon it")
        };
        let witnesses: &[&str] = if fact == id { &[] } else { &[fact] };
        let d = self
            .report
            .emit(INVARIANT_RETCON, id, field, witnesses, message, advice);
        if self.allowed {
            d.severity = "warning".into();
        }
    }

    fn edit(&mut self, old: &Record, r: &Record, old_json: &str, json: &str) {
        let id = r.id.as_str();
        if r.canon_status != old.canon_status {
            self.emit(id, id, "canon_status", "Invariant fact leaves canon");
        } else if !r.invariant() {
            self.emit(id, id, "mutability", "Invariant fact becomes changeable");
        }
        // Where a fact is grounded may be re-anchored; what it says may not.
        if !same_content(old_json, json, &["mutability", "spans", "meta"]) {
            self.emit(id, id, "content", "Invariant fact is rewritten");
        }
    }
}

fn envelope(
    before: &RawKbMaps,
    after: &RawKbMaps,
    records: &Records,
    ctx: &CommitContext,
    report: &mut Report,
) -> Vec<String> {
    let mut seeds = Vec::new();
    let allowed = ctx.allow_trust_override;
    for ((map, previous), (_, entries)) in before.maps().into_iter().zip(after.maps()) {
        for (id, raw) in previous {
            if entries.contains_key(id) {
                continue;
            }
            if let Ok(old) = Record::parse(map, id, raw) {
                if (old.provenance > ctx.max_provenance && !allowed) || sealed(ctx, &old).is_some()
                {
                    report.emit(
                        PROTECTED_REMOVED,
                        id,
                        "id",
                        &[],
                        "Cannot remove protected record",
                        format!("Keep {id}, or have the author reject it"),
                    );
                }
                if old.invariant() {
                    Retcon { allowed, report }.emit(id, id, "id", "Invariant fact is removed");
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
                    .emit(
                        KIND_CHANGED,
                        id,
                        "kind",
                        &[id],
                        "Record map is immutable",
                        format!("Give the new {map} record an ID other than {id}"),
                    )
                    .kinds(map, &[name]);
            }
            // Graph ingestion keeps only one record per ID; never authorize an edit
            // against a different map's record when a live peer duplicated an ID.
            if let Some((name, _)) = after
                .maps()
                .into_iter()
                .find(|(name, m)| *name != map && m.contains_key(id))
            {
                report.emit(
                    ID_DUPLICATED,
                    id,
                    "kind",
                    &[id],
                    "Resolve duplicate ID before editing",
                    format!("Remove {id} from {map} or from {name} before editing it"),
                );
                continue;
            }
            let Some(r) = records.get(id) else { continue };
            let prior = old.and_then(|raw| Record::parse(map, id, raw).ok());
            if r.provenance > ctx.max_provenance {
                let advice = if prior.as_ref().is_some_and(|p| {
                    (p.provenance > ctx.max_provenance && !ctx.allow_trust_override)
                        || (p.provenance == Provenance::FromMemory
                            && ctx.max_provenance < Provenance::TextExplicit)
                }) {
                    format!("Leave {id} as it is, or have the author make this change to it")
                } else {
                    format!(
                        "Set provenance on {id} to {} or lower",
                        ctx.max_provenance.name()
                    )
                };
                report.emit(
                    PROVENANCE_CEILING,
                    id,
                    "provenance",
                    &[],
                    "Incoming provenance exceeds caller ceiling",
                    advice,
                );
            }
            if r.provenance == Provenance::FromMemory && r.canon_status == Status::Committed {
                report.emit(
                    MEMORY_COMMITTED,
                    id,
                    "provenance",
                    &[],
                    "Cannot commit unverified memory",
                    format!("Set canon_status on {id} to tentative until the text or the author confirms it"),
                );
            }
            if !ctx.allow_anachrony_exemption
                && matches!(&r.body,Body::Edge(e) if e.flag("anachrony"))
            {
                report.emit(
                    ANACHRONY_UNCONFIRMED,
                    id,
                    "props.anachrony",
                    &[],
                    "Anachrony requires author confirmation",
                    format!("Remove props.anachrony from {id}, or have the author commit it"),
                );
            }
            for (field, permission) in sealed_edits(ctx, r, prior.as_ref()) {
                report.emit(
                    SEALED_CHANGED,
                    id,
                    field,
                    &[],
                    format!("Changing {field} requires author permission"),
                    format!("Leave {field} on {id} as it was, or have the author commit with {permission}"),
                );
            }
            if let Some(old) = prior.as_ref() {
                if r.canon_status != old.canon_status {
                    if let Some((field, permission)) = sealed(ctx, old) {
                        report.emit(
                            SEALED_STATUS,
                            id,
                            "canon_status",
                            &[],
                            format!("Changing the status of a constraint with {field} requires author permission"),
                            format!("Leave canon_status on {id} as it was, or have the author commit with {permission}"),
                        );
                    }
                }
                if old.kind() != r.kind() {
                    report
                        .emit(
                            KIND_CHANGED,
                            id,
                            "kind",
                            &[id],
                            "Record kind is immutable",
                            format!(
                                "Keep {id} a {}, or create the {} under a new ID",
                                old.kind(),
                                r.kind()
                            ),
                        )
                        .kinds(r.kind(), &[old.kind()]);
                } else if matches!(old.body, Body::Delivery(_))
                    && !same_content(&previous[id], json, &[])
                {
                    report.emit(
                        DELIVERY_REWRITTEN,
                        id,
                        "content",
                        &[id],
                        "Delivery is immutable; supersede with a new ID",
                        format!("Supersede {id} with a delivery that has a new ID"),
                    );
                } else if old.invariant() {
                    Retcon { allowed, report }.edit(old, r, &previous[id], json);
                }
                if (old.formal().is_some() || (old.locks().is_some() && !allowed))
                    && r.supersedes.is_some()
                    && r.supersedes != old.supersedes
                {
                    report.emit(
                        SEALED_REUSED,
                        id,
                        "supersedes",
                        &[],
                        "Cannot reuse an author-confirmed constraint as replacement",
                        format!("Create the replacement under a new ID instead of reusing {id}"),
                    );
                }
                if !(old.provenance == Provenance::FromMemory
                    && r.provenance == Provenance::FromMemory
                    && same_content(&previous[id], json, &[]))
                {
                    trust(ctx, r, old, report);
                }
            }
            if r.invariant()
                && !prior.as_ref().is_some_and(Record::invariant)
                && r.provenance < Provenance::TextExplicit
                && !allowed
            {
                report.emit(
                    INVARIANT_UNGROUNDED,
                    id,
                    "provenance",
                    &[],
                    "An invariant fact needs text_explicit or author_stated provenance",
                    format!("Set mutability on {id} to evolving, or have the text or the author ground it"),
                );
            }
            let Some(target) = r.supersedes.as_deref() else {
                continue;
            };
            if let Some(old) = records.get(target) {
                if let Some((field, permission)) = sealed(ctx, old) {
                    report.emit(
                        SEALED_SUPERSEDED,
                        id,
                        "supersedes",
                        &[&old.id],
                        format!("Superseding a constraint with {field} requires author permission"),
                        format!("Leave {target} in place, or have the author commit {id} with {permission}"),
                    );
                }
                if r.canon_status.retired().is_none() {
                    trust(ctx, r, old, report);
                }
            }
            let held = prior
                .as_ref()
                .filter(|p| p.supersedes == r.supersedes)
                .map_or(0, displaces);
            if displaces(r) > held
                && previous
                    .get(target)
                    .and_then(|raw| Record::parse(map, target, raw).ok())
                    .is_some_and(|old| old.invariant())
            {
                Retcon { allowed, report }.emit(
                    target,
                    id,
                    "supersedes",
                    "Invariant fact is superseded",
                );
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
