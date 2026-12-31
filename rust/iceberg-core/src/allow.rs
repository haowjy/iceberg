use super::*;
use crate::dsl::nfc;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AllowedDiagnostic {
    pub diagnostic: Diagnostic,
    pub allow: AllowDirective,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AllowResult {
    pub active: Vec<Diagnostic>,
    pub suppressed: Vec<AllowedDiagnostic>,
    /// Each `@allow` that does not hold, and what `active` says about it.
    pub refused: Vec<AllowedDiagnostic>,
}

fn short_sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes())[..4]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The hash an `@allow` of these records must carry: their content as written, whatever the order of
/// JSON keys or of `refs`. `None` if one of them does not exist.
pub fn allow_hash(maps: &RawKbMaps, target: &str, refs: &[String]) -> Option<String> {
    let record = |id: &str| {
        let id = nfc(id);
        let json = maps.maps().iter().find_map(|(_, map)| map.get(&id))?;
        let mut value: Value = serde_json::from_str(json).ok()?;
        // Another crate in the build may turn on serde_json's `preserve_order`.
        value.sort_all_objects();
        Some(value)
    };
    let refs: BTreeSet<_> = refs.iter().map(|id| nfc(id)).collect();
    let content: Vec<_> = std::iter::once(record(target))
        .chain(refs.iter().map(|id| record(id)))
        .collect::<Option<_>>()?;
    Some(short_sha256(&Value::from(content).to_string()))
}

/// The hash of a paragraph as a reader sees it: without HTML comments, line breaks or spacing.
pub fn normalize_paragraph_hash(text: &str) -> String {
    let mut shown = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("<!--") {
        let Some((_, after)) = after.split_once("-->") else {
            break;
        };
        shown += before;
        rest = after;
    }
    shown += rest;
    let words: Vec<_> = shown.split_whitespace().collect();
    short_sha256(&nfc(&words.join(" ")))
}

/// Set aside each warning that a current `@allow` covers. Without `refs` it covers every such warning on
/// its target; with them, only those whose witnesses it names. An error is never set aside.
pub fn apply_allows(
    diagnostics: Vec<Diagnostic>,
    maps: &RawKbMaps,
    allows: &[AllowDirective],
) -> AllowResult {
    let mut report = Report::default();
    let mut current = Vec::new();
    let mut unmet = Vec::new();
    for a in allows {
        let at = format!("the @allow at {}:{}", a.file, a.line);
        let refs: Vec<_> = a.refs.iter().map(String::as_str).collect();
        if CODES
            .iter()
            .any(|c| c.code == a.code && c.severity == "error")
        {
            report.emit(
                CANNOT_SUPPRESS_ERROR,
                &a.target,
                "code",
                &refs,
                format!("{} is an error, which {at} cannot suppress", a.code),
                format!("Delete {at} and repair {}", a.target),
            );
            unmet.push(a);
            continue;
        }
        let (message, advice) = match allow_hash(maps, &a.target, &a.refs) {
            Some(hash) if hash == a.hash => {
                current.push(a);
                continue;
            }
            Some(hash) => (
                format!("A record changed since {at} was written"),
                format!(
                    "Reread {}, then set hash={hash} if {} is still acceptable, or delete {at}",
                    std::iter::once(a.target.as_str())
                        .chain(refs.iter().copied())
                        .collect::<Vec<_>>()
                        .join(", "),
                    a.code
                ),
            ),
            None => (
                format!("A record that {at} names does not exist"),
                format!("Correct target and refs, or delete {at}"),
            ),
        };
        report.emit(SUPPRESSION_STALE, &a.target, "hash", &refs, message, advice);
        unmet.push(a);
    }

    let mut result = AllowResult {
        active: vec![],
        suppressed: vec![],
        refused: vec![],
    };
    for diagnostic in diagnostics {
        let allow = current.iter().find(|a| {
            diagnostic.severity == "warning"
                && diagnostic.code == a.code
                && diagnostic.subject_id == a.target
                && (a.refs.is_empty()
                    || diagnostic
                        .witness_ids
                        .iter()
                        .all(|id| *id == a.target || a.refs.contains(id)))
        });
        match allow {
            Some(&allow) => result.suppressed.push(AllowedDiagnostic {
                diagnostic,
                allow: allow.clone(),
            }),
            None => result.active.push(diagnostic),
        }
    }
    for ((_, diagnostic), allow) in report.items.into_iter().zip(unmet) {
        result.active.push(diagnostic.clone());
        result.refused.push(AllowedDiagnostic {
            diagnostic,
            allow: allow.clone(),
        });
    }
    result
}
