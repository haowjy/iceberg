use core_lib::{
    AllowDirective, CommitContext, Historical, Pack, RawKbMaps, Strings, ABI_VERSION, CODES,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = include_str!("types.d.ts");

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ValidateOptions {
    pack: Pack,
    source_texts: Option<Strings>,
    historical_status: Option<BTreeMap<String, Historical>>,
    changed_seeds: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TransactionOptions {
    context: CommitContext,
    pack: Pack,
    source_texts: Option<Strings>,
    op_indices: Option<BTreeMap<String, usize>>,
    historical_status: Option<BTreeMap<String, Historical>>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MergeOptions {
    context: CommitContext,
    pack: Pack,
    source_texts: Option<Strings>,
}

fn error(name: &str, e: impl std::fmt::Display) -> JsError {
    JsError::new(&format!("{name}: {e}"))
}

fn read<T: DeserializeOwned>(name: &str, value: &JsValue) -> Result<T, JsError> {
    let json = js_sys::JSON::stringify(value)
        .ok()
        .and_then(|s| s.as_string())
        .ok_or_else(|| error(name, "expected an object"))?;
    serde_json::from_str(&json).map_err(|e| error(name, e))
}

fn options<T: DeserializeOwned + Default>(value: &JsValue) -> Result<T, JsError> {
    if value.is_undefined() {
        return Ok(T::default());
    }
    read("options", value)
}

fn write(value: &impl Serialize) -> Result<JsValue, JsError> {
    let json = serde_json::to_string(value)?;
    js_sys::JSON::parse(&json).map_err(|_| JsError::new("result is not valid JSON"))
}

#[wasm_bindgen(js_name = abiVersion)]
pub fn abi_version() -> u32 {
    ABI_VERSION
}

/// Every rule and code the validator can emit, with its default severity.
#[wasm_bindgen(js_name = diagnosticCodes, unchecked_return_type = "DiagnosticCode[]")]
pub fn diagnostic_codes() -> Result<JsValue, JsError> {
    let codes: Vec<_> = CODES
        .iter()
        .map(|c| serde_json::json!({"rule_id": c.rule, "code": c.code, "severity": c.severity}))
        .collect();
    write(&codes)
}

/// Check a whole knowledge base.
#[wasm_bindgen(unchecked_return_type = "ValidationResponse")]
pub fn validate(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "ValidateOptions")]
    opts: &JsValue,
) -> Result<JsValue, JsError> {
    let o: ValidateOptions = options(opts)?;
    write(&core_lib::validate_raw_maps(
        &read("kb", kb)?,
        o.pack,
        o.source_texts.as_ref(),
        o.historical_status.as_ref(),
        o.changed_seeds.as_deref(),
    ))
}

/// Compare two versions and report which errors the change introduced.
#[wasm_bindgen(js_name = validateTransaction, unchecked_return_type = "TransactionResult")]
pub fn validate_transaction(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] before: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] after: &JsValue,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "TransactionOptions")]
    opts: &JsValue,
) -> Result<JsValue, JsError> {
    let o: TransactionOptions = options(opts)?;
    write(&core_lib::validate_transaction(
        &read("before", before)?,
        &read("after", after)?,
        &o.context,
        o.pack,
        o.source_texts.as_ref(),
        o.op_indices.as_ref(),
        o.historical_status.as_ref(),
    ))
}

/// Merge `branch` into `target` from their common `base` and list the conflicts.
#[wasm_bindgen(js_name = planMerge, unchecked_return_type = "MergePlan")]
pub fn plan_merge(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] base: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] target: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] branch: &JsValue,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "MergeOptions")]
    opts: &JsValue,
) -> Result<JsValue, JsError> {
    let o: MergeOptions = options(opts)?;
    write(&core_lib::plan_merge(
        &read::<RawKbMaps>("base", base)?,
        &read("target", target)?,
        &read("branch", branch)?,
        &o.context,
        o.pack,
        o.source_texts.as_ref(),
    ))
}

/// Parse `[path, text]` files as one knowledge base. A `.md` file is read for its fenced `ikb` blocks.
#[wasm_bindgen(js_name = parseDslFiles, unchecked_return_type = "ParseResult")]
pub fn parse_dsl_files(
    #[wasm_bindgen(unchecked_param_type = "[path: string, text: string][]")] files: &JsValue,
) -> Result<JsValue, JsError> {
    write(&core_lib::parse_dsl_files(&read::<Vec<_>>("files", files)?))
}

/// Set aside the warnings that a current `@allow` covers.
#[wasm_bindgen(js_name = applyAllows, unchecked_return_type = "AllowResult")]
pub fn apply_allows(
    #[wasm_bindgen(unchecked_param_type = "Diagnostic[]")] diagnostics: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "AllowDirective[]")] allows: &JsValue,
) -> Result<JsValue, JsError> {
    write(&core_lib::apply_allows(
        read("diagnostics", diagnostics)?,
        &read("kb", kb)?,
        &read::<Vec<AllowDirective>>("allows", allows)?,
    ))
}
