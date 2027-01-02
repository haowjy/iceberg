//! A read-only MCP server: JSON-RPC 2.0, one message per line.
//!
//! It serves the author's tools, or one view fixed when it starts. The callers of that view are the ones it hides
//! things from, so nothing they can see or send may name the lock or depend on a hidden record.
use crate::check::{check, Options};
use crate::error::{Error, Result};
use crate::project::Project;
use crate::reads;
use iceberg_core::*;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

/// The first is offered to a client that asks for one not listed.
const PROTOCOLS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// Every argument of every tool. A tool takes those in its schema.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Args {
    query: String,
    kinds: Option<Vec<String>>,
    limit: Option<usize>,
    offset: usize,
    mode: ProjectionMode,
    pov: Option<String>,
    page: Option<i64>,
    story: Option<i64>,
    canon_only: bool,
    include_undated: bool,
    include_quotes: bool,
    max_content_rating: Option<ContentRating>,
    inside: Option<String>,
    pack: Option<Pack>,
    record_id: String,
    char_id: Option<String>,
    place_id: Option<String>,
    char_ids: Vec<String>,
    detail: Option<Detail>,
    slice_name: Option<Slice>,
    target_id: Option<String>,
    max_hops: Option<usize>,
    kind: Option<String>,
    commitment: Option<Tier>,
    before_page: Option<i64>,
    diagram: MermaidView,
    center_id: Option<String>,
    hops: Option<usize>,
    target: Option<String>,
    topic: String,
}

struct Tool {
    name: &'static str,
    description: String,
    required: Vec<&'static str>,
    /// Each argument's JSON schema.
    takes: Map<String, Value>,
}

impl Tool {
    fn new(
        name: &'static str,
        description: impl Into<String>,
        required: &[&'static str],
        takes: Value,
    ) -> Self {
        let Value::Object(takes) = takes else {
            unreachable!()
        };
        Self {
            name,
            description: description.into(),
            required: required.to_vec(),
            takes,
        }
    }

    fn json(&self) -> Value {
        json!({
            "name": self.name, "description": self.description, "annotations": {"readOnlyHint": true},
            "inputSchema": {
                "type": "object", "properties": self.takes, "required": self.required, "additionalProperties": false,
            },
        })
    }

    fn args(&self, given: &Value) -> Result<Args> {
        let mut given = match given {
            Value::Null => Map::new(),
            Value::Object(given) => given.clone(),
            _ => {
                return Err(Error::new(
                    "arguments must be an object",
                    "Correct the request",
                ))
            }
        };
        given.retain(|_, value| !value.is_null());
        let name = self.name;
        for (arg, value) in &given {
            let Some(schema) = self.takes.get(arg) else {
                let error = Error::new(
                    format!("{name} does not take {arg}"),
                    "Leave it out, or use a valid option",
                );
                return Err(error.options(self.takes.keys().cloned()));
            };
            if let Some(valid) = schema["enum"]
                .as_array()
                .filter(|valid| !valid.contains(value))
            {
                let error = Error::new(
                    format!("{value} is not a valid {arg}"),
                    "Use one of the valid options",
                );
                return Err(error.options(valid.iter().cloned()));
            }
        }
        if let Some(missing) = self.required.iter().find(|arg| !given.contains_key(**arg)) {
            return Err(Error::new(
                format!("{name} needs {missing}"),
                format!("Add {missing}"),
            ));
        }
        serde_json::from_value(Value::Object(given)).map_err(|e| {
            Error::new(
                format!("That is not a valid request: {e}"),
                "Correct the request",
            )
        })
    }
}

fn with(mut takes: Value, more: Value) -> Value {
    let (Value::Object(takes_map), Value::Object(more)) = (&mut takes, more) else {
        unreachable!()
    };
    takes_map.extend(more);
    takes
}

/// The arguments that may be chosen within any view.
fn shared(mode: ProjectionMode) -> [Value; 5] {
    let text = json!({"type": "string"});
    let list = json!({"type": "array", "items": {"type": "string"}});
    let few = json!({"type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": MAX_LIMIT});
    let kinds = json!({"type": "array", "items": {"type": "string", "enum": mode.record_kinds()}});
    let names: Vec<String> = Slice::for_mode(mode).into_iter().map(Slice::name).collect();
    let from_zero = json!({"type": "integer", "minimum": 0});
    [
        json!({"query": text, "kinds": kinds, "limit": few, "offset": from_zero}),
        json!({"place_id": text, "char_ids": list, "limit": {"type":"integer","minimum":1}}),
        json!({"record_id": text}),
        json!({
            "slice_name": {"type": "string", "enum": names},
            "target_id": text, "limit": {"type":"integer","minimum":1}, "kind": text,
            "max_hops": {"type": "integer", "minimum": 0, "maximum": 4},
        }),
        json!({
            "diagram": {"type": "string", "enum": ["cluster", "causal", "dynamics"], "default": "cluster"},
            "center_id": text, "hops": from_zero,
            "limit": {"type": "integer", "minimum": 1, "default": MermaidOptions::default().max_nodes},
        }),
    ]
}

fn detail(levels: &[&str]) -> Value {
    json!({"detail": {"type": "string", "enum": levels, "default": "compact"}})
}

fn slice_description(mode: ProjectionMode) -> String {
    let available = Slice::for_mode(mode);
    let mut parts = vec![format!(
        "Answer one question about the story, at most {MAX_LIMIT} records except trace_forward (all unless limited)."
    )];
    let group = |s: &Slice| {
        if mode == ProjectionMode::Author {
            s.spec().group
        } else {
            "Slices"
        }
    };
    for items in available.chunk_by(|a, b| group(a) == group(b)) {
        let descriptions = items
            .iter()
            .map(|s| {
                let spec = s.spec();
                let target = match spec.target {
                    SliceTarget::None => String::new(),
                    SliceTarget::Optional("target_id") => " [target_id]".into(),
                    SliceTarget::Required("target_id") => " target_id".into(),
                    SliceTarget::Optional(arg) => format!(" [target_id: {arg}]"),
                    SliceTarget::Required(arg) => format!(" target_id: {arg}"),
                };
                format!("{}{target} ({})", s.name(), spec.summary)
            })
            .collect::<Vec<_>>();
        parts.push(format!(
            "{}: {}.",
            group(&items[0]),
            descriptions.join("; ")
        ));
    }
    parts.join(" ")
}

fn author_tools() -> Vec<Tool> {
    let [find, pov, recall, slice, mermaid] = shared(ProjectionMode::Author);
    let text = json!({"type": "string"});
    let number = json!({"type": "integer"});
    let flag = json!({"type": "boolean", "default": false});
    let cuts = json!({
        "page": number, "story": number, "canon_only": flag, "include_undated": flag,
        "max_content_rating": {"type": "string", "enum": ["general", "teen", "mature", "explicit"]},
        "inside": text,
    });
    let view = with(
        cuts.clone(),
        json!({
            "mode": {"type": "string", "enum": ["author", "pov", "reader"], "default": "author"},
            "pov": text,
        }),
    );
    let levels = detail(&["compact", "names_only", "full"]);
    let few = json!({"type": "integer", "minimum": 1, "maximum": MAX_LIMIT, "default": MAX_LIMIT});
    let slice_only = json!({
        "before_page": number,
        "commitment": {"description":"open_setups: defaults to promised", "type": "string", "enum": ["promised", "ambient", "dropped", "all"]},
    });
    vec![
        Tool::new(
            "ikb_check",
            "Check the whole story for contradictions, compared with its last commit.",
            &[],
            json!({"pack": {"type": "string", "enum": ["fiction", "core"]}}),
        ),
        Tool::new(
            "ikb_pov",
            "What one character may know, for writing from their view. With place_id or char_ids, nearest first, optionally shortened by limit. page (syuzhet) and story (fabula) stop at a page or story time. full detail adds \
             the raw records.",
            &["char_id"],
            with(with(pov, json!({"char_id": text})), with(cuts, levels.clone())),
        ),
        Tool::new(
            "ikb_find",
            "Search records by words. Look here before creating one. mode pov (with pov) or reader (with page) shows \
             only what they know. page (syuzhet) and story (fabula) stop at a page or story time. offset skips the \
             first matches.",
            &["query"],
            with(find, view.clone()),
        ),
        Tool::new(
            "ikb_recall",
            "One record of any status with its source quotes, and the quotes that planted it. include_quotes is for \
             mode reader; the author's view always quotes.",
            &["record_id"],
            with(recall, with(view.clone(), json!({"include_quotes": flag}))),
        ),
        Tool::new(
            "ikb_slice",
            slice_description(ProjectionMode::Author),
            &["slice_name"],
            with(with(slice, slice_only), with(view.clone(), levels.clone())),
        ),
        Tool::new(
            "ikb_passage",
            "Records on a passage (FILE.md or FILE.md:LINE) and the records one step away, each with the relation \
             linking them and the file:line of its own passage.",
            &["target"],
            with(json!({"target": text, "limit": few, "canon_only": flag}), levels),
        ),
        Tool::new(
            "ikb_mermaid",
            "Draw the story as a Mermaid diagram, or with center_id what is within hops of that node.",
            &[],
            with(mermaid, view),
        ),
        Tool::new(
            "ikb_help",
            "Look up a section of the Iceberg schema or error repair guide on demand. Examples: \"schema\", \
             \"schema:Event\", \"schema:Belief\", \"schema:relations\", \"errors\", \"errors:R6_EPISTEMIC_LEAK\", \
             \"errors:epistemic-leak-secret\".",
            &["topic"],
            json!({"topic": text}),
        ),
    ]
}

/// The tools over one view. Their arguments choose only within it.
fn view_tools(mode: ProjectionMode) -> Vec<Tool> {
    let [find, pov, recall, slice, mermaid] = shared(mode);
    // `full` would add source spans, which name the files a record comes up in later.
    let levels = detail(&["compact", "names_only"]);
    let find = Tool::new(
        "ikb_find",
        "Search the story by words; returns IDs. offset skips the first matches.",
        &["query"],
        find,
    );
    let mermaid = Tool::new(
        "ikb_mermaid",
        "Draw the story as a Mermaid diagram, or with center_id what is within hops of that node.",
        &[],
        mermaid,
    );
    let slice = Tool::new(
        "ikb_slice",
        slice_description(mode),
        &["slice_name"],
        with(slice, levels.clone()),
    );
    if mode == ProjectionMode::Reader {
        let recall = Tool::new(
            "ikb_recall",
            "One record with its source quotes, and what planted it.",
            &["record_id"],
            recall,
        );
        return vec![find, recall, slice, mermaid];
    }
    let pov = Tool::new(
        "ikb_pov",
        "Everything the character knows. With a place or people, nearest first, optionally shortened by limit.",
        &[],
        with(pov, levels),
    );
    vec![pov, find, slice, mermaid]
}

struct Server {
    root: PathBuf,
    lock: Option<ProjectionKey>,
    tools: Vec<Tool>,
}

/// Serve until the client closes its end.
pub fn serve(root: PathBuf, lock: Option<ProjectionKey>) -> Result<()> {
    let server = Server {
        tools: lock
            .as_ref()
            .map_or_else(author_tools, |key| view_tools(key.mode)),
        root,
        lock,
    };
    // Fail now, where the operator sees why. The callers of a view get no reason.
    let project = Project::open(&server.root)?;
    if let Some(key) = &server.lock {
        let project = project.readable()?;
        project_snapshot(&project.parsed.maps, key).map_err(|e| {
            match (e, &key.pov_char_id, &key.inside) {
                (ProjectionError::NotFoundOrHidden, Some(who), None) => Error::new(
                    format!("No committed character {who}"),
                    "Correct --lock-pov",
                ),
                (ProjectionError::NotFoundOrHidden, None, Some(tale)) => {
                    Error::new(format!("No committed tale {tale}"), "Correct --lock-inside")
                }
                (ProjectionError::NotFoundOrHidden, Some(who), Some(tale)) => Error::new(
                    format!("No committed character {who} or tale {tale}"),
                    "Correct --lock-pov or --lock-inside",
                ),
                (e, ..) => e.into(),
            }
        })?;
    }
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().split(b'\n') {
        let Ok(line) = line else { break };
        if line.trim_ascii().is_empty() {
            continue;
        }
        if let Some(reply) = server.reply(&line) {
            if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                break;
            }
        }
    }
    Ok(())
}

impl Server {
    fn reply(&self, line: &[u8]) -> Option<Value> {
        let fail = |id: Value, code: i32, message: String| {
            Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
        };
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            return fail(Value::Null, -32700, "Parse error".into());
        };
        let id = message.get("id");
        if id.is_some_and(|v| !v.is_string() && !v.is_i64() && !v.is_u64()) {
            return fail(Value::Null, -32600, "Invalid request".into());
        }
        let id = id.cloned();
        if message["jsonrpc"] != "2.0" {
            return fail(id.unwrap_or_default(), -32600, "Invalid request".into());
        }
        let Some(method) = message["method"].as_str() else {
            // A client answers nothing here, since the server asks nothing.
            let answers = message.get("result").or(message.get("error")).is_some();
            return if answers {
                None
            } else {
                fail(id.unwrap_or_default(), -32600, "Invalid request".into())
            };
        };
        // A notification gets no answer.
        let id = id?;
        if message.get("params").is_some_and(|p| !p.is_object()) {
            return fail(id, -32602, "Expected an object for params".into());
        }
        let params = &message["params"];
        let result = match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = PROTOCOLS
                    .iter()
                    .find(|p| **p == asked)
                    .unwrap_or(&PROTOCOLS[0]);
                json!({
                    "protocolVersion": version, "capabilities": {"tools": {}},
                    "serverInfo": {"name": "iceberg", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": self.instructions(),
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools": self.tools.iter().map(Tool::json).collect::<Vec<_>>()}),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let Some(tool) = self.tools.iter().find(|t| t.name == name) else {
                    return fail(id, -32602, format!("Unknown tool: {name}"));
                };
                let (payload, failed) = match self.call(tool, &params["arguments"]) {
                    Ok(payload) => (payload, false),
                    Err(e) => (e.payload, true),
                };
                json!({"content": [{"type": "text", "text": payload.to_string()}], "isError": failed})
            }
            _ => return fail(id, -32601, format!("Unknown method: {method}")),
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    fn instructions(&self) -> &'static str {
        match &self.lock {
            None => {
                "A story knowledge base in .ikb files, hidden <!-- ikb blocks, and visible ikb fences in .md files. \
                 Edit those files to change it, and run ikb_check when you finish. Never weaken a rule or a secret to \
                 get past an error."
            }
            Some(_) => "A story knowledge base. These tools only read it.",
        }
    }

    fn call(&self, tool: &Tool, given: &Value) -> Result<Value> {
        let args = tool.args(given)?;
        let Some(key) = &self.lock else {
            if tool.name == "ikb_help" {
                return help(&args.topic);
            }
            let key = ProjectionKey {
                pov_char_id: args.pov.clone(),
                as_of_story: args.story,
                as_of_page: args.page,
                canon_only: args.canon_only,
                include_undated_reveals: args.include_undated,
                include_quotes: args.include_quotes,
                max_content_rating: args.max_content_rating,
                inside: args.inside.clone(),
                ..ProjectionKey::new(args.mode)
            };
            let project = Project::open(&self.root)?;
            return match tool.name {
                "ikb_check" => check_all(&project, args.pack),
                "ikb_passage" => {
                    let target = args.target.as_deref().unwrap_or_default();
                    let limit = args.limit.unwrap_or(MAX_LIMIT);
                    let detail = args.detail.unwrap_or(Detail::Compact);
                    reads::passage(&project.readable()?, target, detail, limit, args.canon_only)
                }
                _ => read(&project.readable()?, tool.name, &key, args, false),
            };
        };
        let project = Project::open(&self.root)
            .and_then(Project::readable)
            .map_err(|_| Error::new("The story cannot be read right now", "Try again later"))?;
        read(&project, tool.name, key, args, true)
    }
}

fn read(
    project: &Project,
    tool: &str,
    key: &ProjectionKey,
    args: Args,
    locked: bool,
) -> Result<Value> {
    let limit = args.limit.unwrap_or(MAX_LIMIT);
    let detail = args.detail.unwrap_or(Detail::Compact);
    match tool {
        "ikb_pov" => {
            let own = ProjectionKey {
                mode: ProjectionMode::Pov,
                pov_char_id: args.char_id,
                ..key.clone()
            };
            let scene = reads::Scene {
                place: args.place_id.as_deref(),
                chars: &args.char_ids,
                known_only: locked,
                limit: args.limit,
            };
            reads::pov(
                project,
                if locked { key } else { &own },
                scene,
                detail,
                false,
            )
        }
        "ikb_find" => reads::find(
            project,
            key,
            &args.query,
            args.kinds.as_deref(),
            limit,
            args.offset,
        ),
        "ikb_recall" => reads::recall(project, key, &args.record_id, Detail::Full),
        "ikb_slice" => {
            let slice = args.slice_name.expect("it is required");
            let options = SliceOptions {
                max_hops: args.max_hops,
                kind: args.kind,
                commitment: args.commitment,
                before_page: args.before_page,
                detail,
                limit: args.limit,
                ..SliceOptions::for_key(key)
            };
            reads::slice(project, slice, args.target_id.as_deref(), &options)
        }
        "ikb_mermaid" => {
            let defaults = MermaidOptions::default();
            let options = MermaidOptions {
                view: args.diagram,
                center_id: args.center_id,
                hops: args.hops.unwrap_or(defaults.hops),
                max_nodes: args.limit.unwrap_or(defaults.max_nodes),
                ..defaults
            };
            reads::mermaid(project, key, options)
        }
        _ => unreachable!("every tool is listed"),
    }
}

/// Its callers are agents, whatever `IKB_TRUST_MODE` says.
fn check_all(project: &Project, pack: Option<Pack>) -> Result<Value> {
    let options = Options {
        pack,
        ..Default::default()
    };
    Ok(check(project, &options)?.json(project, false))
}

fn help(topic: &str) -> Result<Value> {
    match resolve_help(topic) {
        Ok(content) => Ok(json!({"ok": true, "topic": topic, "content": content})),
        Err(e) => Err(Error::new(e.message, e.advice).options(e.options)),
    }
}
