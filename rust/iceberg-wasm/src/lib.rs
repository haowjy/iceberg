use core_lib::{
    AllowDirective, CommitContext, ContentRating, Detail, Documents, Historical, MermaidOptions,
    Pack, Passage, ProjectionKey, RawKbMaps, Slice, SliceOptions, ABI_VERSION, CODES, MAX_LIMIT,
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
    source_texts: Option<Documents>,
    historical_status: Option<BTreeMap<String, Historical>>,
    changed_seeds: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TransactionOptions {
    context: CommitContext,
    pack: Pack,
    source_texts: Option<Documents>,
    op_indices: Option<BTreeMap<String, usize>>,
    historical_status: Option<BTreeMap<String, Historical>>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct MergeOptions {
    context: CommitContext,
    pack: Pack,
    source_texts: Option<Documents>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PovOptions {
    as_of_story: Option<i64>,
    as_of_page: Option<i64>,
    canon_only: bool,
    include_undated_reveals: bool,
    max_content_rating: Option<ContentRating>,
    inside: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ReaderOptions {
    as_of_story: Option<i64>,
    canon_only: bool,
    include_undated_reveals: bool,
    include_quotes: bool,
    max_content_rating: Option<ContentRating>,
    inside: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FindOptions {
    kinds: Option<Vec<String>>,
    limit: Option<usize>,
    offset: usize,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PassageOptions {
    canon_only: bool,
    detail: Option<Detail>,
    limit: Option<usize>,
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

fn optional<T: DeserializeOwned + Default>(name: &str, value: &JsValue) -> Result<T, JsError> {
    if value.is_undefined() {
        return Ok(T::default());
    }
    read(name, value)
}

fn options<T: DeserializeOwned + Default>(value: &JsValue) -> Result<T, JsError> {
    optional("options", value)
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

/// Parse `[path, text]` files as one knowledge base. A `.md` file is read for its hidden `<!-- ikb` blocks and visible fenced `ikb` blocks.
#[wasm_bindgen(js_name = parseDslFiles, unchecked_return_type = "ParseResult")]
pub fn parse_dsl_files(
    #[wasm_bindgen(unchecked_param_type = "[path: string, text: string][]")] files: &JsValue,
) -> Result<JsValue, JsError> {
    write(&core_lib::parse_dsl_files(&read::<Vec<_>>("files", files)?))
}

/// Remove HTML comments from a Markdown document, leaving what a blind reader or publisher sees.
#[wasm_bindgen(js_name = stripComments)]
pub fn strip_comments(text: &str) -> String {
    core_lib::strip_comments(text)
}

/// The reader-visible paragraphs of a Markdown document, with real 1-based line numbers and hashes.
#[wasm_bindgen(unchecked_return_type = "Paragraph[]")]
pub fn paragraphs(text: &str) -> Result<JsValue, JsError> {
    write(&core_lib::paragraphs(text))
}

/// Author-side query for the records on `file` (or `file:line`) and those one step away.
#[wasm_bindgen(js_name = queryPassage, unchecked_return_type = "PassageReport")]
pub fn query_passage(
    #[wasm_bindgen(unchecked_param_type = "[path: string, text: string][]")] files: &JsValue,
    file: &str,
    line: Option<usize>,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "PassageOptions")]
    opts: &JsValue,
) -> Result<JsValue, JsError> {
    let files: Vec<(String, String)> = read("files", files)?;
    let o: PassageOptions = options(opts)?;
    let parsed = core_lib::parse_dsl_files(&files);
    if !parsed.errors.is_empty() {
        return Err(error("files", &parsed.errors[0].message));
    }
    write(&core_lib::query_passage(
        &parsed,
        file,
        line,
        o.detail.unwrap_or(Detail::Compact),
        o.limit.unwrap_or(MAX_LIMIT),
        o.canon_only,
    )?)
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

/// What one character may see.
#[wasm_bindgen(js_name = projectPov, unchecked_return_type = "Snapshot")]
pub fn project_pov(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    #[wasm_bindgen(js_name = charId)] char_id: &str,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "PovOptions")] opts: &JsValue,
) -> Result<JsValue, JsError> {
    let o: PovOptions = options(opts)?;
    let key = ProjectionKey {
        as_of_story: o.as_of_story,
        as_of_page: o.as_of_page,
        canon_only: o.canon_only,
        include_undated_reveals: o.include_undated_reveals,
        max_content_rating: o.max_content_rating,
        inside: o.inside,
        ..ProjectionKey::pov(char_id)
    };
    write(&core_lib::project_snapshot(&read("kb", kb)?, &key)?)
}

/// What a reader who has finished `page` has been shown.
#[wasm_bindgen(js_name = projectReader, unchecked_return_type = "Snapshot")]
pub fn project_reader(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    page: i32,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "ReaderOptions")]
    opts: &JsValue,
) -> Result<JsValue, JsError> {
    let o: ReaderOptions = options(opts)?;
    let key = ProjectionKey {
        as_of_story: o.as_of_story,
        canon_only: o.canon_only,
        include_undated_reveals: o.include_undated_reveals,
        include_quotes: o.include_quotes,
        max_content_rating: o.max_content_rating,
        inside: o.inside,
        ..ProjectionKey::reader(page.into())
    };
    write(&core_lib::project_snapshot(&read("kb", kb)?, &key)?)
}

/// The records of one view whose text holds the most words of `query`.
#[wasm_bindgen(js_name = findRecords, unchecked_return_type = "FoundRecords")]
pub fn find_records(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "ProjectionKey")] key: &JsValue,
    query: &str,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "FindOptions")]
    opts: &JsValue,
) -> Result<JsValue, JsError> {
    let o: FindOptions = options(opts)?;
    write(&core_lib::find_records(
        &read("kb", kb)?,
        &read("key", key)?,
        query,
        o.kinds.as_deref(),
        o.limit.unwrap_or(MAX_LIMIT),
        o.offset,
    )?)
}

/// Run one slice. `target` is the record to start from, for the slices that need one.
#[wasm_bindgen(js_name = runSlice, unchecked_return_type = "SliceReport")]
pub fn run_slice(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "SliceName")] slice: &JsValue,
    target: Option<String>,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "SliceOptions")]
    opts: &JsValue,
) -> Result<JsValue, JsError> {
    write(&core_lib::run_slice(
        &read("kb", kb)?,
        read::<Slice>("slice", slice)?,
        target.as_deref(),
        &options::<SliceOptions>(opts)?,
    )?)
}

/// A Mermaid diagram of one view.
#[wasm_bindgen(js_name = toMermaid)]
pub fn to_mermaid(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    #[wasm_bindgen(unchecked_param_type = "ProjectionKey")] key: &JsValue,
    #[wasm_bindgen(js_name = options, unchecked_optional_param_type = "MermaidOptions")]
    opts: &JsValue,
) -> Result<String, JsError> {
    Ok(core_lib::to_mermaid(
        &read("kb", kb)?,
        &read("key", key)?,
        &options::<MermaidOptions>(opts)?,
    )?)
}

/// The whole project as Markdown for its author, secrets included, with a link and a passage for every source.
#[wasm_bindgen(js_name = renderProjectMarkdown)]
pub fn render_project_markdown(
    #[wasm_bindgen(unchecked_param_type = "KbMaps")] kb: &JsValue,
    #[wasm_bindgen(js_name = sourceTexts, unchecked_optional_param_type = "Record<string, string>")]
    source_texts: &JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "Record<string, Passage>")] passages: &JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "boolean")] canon_only: Option<bool>,
) -> Result<String, JsError> {
    Ok(core_lib::render_project_markdown_with_passages(
        &read("kb", kb)?,
        &optional::<BTreeMap<String, Passage>>("passages", passages)?,
        &optional::<Documents>("sourceTexts", source_texts)?,
        "",
        canon_only.unwrap_or_default(),
    )?)
}

/// Look up a section of the Iceberg schema or error repair guide (`"schema"`, `"schema:Event"`, `"errors"`, `"errors:epistemic-leak-secret"`).
#[wasm_bindgen(js_name = skillHelp)]
pub fn skill_help(topic: &str) -> Result<String, JsError> {
    core_lib::skill_help(topic).map_err(|e| JsError::new(&e))
}
