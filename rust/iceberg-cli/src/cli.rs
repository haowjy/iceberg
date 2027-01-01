//! The command line: 15 commands that print text, or with `--json` what they found as data.
use crate::check::{check, warnings, Base, Options};
use crate::error::{Error, Result};
use crate::project::{find_root, Project};
use crate::spans::{verify, ProseSource};
use crate::{drift, mcp, reads, text};
use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::error::{ContextKind, ErrorKind};
use clap::{Args, CommandFactory, Parser, Subcommand};
use iceberg_core::schema::NODE_KINDS;
use iceberg_core::*;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

/// Check a story's facts for contradictions.
///
/// It reads .ikb files, hidden `<!-- ikb` blocks, and visible fenced `ikb` blocks in .md files in the project around the current folder.
#[derive(Parser)]
#[command(
    name = "ikb",
    version,
    disable_help_subcommand = true,
    arg_required_else_help = false
)]
struct Cli {
    #[command(flatten)]
    common: Common,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Args)]
struct Common {
    /// Project folder (default: the nearest with iceberg.toml or .git)
    #[arg(long, global = true, value_name = "DIR")]
    root: Option<PathBuf>,
    /// Output structured JSON
    #[arg(long, global = true)]
    json: bool,
}

/// An option with the values of one of the core's enums.
fn one_of<T>(names: impl Into<PossibleValuesParser>) -> impl TypedValueParser<Value = T>
where
    T: DeserializeOwned + Clone + Send + Sync + 'static,
{
    let parse = |name: String| serde_json::from_value(name.into()).expect("each name is a variant");
    names.into().map(parse)
}

const PACKS: [&str; 2] = ["fiction", "core"];
const MODES: [&str; 3] = ["author", "pov", "reader"];
const DETAILS: [&str; 3] = ["full", "compact", "names_only"];
const RATINGS: [&str; 4] = ["general", "teen", "mature", "explicit"];
const FORMATS: [&str; 3] = ["text", "md", "json"];

fn slice_names() -> Vec<String> {
    Slice::ALL.map(Slice::name).into()
}

#[derive(Args)]
struct Cuts {
    /// Story-time cutoff (fabula)
    #[arg(long, value_name = "N", allow_negative_numbers = true)]
    story: Option<i64>,
    /// Page cutoff (syuzhet)
    #[arg(long, value_name = "N", allow_negative_numbers = true)]
    page: Option<i64>,
    /// Include tentative records
    #[arg(long)]
    include_tentative: bool,
    /// With a cutoff: include what has no date
    #[arg(long)]
    include_undated: bool,
    /// Redact the prose of records rated above this
    #[arg(long, value_name = "RATING", value_parser = one_of::<ContentRating>(RATINGS))]
    max_content_rating: Option<ContentRating>,
}

#[derive(Args)]
struct View {
    /// Who is looking: the author sees everything
    #[arg(long, default_value = "author", value_parser = one_of::<ProjectionMode>(MODES))]
    mode: ProjectionMode,
    /// The character, with --mode pov
    #[arg(long, value_name = "CHAR_ID")]
    pov: Option<String>,
    #[command(flatten)]
    cuts: Cuts,
}

impl Cuts {
    fn key(&self, mode: ProjectionMode, pov: Option<&String>) -> ProjectionKey {
        ProjectionKey {
            pov_char_id: pov.cloned(),
            as_of_story: self.story,
            as_of_page: self.page,
            include_tentative: self.include_tentative,
            include_undated_reveals: self.include_undated,
            max_content_rating: self.max_content_rating,
            ..ProjectionKey::new(mode)
        }
    }
}

impl View {
    fn key(&self) -> ProjectionKey {
        self.cuts.key(self.mode, self.pov.as_ref())
    }
}

#[derive(Args)]
struct Against {
    /// Compare with this git commit (default: HEAD)
    #[arg(long, value_name = "REF", conflicts_with = "no_base")]
    base: Option<String>,
    /// Do not compare with git
    #[arg(long)]
    no_base: bool,
    /// Whose edits these are; only the author may open secrets or change what the author stated (default: agent)
    #[arg(long = "as", value_name = "WHO", value_parser = ["agent", "author"])]
    who: Option<String>,
}

impl Against {
    fn options(&self) -> Options<'_> {
        let author = |who: &str| who == "author";
        Options {
            base: match &self.base {
                Some(reference) => Base::Named(reference),
                None if self.no_base => Base::None,
                None => Base::Default,
            },
            author: match &self.who {
                Some(who) => author(who),
                None => std::env::var("IKB_TRUST_MODE").is_ok_and(|who| author(&who)),
            },
            ..Default::default()
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Check the project for contradictions
    Check {
        /// Also list what changed in this chapter since its notes were stamped, and quotes it no longer holds
        #[arg(value_name = "CHAPTER.md")]
        chapter: Option<PathBuf>,
        #[command(flatten)]
        against: Against,
        /// Also list the warnings that an @allow suppresses
        #[arg(long)]
        include_suppressed: bool,
        /// Rules to check by, in place of the project's own
        #[arg(long, value_parser = one_of::<Pack>(PACKS))]
        pack: Option<Pack>,
        /// md is a brief to read or to paste into a prompt; json is the same as --json
        #[arg(long, default_value = "text", value_parser = FORMATS)]
        format: String,
    },
    /// List warnings, and the @allow line that suppresses each
    Warnings {
        /// List the warnings that an @allow suppresses
        #[arg(long)]
        suppressed: bool,
        #[command(flatten)]
        against: Against,
    },
    /// Record that a chapter's notes were reviewed against it
    Stamp {
        #[arg(value_name = "CHAPTER.md")]
        chapter: PathBuf,
        /// The page the chapter ends on (kept from the last stamp)
        #[arg(long, value_name = "N", allow_negative_numbers = true)]
        page: Option<i64>,
        /// You read the changed paragraphs, and no record needs to change
        #[arg(long)]
        unchanged: bool,
    },
    /// Put record lines in .ikb and .md files in canonical form
    Fmt {
        /// Files or folders (default: the whole project)
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Change nothing; exit 2 if a file would change
        #[arg(long)]
        check: bool,
    },
    /// Records on a passage (FILE.md or FILE.md:LINE) and those one step away
    Passage {
        /// Markdown file or FILE.md:LINE
        #[arg(value_name = "FILE.md[:LINE]")]
        target: String,
        /// Most records in total, at most 15
        #[arg(long, default_value_t = MAX_LIMIT)]
        limit: usize,
        /// compact drops spans and bookkeeping; names_only keeps one short line per record
        #[arg(long, default_value = "compact", value_parser = one_of::<Detail>(DETAILS))]
        detail: Detail,
    },
    /// Print a Markdown file without its comments, for blind readers and publishing
    Prose {
        #[arg(value_name = "FILE.md")]
        file: PathBuf,
    },
    /// What one character may know, or with a scene what is nearest to it
    Pov {
        #[arg(value_name = "CHAR_ID")]
        char_id: String,
        /// The scene's place (default with --chars: where the character is)
        #[arg(long, value_name = "PLACE_ID")]
        place: Option<String>,
        /// Others in the scene
        #[arg(long, value_name = "C1,C2", value_delimiter = ',')]
        chars: Vec<String>,
        #[command(flatten)]
        cuts: Cuts,
        /// Most records of a scene, at most 15
        #[arg(long, default_value_t = MAX_LIMIT)]
        limit: usize,
        /// compact drops spans and bookkeeping; names_only keeps one short line per record
        #[arg(long, default_value = "full", value_parser = one_of::<Detail>(DETAILS))]
        detail: Detail,
        /// md is a brief to read or to paste into a prompt; json is the same as --json
        #[arg(long, default_value = "text", value_parser = FORMATS)]
        format: String,
    },
    /// Search nodes by words
    Find {
        query: String,
        /// Only this kind of node (repeatable)
        #[arg(long, value_delimiter = ',', value_parser = PossibleValuesParser::new(NODE_KINDS))]
        kind: Vec<String>,
        #[command(flatten)]
        view: View,
        /// Most matches, at most 15
        #[arg(long, default_value_t = MAX_LIMIT)]
        limit: usize,
        /// Skip the first N matches
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// One record with its quotes, and the quotes that planted it
    Recall {
        /// Any record; the author's view finds shelved and rejected ones too
        record_id: String,
        #[command(flatten)]
        view: View,
        /// With --mode reader: quote the events, reveals and signals dated by --page
        #[arg(long)]
        include_quotes: bool,
        /// compact drops spans and bookkeeping; names_only keeps one short line per record
        #[arg(long, default_value = "full", value_parser = one_of::<Detail>(DETAILS))]
        detail: Detail,
    },
    /// Answer one question about the story with a few records
    Slice {
        #[arg(value_name = "SLICE_NAME", value_parser = one_of::<Slice>(slice_names()))]
        slice: Slice,
        /// The record to start from, for the slices that need one
        target: Option<String>,
        #[command(flatten)]
        view: View,
        /// Most records, at most 15
        #[arg(long, default_value_t = MAX_LIMIT)]
        limit: usize,
        /// How far sightlines and the traces reach, at most 4
        #[arg(long, value_name = "N")]
        max_hops: Option<usize>,
        /// relations: only this relation
        #[arg(long)]
        kind: Option<String>,
        /// open_setups: which threads to list (default: promised)
        #[arg(long, value_parser = one_of::<Tier>(["promised", "ambient", "dropped", "all"]))]
        commitment: Option<Tier>,
        /// needs_plant: only what must be planted by this page
        #[arg(long, value_name = "N", allow_negative_numbers = true)]
        before_page: Option<i64>,
        /// compact drops spans and bookkeeping; names_only keeps one short line per record
        #[arg(long, default_value = "full", value_parser = one_of::<Detail>(DETAILS))]
        detail: Detail,
    },
    /// Check that every recorded quote is still in the prose
    VerifySpans {
        /// Check only this document (repeatable)
        #[arg(long, value_name = "DOC_ID")]
        doc: Vec<String>,
        /// Also list the paragraphs that no record quotes
        #[arg(long)]
        report_untracked: bool,
    },
    /// Draw the story as a Mermaid diagram
    Mermaid {
        /// Draw only what is near this node
        #[arg(long, value_name = "ID")]
        center: Option<String>,
        /// How near
        #[arg(long, value_name = "N", default_value_t = 2)]
        hops: usize,
        /// Most nodes to draw
        #[arg(long, value_name = "N", default_value_t = 35)]
        limit: usize,
        #[arg(long = "view", default_value = "cluster", value_parser = one_of::<MermaidView>(["cluster", "causal", "dynamics"]))]
        diagram: MermaidView,
        #[arg(long, default_value = "LR", value_parser = one_of::<Direction>(["LR", "TD"]))]
        direction: Direction,
        #[command(flatten)]
        view: View,
    },
    /// Write every record as a page to read, with links to the passages. It holds every secret
    Render {
        /// The page to write (default: print it)
        #[arg(long, value_name = "FILE.md")]
        out: Option<PathBuf>,
    },
    /// Start an MCP server on stdio
    Mcp(McpArgs),
    /// The bundled guide for agents
    #[command(arg_required_else_help = false)]
    Skill {
        #[command(subcommand)]
        command: SkillCmd,
    },
}

#[derive(Args)]
struct McpArgs {
    /// read serves the author; pov-read serves one view, which its callers can neither see nor change
    #[arg(long, default_value = "read", value_parser = ["read", "pov-read"])]
    profile: String,
    /// pov-read: whose view
    #[arg(long, value_name = "MODE", value_parser = one_of::<ProjectionMode>(["pov", "reader"]))]
    lock_mode: Option<ProjectionMode>,
    /// The character, with --lock-mode pov
    #[arg(long, value_name = "CHAR_ID")]
    lock_pov: Option<String>,
    /// Last story time the character has lived through (fabula), with --lock-mode pov
    #[arg(long, value_name = "N", allow_negative_numbers = true)]
    lock_story: Option<i64>,
    /// Last page the view may know of (syuzhet)
    #[arg(long, value_name = "N", allow_negative_numbers = true)]
    lock_page: Option<i64>,
    /// With --lock-mode reader: quote dated records
    #[arg(long)]
    include_quotes: bool,
    /// Redact the prose of records rated above this
    #[arg(long, value_name = "RATING", value_parser = one_of::<ContentRating>(RATINGS))]
    max_content_rating: Option<ContentRating>,
}

impl McpArgs {
    /// The one view to serve, or `None` for the author's tools.
    fn lock(&self) -> Result<Option<ProjectionKey>> {
        use ProjectionMode::*;
        let locked = self.lock_mode.is_some()
            || self.lock_pov.is_some()
            || self.lock_story.is_some()
            || self.lock_page.is_some()
            || self.include_quotes
            || self.max_content_rating.is_some();
        if self.profile == "read" {
            return match locked {
                false => Ok(None),
                true => Err(Error::new(
                    "profile read shows everything, so a lock on it would not hold",
                    "Use --profile pov-read with locks, or leave the lock options out",
                )),
            };
        }
        let (problem, advice) = match self.lock_mode {
            Some(Pov) if self.lock_pov.is_none() || self.include_quotes => (
                "a pov lock needs a character and never quotes",
                "Add --lock-pov CHAR_ID, without --include-quotes",
            ),
            Some(Reader) if self.lock_page.is_none() || self.lock_pov.is_some() => (
                "a reader lock needs a page and no character",
                "Add --lock-page N, without --lock-pov",
            ),
            Some(Reader) if self.lock_story.is_some() => (
                "a reader follows the pages, not story time",
                "Leave out --lock-story, or use --lock-mode pov",
            ),
            Some(mode) => {
                return Ok(Some(ProjectionKey {
                    pov_char_id: self.lock_pov.clone(),
                    as_of_story: self.lock_story,
                    as_of_page: self.lock_page,
                    include_quotes: self.include_quotes,
                    max_content_rating: self.max_content_rating,
                    ..ProjectionKey::new(mode)
                }))
            }
            None => (
                "profile pov-read needs a lock mode",
                "Add --lock-mode pov --lock-pov CHAR_ID, or --lock-mode reader --lock-page N",
            ),
        };
        Err(Error::new(problem, advice))
    }
}

#[derive(Subcommand)]
enum SkillCmd {
    /// Print one page of the guide, or one section of schema/errors
    Show {
        #[arg(default_value = "main", value_parser = ["main", "errors", "schema"])]
        page: String,
        /// Optional filter: for schema, a kind or section (e.g. Event, relations); for errors, a rule ID or code (e.g. R6_EPISTEMIC_LEAK, epistemic-leak-secret)
        #[arg(value_name = "FILTER")]
        filter: Option<String>,
    },
}

/// What a command answers. One that found problems is not `ok` and exits with 2.
struct Answer {
    ok: bool,
    json: Value,
    text: String,
}

fn answer(json: Value, text: impl Into<String>) -> Result<Answer> {
    let ok = json["ok"] != false;
    let text = text.into();
    Ok(Answer { ok, json, text })
}

/// Text that a payload already holds.
fn held(payload: Value, name: &str) -> Result<Answer> {
    let text = payload[name].as_str().unwrap_or_default().to_string();
    answer(payload, text)
}

fn strings(list: &Value) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

fn run_command(cli: &Cli) -> Result<Answer> {
    let common = &cli.common;
    let root = || find_root(common.root.as_deref());
    let open = || Project::open(&root()?);
    let reader = || open()?.readable();
    match &cli.command {
        Cmd::Check {
            chapter,
            against,
            include_suppressed,
            pack,
            format,
        } => {
            let project = open()?;
            let options = Options {
                chapter: chapter.as_deref(),
                pack: *pack,
                ..against.options()
            };
            let mut checked = check(&project, &options)?;
            let json = checked.json(&project, *include_suppressed);
            let text = if format == "md" {
                if !include_suppressed {
                    checked.report.suppressed.clear();
                }
                render_check_markdown(&checked.report)
            } else {
                checked.text(*include_suppressed)
            };
            answer(json, text)
        }
        Cmd::Warnings {
            suppressed,
            against,
        } => {
            let (json, text) = warnings(&open()?, &against.options(), *suppressed)?;
            answer(json, text)
        }
        Cmd::Stamp {
            chapter,
            page,
            unchanged,
        } => {
            let result = drift::stamp(&root()?, chapter, *page, *unchanged)?;
            let mut lines = change_lines(&result);
            let since = match result["first"] == true {
                true => "first stamp".into(),
                false => format!("{} change(s) since the last stamp", lines.len()),
            };
            let doc = result["doc_id"].as_str().unwrap_or_default();
            lines.push(format!(
                "Stamped {} paragraph(s) in {doc} ({since})",
                result["paragraphs"]
            ));
            answer(result, lines.join("\n"))
        }
        Cmd::Fmt { paths, check } => {
            let result = text::format(paths, common.root.as_deref(), *check)?;
            let changed = strings(&result["changed"]);
            let verb = if *check { "Would format" } else { "Formatted" };
            let mut lines: Vec<_> = changed
                .iter()
                .map(|name| format!("{verb} {name}"))
                .collect();
            let rest = result["files"].as_u64().unwrap_or_default() - changed.len() as u64;
            lines.push(format!("{rest} file(s) already formatted"));
            answer(result, lines.join("\n"))
        }
        Cmd::Passage {
            target,
            limit,
            detail,
        } => {
            let result = reads::passage(&reader()?, target, *detail, *limit)?;
            let text = passaged(&result);
            answer(result, text)
        }
        Cmd::Prose { file } => {
            let result = text::prose(file, common.root.as_deref())?;
            let text = result["markdown"]
                .as_str()
                .unwrap_or_default()
                .trim_end_matches('\n')
                .to_string();
            answer(result, text)
        }
        Cmd::Pov {
            char_id,
            place,
            chars,
            cuts,
            limit,
            detail,
            format,
        } => {
            let key = cuts.key(ProjectionMode::Pov, Some(char_id));
            let scene = reads::Scene {
                place: place.as_deref(),
                chars,
                known_only: false,
                limit: *limit,
            };
            held(
                reads::pov(&reader()?, &key, scene, *detail, format == "md")?,
                "rendered",
            )
        }
        Cmd::Find {
            query,
            kind,
            view,
            limit,
            offset,
        } => {
            let kinds = (!kind.is_empty()).then_some(&kind[..]);
            let found = reads::find(&reader()?, &view.key(), query, kinds, *limit, *offset)?;
            let mut lines: Vec<_> = found["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|n| {
                    let [id, kind, label] =
                        ["node_id", "kind", "label"].map(|k| n[k].as_str().unwrap_or_default());
                    format!("{id}\t[{kind}]\t{label}")
                })
                .collect();
            if found["truncated"] == true {
                lines.push(format!("# more matches; pass --offset {}", offset + limit));
            }
            answer(found, lines.join("\n"))
        }
        Cmd::Recall {
            record_id,
            view,
            include_quotes,
            detail,
        } => {
            let project = reader()?;
            let prose = ProseSource::folder_with_cache(&project.root, &project.file_bytes)?;
            let key = ProjectionKey {
                include_quotes: *include_quotes,
                ..view.key()
            };
            let result = reads::recall(&project, &key, record_id, Some(&prose), *detail)?;
            let text = recalled(&result);
            answer(result, text)
        }
        Cmd::Slice {
            slice,
            target,
            view,
            limit,
            max_hops,
            kind,
            commitment,
            before_page,
            detail,
        } => {
            let options = SliceOptions {
                max_hops: *max_hops,
                kind: kind.clone(),
                commitment: *commitment,
                before_page: *before_page,
                detail: *detail,
                limit: Some(*limit),
                ..SliceOptions::for_key(&view.key())
            };
            let result = reads::slice(&reader()?, *slice, target.as_deref(), &options)?;
            let text = sliced(&result);
            answer(result, text)
        }
        Cmd::VerifySpans {
            doc,
            report_untracked,
        } => {
            let project = reader()?;
            let prose = ProseSource::folder_with_cache(&project.root, &project.file_bytes)?;
            let docs = (!doc.is_empty()).then_some(&doc[..]);
            let result = json!(verify(&project, &prose, docs, *report_untracked)?);
            let text = verified(&result);
            answer(result, text)
        }
        Cmd::Mermaid {
            center,
            hops,
            limit,
            diagram,
            direction,
            view,
        } => {
            let options = MermaidOptions {
                view: *diagram,
                center_id: center.clone(),
                hops: *hops,
                max_nodes: *limit,
                direction: *direction,
                ..Default::default()
            };
            held(reads::mermaid(&reader()?, &view.key(), options)?, "mermaid")
        }
        Cmd::Render { out } => {
            let result = text::render(&reader()?, out.as_deref())?;
            match out {
                Some(out) => answer(
                    result,
                    format!("Wrote {}. It holds every secret", out.display()),
                ),
                None => held(result, "markdown"),
            }
        }
        Cmd::Skill {
            command: SkillCmd::Show { page, filter },
        } => {
            let content = match (page.as_str(), filter.as_deref()) {
                ("errors", None) => ERRORS_MD.replace("\r\n", "\n").trim_end().to_string(),
                ("errors", Some(query)) => lookup_error(query).ok_or_else(|| {
                    Error::new(
                        format!("Unknown error rule or code: {query}"),
                        "Use one of the valid rule IDs (or any diagnostic code from ikb check)",
                    )
                    .options(error_rules())
                })?,
                ("schema", None) => SCHEMA_MD.replace("\r\n", "\n").trim_end().to_string(),
                ("schema", Some(query)) => lookup_schema(query).ok_or_else(|| {
                    Error::new(
                        format!("Unknown schema topic: {query}"),
                        "Use one of the valid options",
                    )
                    .options(SCHEMA_TOPICS.iter().copied())
                })?,
                (_, None) => include_str!("../skills/SKILL.md")
                    .replace("\r\n", "\n")
                    .trim_end()
                    .to_string(),
                (other, Some(query)) => {
                    return Err(Error::new(
                        format!("{other} does not take a filter ({query})"),
                        "Use 'ikb skill show schema <KIND>' or 'ikb skill show errors <RULE_OR_CODE>'",
                    ));
                }
            };
            held(json!({"ok": true, "content": content}), "content")
        }
        Cmd::Mcp(args) => {
            let lock = args.lock()?;
            mcp::serve(root()?, lock)?;
            answer(Value::Null, "")
        }
    }
}

/// The changed paragraphs that a payload lists.
fn change_lines(payload: &Value) -> Vec<String> {
    let changes: Vec<ParagraphChange> =
        serde_json::from_value(payload["changes"].clone()).unwrap_or_default();
    ChapterCheck {
        doc_id: payload["doc_id"].as_str().unwrap_or_default().into(),
        status: String::new(),
        paragraphs: 0,
        changes,
        unanchored: vec![],
    }
    .lines()
}

fn recalled(result: &Value) -> String {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let quotes = |spans: &Value, indent: &str| -> Vec<String> {
        let line = |s: &Value| {
            let mut line = format!("{indent}{}", text(&s["doc_id"]));
            if let Some(block) = s["block_id"].as_str() {
                line += &format!(":{block}");
            }
            let at = s["live"]["found_at"].get(0).unwrap_or(s);
            if let (Some(start), Some(end)) = (at["start"].as_i64(), at["end"].as_i64()) {
                line += &format!(":{start}-{end}");
            } else if let Some(ln) = s["line"].as_u64() {
                line += &format!(":{ln}");
            }
            if let Some(status) = s["live"]["status"].as_str() {
                line += &format!(" [{status}]");
            }
            if let Some(quote) = s["quote"].as_str() {
                line += &format!(" “{quote}”");
            }
            line
        };
        spans.as_array().into_iter().flatten().map(line).collect()
    };
    let mut lines = vec![text(&result["rendered"])];
    lines.extend(quotes(&result["spans"], ""));
    for plant in result["plants"].as_array().into_iter().flatten() {
        let page = plant["page"]
            .as_i64()
            .map_or("no page".into(), |page| format!("page {page}"));
        let via = strings(&plant["via"]).join(", ");
        lines.push(format!(
            "planted by {} ({page}, via {via}): {}",
            text(&plant["id"]),
            text(&plant["label"])
        ));
        lines.extend(quotes(&plant["spans"], "  "));
    }
    lines.join("\n")
}

fn passaged(result: &Value) -> String {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let format_loc = |v: &Value| -> Option<String> {
        let file = v["file"].as_str()?;
        let line = v["line"].as_u64()?;
        Some(format!("{file}:{line}"))
    };
    let file = text(&result["file"]);
    let mut header = match result["line"].as_u64() {
        Some(line) => format!("{file}:{line}"),
        None => file,
    };
    if let Some(para) = result["paragraph"].as_str() {
        header += &format!(" ({para})");
    }
    if let Some(preview) = result["preview"].as_str() {
        header += &format!(": {preview}");
    }
    let mut lines = vec![header];
    let records = result["records"].as_array().cloned().unwrap_or_default();
    if records.is_empty() {
        lines.push("No records on this passage.".into());
    } else {
        lines.push("On this passage:".into());
        for r in &records {
            let rendered = text(&r["rendered"]);
            let loc = if result["line"].is_null() {
                format_loc(&r["at"])
                    .or_else(|| format_loc(&r["defined_at"]))
                    .map(|l| format!(" — {l}"))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            lines.push(format!("  {rendered}{loc}"));
        }
    }
    let connected = result["connected"].as_array().cloned().unwrap_or_default();
    if !connected.is_empty() {
        lines.push("One step away:".into());
        for c in &connected {
            let rendered = text(&c["rendered"]);
            let via = strings(&c["via"]).join("; ");
            let at = format_loc(&c["at"])
                .map(|l| format!(" — {l}"))
                .unwrap_or_default();
            lines.push(format!("  {rendered} — {via}{at}"));
        }
    }
    if result["truncated"] == true {
        let omitted = result["omitted"].as_u64().unwrap_or_default();
        lines.push(format!("# more than --limit; {omitted} record(s) omitted"));
    }
    lines.join("\n")
}

/// The records of a slice, then what it worked out about them as `#` comment lines.
fn sliced(result: &Value) -> String {
    let mut lines = vec![result["dsl"].as_str().unwrap_or_default().to_string()];
    let shown = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_string);
    let object = |v: &Value| v.as_object().cloned().unwrap_or_default();
    for (id, note) in object(&result["notes"]) {
        let notes: Vec<_> = object(&note)
            .iter()
            .map(|(k, v)| format!("{k}={}", shown(v)))
            .collect();
        lines.push(format!("# {id}: {}", notes.join(", ")));
    }
    let totals: Vec<_> = object(&result["totals"])
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    if !totals.is_empty() {
        lines.push(format!("# {}", totals.join(", ")));
    }
    if result["truncated"] == true {
        lines.push("# more than --limit; this list is cut short".into());
    }
    lines.retain(|line| !line.is_empty());
    lines.join("\n")
}

fn verified(result: &Value) -> String {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let counts = result["counts"].as_object().into_iter().flatten();
    let counts: Vec<_> = counts.map(|(status, n)| format!("{n} {status}")).collect();
    let mut lines = vec![counts.join(", ")];
    for f in result["findings"].as_array().into_iter().flatten() {
        let [status, reason, id, doc] =
            ["status", "reason", "record_id", "doc_id"].map(|k| text(&f[k]));
        lines.push(format!("{status} ({reason}): {id} in {doc}"));
        lines.extend(f["diff"].as_str().map(str::to_string));
        let rests = strings(&f["affected_dependents"]);
        if !rests.is_empty() {
            let more = if f["dependents_truncated"] == true {
                ", …"
            } else {
                ""
            };
            lines.push(format!("  dependents: {}{more}", rests.join(", ")));
        }
    }
    for u in result["untracked"].as_array().into_iter().flatten() {
        let [doc, preview] = ["doc_id", "preview"].map(|k| text(&u[k]));
        lines.push(format!(
            "untracked: {doc}:{}:{}\t{preview}",
            u["start"], u["end"]
        ));
    }
    lines.join("\n")
}

/// A command line that does not parse, as any other failure. `None` for help and the version, which clap prints.
fn usage(e: clap::Error, argv: &[OsString]) -> Option<Error> {
    if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        let _ = e.print();
        return None;
    }
    let mut command = Cli::command();
    let mut name = command.get_name().to_string();
    for arg in &argv[1..] {
        if let Some(found) = command.find_subcommand(arg).cloned() {
            name += &format!(" {}", found.get_name());
            command = found;
        }
    }
    let rendered = e.render().to_string();
    let problem = rendered.split("\n\n").next().unwrap_or_default();
    let lines = problem
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('['));
    let problem = lines.collect::<Vec<_>>().join(" ");
    let problem = problem.trim_start_matches("error: ");
    let error = Error::new(problem, format!("See '{name} --help'"));
    let valid = match e.get(ContextKind::ValidValue) {
        Some(clap::error::ContextValue::Strings(valid)) => valid.clone(),
        _ if matches!(
            e.kind(),
            ErrorKind::InvalidSubcommand | ErrorKind::MissingSubcommand
        ) =>
        {
            command
                .get_subcommands()
                .map(|c| c.get_name().to_string())
                .collect()
        }
        _ => vec![],
    };
    Some(if valid.is_empty() {
        error
    } else {
        error.options(valid)
    })
}

/// What to do comes first, then why.
fn failure_text(payload: &Value) -> String {
    let [error, advice] = ["error", "advice"].map(|k| payload[k].as_str().unwrap_or_default());
    let mut lines = vec![format!("error: {advice}")];
    if error != advice {
        lines.push(format!("  {error}"));
    }
    let options = strings(&payload["valid_options"]);
    if !options.is_empty() {
        lines.push(format!("  valid options: {}", options.join(", ")));
    }
    lines.extend(change_lines(payload).iter().map(|line| format!("  {line}")));
    let rows: Vec<CheckRow> =
        serde_json::from_value(payload["diagnostics"].clone()).unwrap_or_default();
    lines.extend(rows.iter().map(CheckRow::to_string));
    lines.join("\n")
}

pub fn run(argv: Vec<OsString>) -> ExitCode {
    // Read apart from the rest: a command line that does not parse still says how it wants its errors.
    let mut as_json = argv
        .iter()
        .any(|arg| arg == "--json" || arg == "--format=json")
        || argv
            .windows(2)
            .any(|two| two[0] == "--format" && two[1] == "json");
    let result = match Cli::try_parse_from(&argv) {
        Ok(cli) => {
            as_json &= !matches!(cli.command, Cmd::Mcp(_));
            run_command(&cli)
        }
        Err(e) => match usage(e, &argv) {
            Some(error) => Err(error),
            None => return ExitCode::SUCCESS,
        },
    };
    let (code, json, text) = match &result {
        Ok(a) => (if a.ok { 0 } else { 2 }, &a.json, a.text.clone()),
        Err(e) => (e.code, &e.payload, failure_text(&e.payload)),
    };
    // Whoever reads the output may have stopped, as `head` does.
    let _ = match (as_json, &result) {
        (true, _) => writeln!(std::io::stdout(), "{json:#}"),
        (false, Err(_)) => writeln!(std::io::stderr(), "{text}"),
        (false, Ok(_)) if text.is_empty() => Ok(()),
        (false, Ok(_)) => writeln!(std::io::stdout(), "{text}"),
    };
    ExitCode::from(code)
}
