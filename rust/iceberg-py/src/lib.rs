use core_lib::{Historical, Pack, RawKbMaps, Strings, ABI_VERSION, CODES};
use pyo3::{exceptions::PyValueError, prelude::*};
use serde_json::{from_str, from_value, to_string, Value};
use std::collections::BTreeMap;

type Maps = BTreeMap<String, Strings>;
type History = BTreeMap<String, Historical>;

fn error(e: serde_json::Error) -> PyErr {
    PyValueError::new_err(e.to_string())
}
fn parse_pack(pack: &str) -> PyResult<Pack> {
    from_value(Value::from(pack)).map_err(error)
}
fn parse_history(history: Option<Strings>) -> PyResult<Option<History>> {
    history
        .map(|h| {
            h.into_iter()
                .map(|(k, v)| Ok((k, from_value(Value::from(v)).map_err(error)?)))
                .collect()
        })
        .transpose()
}
fn unpack(mut maps: Maps) -> PyResult<RawKbMaps> {
    let result = RawKbMaps {
        nodes: maps.remove("nodes").unwrap_or_default(),
        edges: maps.remove("edges").unwrap_or_default(),
        deliveries: maps.remove("deliveries").unwrap_or_default(),
        beliefs: maps.remove("beliefs").unwrap_or_default(),
        reader: maps.remove("reader").unwrap_or_default(),
        signals: maps.remove("signals").unwrap_or_default(),
    };
    if let Some(key) = maps.keys().next() {
        return Err(PyValueError::new_err(format!("Unknown map: {key}")));
    }
    Ok(result)
}

#[pyfunction]
fn abi_version() -> u32 {
    ABI_VERSION
}

/// Every (rule_id, code, default severity) the validator can emit.
#[pyfunction]
fn diagnostic_codes() -> Vec<(&'static str, &'static str, &'static str)> {
    CODES.iter().map(|c| (c.rule, c.code, c.severity)).collect()
}

#[pyfunction(signature=(maps_json,pack="fiction",source_texts_json=None,historical_status_json=None,changed_seeds=None))]
fn validate_raw_maps_json(
    maps_json: &str,
    pack: &str,
    source_texts_json: Option<&str>,
    historical_status_json: Option<&str>,
    changed_seeds: Option<Vec<String>>,
) -> PyResult<String> {
    let maps = from_str(maps_json).map_err(error)?;
    let texts = source_texts_json.map(from_str).transpose().map_err(error)?;
    let history = historical_status_json
        .map(from_str)
        .transpose()
        .map_err(error)?;
    to_string(&core_lib::validate_raw_maps(
        &maps,
        parse_pack(pack)?,
        texts.as_ref(),
        history.as_ref(),
        changed_seeds.as_deref(),
    ))
    .map_err(error)
}

#[allow(clippy::too_many_arguments)]
#[pyfunction(signature=(nodes,edges,deliveries,beliefs,reader,signals,pack="fiction",source_texts=None,historical_status=None,changed_seeds=None))]
fn validate_raw_maps(
    nodes: Strings,
    edges: Strings,
    deliveries: Strings,
    beliefs: Strings,
    reader: Strings,
    signals: Strings,
    pack: &str,
    source_texts: Option<Strings>,
    historical_status: Option<Strings>,
    changed_seeds: Option<Vec<String>>,
) -> PyResult<String> {
    let maps = RawKbMaps {
        nodes,
        edges,
        deliveries,
        beliefs,
        reader,
        signals,
    };
    to_string(&core_lib::validate_raw_maps(
        &maps,
        parse_pack(pack)?,
        source_texts.as_ref(),
        parse_history(historical_status)?.as_ref(),
        changed_seeds.as_deref(),
    ))
    .map_err(error)
}

#[pyfunction(signature=(before,after,commit_ctx_json,pack="fiction",source_texts=None,op_indices=None,historical_status=None))]
fn validate_transaction(
    before: Maps,
    after: Maps,
    commit_ctx_json: &str,
    pack: &str,
    source_texts: Option<Strings>,
    op_indices: Option<BTreeMap<String, usize>>,
    historical_status: Option<Strings>,
) -> PyResult<String> {
    to_string(&core_lib::validate_transaction(
        &unpack(before)?,
        &unpack(after)?,
        &from_str(commit_ctx_json).map_err(error)?,
        parse_pack(pack)?,
        source_texts.as_ref(),
        op_indices.as_ref(),
        parse_history(historical_status)?.as_ref(),
    ))
    .map_err(error)
}

#[pyfunction(signature=(base,target,branch,commit_ctx_json,pack="fiction",source_texts=None))]
fn plan_merge(
    base: Maps,
    target: Maps,
    branch: Maps,
    commit_ctx_json: &str,
    pack: &str,
    source_texts: Option<Strings>,
) -> PyResult<String> {
    to_string(&core_lib::plan_merge(
        &unpack(base)?,
        &unpack(target)?,
        &unpack(branch)?,
        &from_str(commit_ctx_json).map_err(error)?,
        parse_pack(pack)?,
        source_texts.as_ref(),
    ))
    .map_err(error)
}

/// Parse `(path, text)` files. Returns a `ParseResult` as JSON.
#[pyfunction]
fn parse_dsl_files(files: Vec<(String, String)>) -> PyResult<String> {
    to_string(&core_lib::parse_dsl_files(&files)).map_err(error)
}

/// Split diagnostics into `active` and `suppressed`, as JSON.
#[pyfunction]
fn apply_allows(diagnostics_json: &str, maps: Maps, allows_json: &str) -> PyResult<String> {
    let allows: Vec<_> = from_str(allows_json).map_err(error)?;
    to_string(&core_lib::apply_allows(
        from_str(diagnostics_json).map_err(error)?,
        &unpack(maps)?,
        &allows,
    ))
    .map_err(error)
}

/// The hash an `@allow` of these records must carry, or None if one does not exist.
#[pyfunction(signature=(maps,target,refs=vec![]))]
fn allow_hash(maps: Maps, target: &str, refs: Vec<String>) -> PyResult<Option<String>> {
    Ok(core_lib::allow_hash(&unpack(maps)?, target, &refs))
}

#[pyfunction]
fn normalize_paragraph_hash(text: &str) -> String {
    core_lib::normalize_paragraph_hash(text)
}

#[pymodule]
fn iceberg_core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(diagnostic_codes, m)?)?;
    m.add_function(wrap_pyfunction!(validate_raw_maps_json, m)?)?;
    m.add_function(wrap_pyfunction!(validate_raw_maps, m)?)?;
    m.add_function(wrap_pyfunction!(validate_transaction, m)?)?;
    m.add_function(wrap_pyfunction!(plan_merge, m)?)?;
    m.add_function(wrap_pyfunction!(parse_dsl_files, m)?)?;
    m.add_function(wrap_pyfunction!(apply_allows, m)?)?;
    m.add_function(wrap_pyfunction!(allow_hash, m)?)?;
    m.add_function(wrap_pyfunction!(normalize_paragraph_hash, m)?)?;
    Ok(())
}
