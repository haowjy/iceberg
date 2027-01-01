use super::*;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommitContext {
    pub max_provenance: Provenance,
    pub allow_trust_override: bool,
    pub allow_anachrony_exemption: bool,
}
impl Default for CommitContext {
    fn default() -> Self {
        Self {
            max_provenance: Provenance::ModelInferred,
            allow_trust_override: false,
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
    "keep",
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

/// Each step hides the predecessor in another view. A hypothetical
/// replacement promoted to tentative now hides it in --include-tentative.
fn displaces(r: &Record) -> u8 {
    match r.canon_status {
        Status::Committed => 3,
        Status::Tentative => 2,
        Status::Hypothetical => 1,
        Status::Rejected | Status::Shelved => 0,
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
) -> (Vec<String>, bool) {
    let mut seeds = Vec::new();
    let mut may_cut = false;
    let allowed = ctx.allow_trust_override;
    for ((map, previous), (_, entries)) in before.maps().into_iter().zip(after.maps()) {
        for (id, raw) in previous {
            if entries.contains_key(id) {
                continue;
            }
            may_cut = true;
            if let Ok(old) = Record::parse(map, id, raw) {
                if old.provenance > ctx.max_provenance && !allowed {
                    report.emit(
                        PROTECTED_REMOVED,
                        id,
                        "id",
                        &[],
                        "Cannot remove protected record",
                        format!("Keep {id}, or have the author reject it"),
                    );
                }
                if old.keep && !allowed {
                    report.emit(
                        KEEP_UNAUTHORED,
                        id,
                        "keep",
                        &[],
                        "Cannot remove a keep record without author permission",
                        format!("Keep {id}, or have the author remove it"),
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
            // A fresh record cannot remove support unless it replaces another.
            // Renaming a character or moving a scene changes no dependency.
            may_cut |= r.supersedes.is_some()
                || prior.as_ref().is_some_and(|p| {
                    p.canon_status != r.canon_status
                        || !matches!(p.body, Body::Char(_) | Body::Event(_) | Body::Fact(_))
                });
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
            if !allowed
                && (r.keep || prior.as_ref().is_some_and(|p| p.keep))
                && prior.as_ref() != Some(r)
            {
                let field = match &prior {
                    Some(p) if p.keep && r.keep && p.canon_status != r.canon_status => {
                        "canon_status"
                    }
                    Some(p) if p.keep && r.keep => "content",
                    _ => "keep",
                };
                report.emit(
                    KEEP_UNAUTHORED,
                    id,
                    field,
                    &[],
                    "Only the author can mark or change a kept record",
                    format!("Leave {id} as it was, or have the author change it"),
                );
            }
            if let Some(old) = prior.as_ref() {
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
                if r.canon_status.retired().is_none() {
                    trust(ctx, r, old, report);
                }
            }
            let held = prior
                .as_ref()
                .filter(|p| p.supersedes == r.supersedes)
                .map_or(0, displaces);
            if displaces(r) > held {
                if let Some(old_target) = before
                    .maps()
                    .into_iter()
                    .find_map(|(kind, rows)| Record::parse(kind, target, rows.get(target)?).ok())
                {
                    if old_target.invariant() {
                        Retcon { allowed, report }.emit(
                            target,
                            id,
                            "supersedes",
                            "Invariant fact is superseded",
                        );
                    }
                    if old_target.keep && !allowed {
                        report.emit(
                            KEEP_UNAUTHORED,
                            id,
                            "supersedes",
                            &[target],
                            "Cannot supersede a keep record without author permission",
                            format!(
                                "Clear supersedes on {id}, or have the author replace {target}"
                            ),
                        );
                    }
                }
            }
        }
    }
    (seeds, may_cut)
}

/// A model could otherwise erase the only reason for a kept scene by
/// taking out its depends_on edge along with the premise.
fn protect_support(before: &RawKbMaps, after: &Records, seeds: &[String], report: &mut Report) {
    if !after.values().any(|r| r.keep) {
        return;
    }
    let old = ingest(before, None, &mut Report::default());
    let edited = seeds.iter().map(String::as_str).collect();
    let mut statuses = old.values().chain(after.values()).map(|r| r.canon_status);
    let tentative = statuses.clone().any(|s| s == Status::Tentative);
    let hypothetical = statuses.any(|s| s == Status::Hypothetical);
    // Canon, the author's tentative view, and the full plan. Skip identical cuts.
    let views = [
        Some((false, false)),
        tentative.then_some((true, false)),
        hypothetical.then_some((true, true)),
    ];
    for (include_tentative, include_hypothetical) in views.into_iter().flatten() {
        let q = QueryContext {
            include_tentative,
            include_hypothetical,
            ..Default::default()
        };
        let prior = snapshot::cut(&old, &q).0;
        let current = snapshot::cut(after, &q).0;
        let removed = prior
            .records
            .values()
            .filter(|r| match current.get(&r.id) {
                None => true,
                Some(now) => match (&r.body, &now.body) {
                    (Body::Edge(a), Body::Edge(b)) => {
                        a.rel != b.rel || a.src != b.src || a.dst.as_set() != b.dst.as_set()
                    }
                    (Body::Reader(a), Body::Reader(b)) => {
                        a.target != b.target
                            || b.exposure == schema::Exposure::Withheld && a.exposure != b.exposure
                    }
                    _ => false,
                },
            })
            .map(|r| r.id.as_str())
            .collect::<HashSet<_>>();
        if removed.is_empty() && seeds.is_empty() {
            continue;
        }
        for (id, loss) in refactor::DepIndex::before_edit(&prior, &current, &edited).sweep(&removed)
        {
            if prior.records[id].keep && loss.breaks_keep() {
                report.emit(
                    KEEP_UNAUTHORED,
                    id,
                    "support",
                    &[],
                    "The change takes away the support for a kept record",
                    format!("Restore the records supporting {id}, or ask the author to revise it"),
                );
            }
        }
    }
}

pub fn validate_transaction(
    before: &RawKbMaps,
    after: &RawKbMaps,
    ctx: &CommitContext,
    pack: Pack,
    source_texts: Option<&Documents>,
    op_indices: Option<&BTreeMap<String, usize>>,
    historical_status: Option<&History>,
) -> TransactionValidationResult {
    let mut report = Report::default();
    let records = ingest(after, source_texts, &mut report);
    let (seeds, may_cut) = envelope(before, after, &records, ctx, &mut report);
    if !ctx.allow_trust_override && may_cut {
        protect_support(before, &records, &seeds, &mut report);
    }
    check_graph(&records, pack, historical_status, &seeds, &mut report);
    let mut base = Report::default();
    if report.items.iter().any(|(_, d)| d.severity == "error") {
        let records = ingest(before, None, &mut base);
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
