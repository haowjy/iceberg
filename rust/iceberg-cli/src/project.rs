//! Reading a project folder's text files and what git last committed of them.
use crate::error::{at, Error, Result};
use iceberg_core::schema::Record;
use iceberg_core::{
    parse_dsl_files, parse_markdown, Pack, ParseDiagnostic, ParseResult, SourceLocation,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CONFIG: &str = "iceberg.toml";

/// What `iceberg.toml` says.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub pack: Pack,
    /// Folders, files or globs to leave out.
    pub exclude: Vec<String>,
}

/// Without the `\\?\` that Windows puts in front, which git and people cannot read.
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    let path = path.canonicalize()?;
    let plain = path.to_str().and_then(|p| p.strip_prefix(r"\\?\"));
    Ok(match plain.filter(|p| !p.starts_with("UNC")) {
        Some(plain) => plain.into(),
        None => path,
    })
}

/// A path below the project folder as records write it, with `/` between its parts.
pub fn doc_id(relative: &Path) -> String {
    let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
    parts.join("/")
}

pub fn extension(doc: &str) -> String {
    let name = doc.rsplit('/').next().unwrap_or_default();
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => extension.to_lowercase(),
        _ => String::new(),
    }
}

/// Resolve a root-relative `doc_id` safely inside `root` (rejecting absolute, `..`, hidden, or symlink-escaping paths).
fn resolve_doc(root: &Path, doc: &str) -> Option<PathBuf> {
    if doc.is_empty() || doc.contains('\\') {
        return None;
    }
    let mut path = root.to_path_buf();
    for part in doc.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.starts_with('.') {
            return None;
        }
        path.push(part);
        if is_symlink(&path) {
            return None;
        }
    }
    let root_canon = canonical(root).ok()?;
    let target_canon = canonical(&path).ok()?;
    if !target_canon.starts_with(&root_canon) || !target_canon.is_file() {
        return None;
    }
    Some(target_canon)
}

pub fn is_symlink(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_symlink())
}

fn is_root(folder: &Path) -> bool {
    let config = folder.join(CONFIG);
    config.symlink_metadata().is_ok_and(|m| m.is_file()) || folder.join(".git").exists()
}

fn load_config(root: &Path) -> Result<Config> {
    let path = root.join(CONFIG);
    if is_symlink(&path) {
        return Err(Error::new(
            format!("{} is a link", path.display()),
            "Use a regular project file",
        ));
    }
    if !path.exists() {
        return Ok(Config::default());
    }
    toml::from_str(&at(&path, std::fs::read_to_string(&path))?).map_err(|e| {
        Error::new(
            format!("Cannot read {}: {e}", path.display()).trim_end(),
            format!("Correct {CONFIG}"),
        )
    })
}

/// A folder as `exclude` names it, in one spelling. The project folder itself is empty.
fn plain_folder(folder: &str) -> String {
    let parts = folder.split('/').filter(|p| !p.is_empty() && *p != ".");
    parts.collect::<Vec<_>>().join("/")
}

pub fn in_folder(doc: &str, folders: &[String]) -> bool {
    folders.iter().any(|folder| {
        let folder = plain_folder(folder);
        folder.is_empty()
            || doc
                .strip_prefix(&folder)
                .is_some_and(|d| d.starts_with('/'))
    })
}

/// Shell-style matching, where `*` also crosses `/`.
fn glob(pattern: &[char], text: &[char]) -> bool {
    let Some((&first, rest)) = pattern.split_first() else {
        return text.is_empty();
    };
    if first == '*' {
        return (0..=text.len()).any(|i| glob(rest, &text[i..]));
    }
    let Some((&c, text)) = text.split_first() else {
        return false;
    };
    if first == '[' {
        let negated = rest.first() == Some(&'!');
        let set = &rest[negated as usize..];
        // A `]` that comes first belongs to the set.
        if let Some(end) = set.iter().skip(1).position(|c| *c == ']') {
            let (set, rest) = (&set[..=end], &set[end + 2..]);
            let mut i = 0;
            let mut found = false;
            while i < set.len() {
                if set.get(i + 1) == Some(&'-') && i + 2 < set.len() {
                    found |= (set[i]..=set[i + 2]).contains(&c);
                    i += 3;
                } else {
                    found |= set[i] == c;
                    i += 1;
                }
            }
            return found != negated && glob(rest, text);
        }
    }
    (first == '?' || first == c) && glob(rest, text)
}

impl Config {
    fn excludes(&self, doc: &str) -> bool {
        if self.exclude.is_empty() {
            return false;
        }
        let folders = doc.match_indices('/').map(|(i, _)| &doc[..=i]);
        let names: Vec<Vec<char>> = folders.chain([doc]).map(|n| n.chars().collect()).collect();
        in_folder(doc, &self.exclude)
            || self.exclude.iter().any(|pattern| {
                let pattern: Vec<_> = pattern.chars().collect();
                names.iter().any(|name| glob(&pattern, name))
            })
    }

    /// Whether a file can hold records, on disk and in git alike.
    pub fn is_kb_file(&self, doc: &str) -> bool {
        matches!(extension(doc).as_str(), "ikb" | "md" | "markdown")
            && !doc.split('/').any(|part| part.starts_with('.'))
            && !self.excludes(doc)
    }
}

/// A project of text files, read once.
#[derive(Debug)]
pub struct Project {
    pub root: PathBuf,
    pub config: Config,
    pub files: Vec<String>,
    pub parsed: ParseResult,
}

impl Project {
    pub fn open(root: &Path) -> Result<Self> {
        let config = load_config(root)?;
        let mut found = Vec::new();
        walk(root, "", &config, &mut found)?;
        let parsed = parse_files(&found, |doc| {
            std::fs::read_to_string(resolve_doc(root, doc)?).ok()
        });
        Ok(Self {
            root: root.into(),
            config,
            files: found.into_iter().map(|(doc, _)| doc).collect(),
            parsed,
        })
    }

    /// Refuse a line that cannot be read.
    pub fn readable(self) -> Result<Self> {
        match self.parsed.errors.as_slice() {
            [] => Ok(self),
            errors => Err(Error::unread(errors)),
        }
    }

    /// Whether the file is this project's: not excluded, and not in a folder that is a project of its own.
    pub fn owns(&self, doc: &str) -> bool {
        let mut folders = Path::new(doc).ancestors().skip(1);
        !self.config.excludes(doc)
            && !folders.any(|d| !d.as_os_str().is_empty() && is_root(&self.root.join(d)))
    }
}

/// The root-relative name of a Markdown file given by a path from here or from the project folder.
pub fn find_markdown(project: &Project, target: &Path) -> Result<String> {
    let root = &project.root;
    if is_symlink(target) || is_symlink(&root.join(target)) {
        return Err(Error::new(
            format!("{} is a link", target.display()),
            "Name the file it leads to",
        ));
    }
    let file = |path: &Path| canonical(path).ok().filter(|p| p.is_file());
    let path = file(target).or_else(|| file(&root.join(target)));
    let doc = path
        .as_deref()
        .and_then(|p| p.strip_prefix(root).ok())
        .map(doc_id);
    let doc = doc.ok_or_else(|| {
        Error::new(
            format!(
                "No file {:?} in {}",
                target.display().to_string(),
                root.display()
            ),
            "Name a Markdown file inside the project folder",
        )
    })?;
    if !project.owns(&doc) {
        return Err(Error::new(
            format!("{doc} is outside this project"),
            "Check the project root and exclude list",
        ));
    }
    if !matches!(extension(&doc).as_str(), "md" | "markdown") {
        return Err(Error::new(
            format!("{doc} is not a Markdown file"),
            "Name a Markdown file",
        ));
    }
    Ok(doc)
}

/// The project folder: `root`, or the nearest one up from here with an `iceberg.toml` or `.git`.
pub fn find_root(root: Option<&Path>) -> Result<PathBuf> {
    if let Some(root) = root {
        return match canonical(root) {
            Ok(path) if path.is_dir() => Ok(path),
            _ => Err(Error::new(
                format!("Not a folder: {}", root.display()),
                "Name the project folder in --root",
            )),
        };
    }
    let here = at(Path::new("."), canonical(Path::new(".")))?;
    let found = here.ancestors().find(|d| is_root(d));
    found.map(Path::to_path_buf).ok_or_else(|| {
        Error::new(
            format!("No project folder at or above {}", here.display()),
            format!(
                "Run inside a git repo, add an {CONFIG} at the project root, or pass --root DIR"
            ),
        )
    })
}

/// Entries of a folder in name order.
pub fn entries(folder: &Path) -> Result<Vec<std::fs::DirEntry>> {
    let mut entries: Vec<_> = at(folder, at(folder, std::fs::read_dir(folder))?.collect())?;
    entries.sort_by_key(|e: &std::fs::DirEntry| e.file_name());
    Ok(entries)
}

/// The record files under `inside`, a folder's own before those of the folders in it.
fn walk(
    root: &Path,
    inside: &str,
    config: &Config,
    found: &mut Vec<(String, Vec<u8>)>,
) -> Result<()> {
    let mut folders = Vec::new();
    for entry in entries(&root.join(inside))? {
        let path = entry.path();
        // Links are neither: a record is read where it is written.
        let kind = at(&path, entry.file_type())?;
        let doc = format!("{inside}{}", entry.file_name().to_string_lossy());
        if kind.is_dir() {
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            let folder = format!("{doc}/");
            if !hidden && !config.excludes(&folder) && !is_root(&path) {
                folders.push(folder);
            }
        } else if kind.is_file() && config.is_kb_file(&doc) {
            if entry.file_name().to_str().is_none() {
                return Err(Error::new(
                    format!("Not a UTF-8 file name: {}", path.display()),
                    "Rename the file",
                ));
            }
            found.push((doc, at(&path, std::fs::read(&path))?));
        }
    }
    folders
        .iter()
        .try_for_each(|folder| walk(root, folder, config, found))
}

fn record_invalid(at: SourceLocation, message: String, advice: String) -> ParseDiagnostic {
    ParseDiagnostic {
        file: at.file,
        line: at.line,
        rule_id: "R1_DANGLING_REF".into(),
        code: "record-invalid".into(),
        message,
        advice,
    }
}

/// Parse files as they are on disk, and say which ones are not text.
pub fn parse_files(
    files: &[(String, Vec<u8>)],
    extra: impl Fn(&str) -> Option<String>,
) -> ParseResult {
    let mut texts = Vec::new();
    let mut errors = Vec::new();
    for (doc, raw) in files {
        match std::str::from_utf8(raw) {
            Ok(text) => texts.push((doc.clone(), text.to_string())),
            Err(e) => {
                let before = &raw[..e.valid_up_to()];
                let at = SourceLocation {
                    file: doc.clone(),
                    line: 1 + before.iter().filter(|b| **b == b'\n').count(),
                };
                let advice = format!("Save {doc} as UTF-8");
                errors.push(record_invalid(at, "not UTF-8 text".into(), advice));
            }
        }
    }
    let mut parsed = parse_dsl_files(&texts);
    parsed.errors.extend(errors);
    let mut extra_docs = std::collections::BTreeSet::new();
    let mut bad = Vec::new();
    for (map, records) in parsed.maps.maps() {
        for (id, json) in records {
            match Record::parse(map, id, json) {
                Err(e) => bad.push((map, id.clone(), e)),
                Ok(record) => extra_docs.extend(record.spans.into_iter().map(|s| s.doc_id)),
            }
        }
    }
    for (map, id, problem) in bad {
        parsed.maps.map_mut(map).remove(&id);
        parsed.passages.remove(&id);
        let at = parsed.locations.remove(&id).expect("it was just parsed");
        parsed.errors.push(record_invalid(
            at,
            format!("invalid record {id}: {problem}"),
            format!("Correct {id}; 'ikb skill show schema' lists what each record may hold"),
        ));
    }
    for doc in extra_docs {
        if !matches!(extension(&doc).as_str(), "ikb" | "md" | "markdown")
            && !doc.contains('\\')
            && !doc.split('/').any(|s| s.is_empty() || s.starts_with('.'))
        {
            if let Some(text) = extra(&doc) {
                parsed.documents.insert(doc, parse_markdown(&text));
            }
        }
    }
    parsed
        .errors
        .sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    parsed
}

/// The project's files as git holds them at one commit.
pub struct Revision {
    pub reference: String,
    pub commit: String,
    pub parsed: ParseResult,
}

/// `None` if git is missing or fails.
fn git(root: &Path, args: &[&str], stdin: &[u8]) -> Option<Vec<u8>> {
    let mut git = Command::new("git");
    // A git hook sets these for the repository it runs in, with paths that hold only from its top folder.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_PREFIX",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_SHALLOW_FILE",
        "GIT_GRAFT_FILE",
        "GIT_QUARANTINE_PATH",
    ] {
        git.env_remove(name);
    }
    let mut child = git
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let done = std::thread::scope(|scope| {
        // Apart, since git stops reading while no one takes its output.
        scope.spawn(move || input.write_all(stdin));
        child.wait_with_output()
    });
    done.ok().filter(|d| d.status.success()).map(|d| d.stdout)
}

/// The project at `reference`, read from git's objects without touching the checkout. Without one: `HEAD`, or
/// `None` when there is no commit to read.
pub fn read_revision(project: &Project, reference: Option<&str>) -> Result<Option<Revision>> {
    let name = reference.unwrap_or("HEAD");
    let root = &project.root;
    let fail = |what: &str| {
        Error::new(
            format!("git {what} {name:?} in {}", root.display()),
            "Name an existing commit in --base, or pass --no-base",
        )
    };
    let commit = format!("{name}^{{commit}}");
    let args = [
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &commit,
    ];
    let Some(commit) = git(root, &args, b"") else {
        return match reference {
            Some(_) => Err(fail("has no commit")),
            None => Ok(None),
        };
    };
    let commit = String::from_utf8_lossy(&commit).trim().to_string();
    // It lists the current folder only, with paths relative to it.
    let listing =
        git(root, &["ls-tree", "-r", "-z", &commit], b"").ok_or_else(|| fail("cannot list"))?;
    let mut found = Vec::new();
    let mut others = Vec::new();
    let mut blobs_by_path = BTreeMap::new();
    for entry in String::from_utf8_lossy(&listing).split('\0') {
        let Some((info, doc)) = entry.split_once('\t') else {
            continue;
        };
        let info: Vec<_> = info.split(' ').collect();
        let [mode, "blob", id] = info[..] else {
            continue;
        };
        if mode == "120000" {
            continue;
        }
        // A folder with an `iceberg.toml` of its own is another project, here as on disk.
        if let Some(folder) = doc.strip_suffix(CONFIG).and_then(|d| d.strip_suffix('/')) {
            others.push(folder.to_string());
        }
        blobs_by_path.insert(doc.to_string(), id.to_string());
        if project.config.is_kb_file(doc) {
            found.push((doc.to_string(), id.to_string()));
        }
    }
    found.retain(|(doc, _)| !in_folder(doc, &others));
    let wanted: String = found.iter().map(|(_, id)| format!("{id}\n")).collect();
    let blobs = git(root, &["cat-file", "--batch"], wanted.as_bytes());
    let blobs = blobs.ok_or_else(|| fail("cannot read"))?;
    let mut rest = &blobs[..];
    let mut files = Vec::new();
    for (doc, _) in found {
        // Each is `<id> blob <size>`, a line break, the bytes and a line break.
        let blob = (|| {
            let end = rest.iter().position(|b| *b == b'\n')?;
            let head = std::str::from_utf8(&rest[..end]).ok()?;
            let size: usize = head.rsplit(' ').next()?.parse().ok()?;
            let blob = rest.get(end + 1..end + 1 + size)?;
            rest = rest.get(end + size + 2..)?;
            Some(blob.to_vec())
        })();
        files.push((doc, blob.ok_or_else(|| fail("cannot read"))?));
    }
    Ok(Some(Revision {
        reference: name.into(),
        commit,
        parsed: parse_files(&files, |doc| {
            String::from_utf8(git(
                root,
                &["cat-file", "blob", blobs_by_path.get(doc)?],
                b"",
            )?)
            .ok()
        }),
    }))
}
