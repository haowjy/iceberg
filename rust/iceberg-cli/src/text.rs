//! Writing whole files: canonical `.ikb` files, and the page an author reads.
use crate::error::{at, Error, Result};
use crate::files::{write_all, Edit};
use crate::project::{canonical, entries, extension, find_root, is_symlink, parse_files, Project};
use crate::spans::ProseSource;
use iceberg_core::schema::Record;
use iceberg_core::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The `.ikb` files under a folder, without hidden ones and without following links.
fn ikb_files(folder: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
    for entry in entries(folder)? {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = at(&path, entry.file_type())?;
        if name.starts_with('.') {
            continue;
        } else if kind.is_dir() {
            ikb_files(&path, found)?;
        } else if kind.is_file() && extension(&name) == "ikb" {
            found.push(path);
        }
    }
    Ok(())
}

/// Rewrite the record lines of `.ikb` files in canonical form. What each record says is kept exactly.
///
/// No default is filled in, since an `@allow` holds for a record as written. Comments, blank lines, directives and
/// the order of lines stay. A line that cannot be read stops it before any file is written.
pub fn format(paths: &[PathBuf], root: Option<&Path>, check: bool) -> Result<Value> {
    let mut found = Vec::new();
    if paths.is_empty() {
        let project = Project::open(&find_root(root)?)?;
        let ikb = project.files.iter().filter(|doc| extension(doc) == "ikb");
        found.extend(ikb.map(|doc| (doc.clone(), project.root.join(doc))));
    }
    for path in paths {
        let mut inside = vec![path.clone()];
        if path.is_dir() && !is_symlink(path) {
            inside.clear();
            ikb_files(path, &mut inside)?;
        }
        found.extend(inside.into_iter().map(|p| (p.display().to_string(), p)));
    }
    let bad = |(name, path): &&(String, PathBuf)| {
        extension(name) != "ikb" || is_symlink(path) || !path.is_file()
    };
    let bad: Vec<_> = found
        .iter()
        .filter(bad)
        .map(|(name, _)| name.as_str())
        .collect();
    if !bad.is_empty() {
        return Err(Error::new(
            format!("Not an .ikb file: {}", bad.join(", ")),
            "Name .ikb files, or folders of them",
        ));
    }
    // One entry per file, whatever names it was given by.
    let mut files = BTreeMap::new();
    for (name, path) in found {
        files.entry(at(&path, canonical(&path))?).or_insert(name);
    }
    let count = files.len();
    let mut edits = Vec::new();
    let mut changed = Vec::new();
    for (path, name) in files {
        let old = at(&path, std::fs::read(&path))?;
        let new = canonical_text(&name, &old)?.into_bytes();
        if new != old {
            changed.push(name);
            edits.push(Edit {
                path,
                old: Some(old),
                new,
            });
        }
    }
    if !check {
        write_all(&edits)?;
    }
    Ok(
        json!({"ok": !(check && !changed.is_empty()), "files": count, "changed": changed, "check": check}),
    )
}

fn canonical_text(name: &str, old: &[u8]) -> Result<String> {
    let parse = |raw: &[u8]| parse_files(&[(format!("{name}.ikb"), raw.to_vec())]);
    let (parsed, mut unread) = parse(old);
    unread.extend(parsed.errors.iter().cloned());
    if !unread.is_empty() {
        for e in &mut unread {
            e.file = name.into();
        }
        return Err(Error::unread(&unread));
    }
    let text = String::from_utf8_lossy(old);
    let mut lines: Vec<_> = text
        .split('\n')
        .map(|line| line.trim().to_string())
        .collect();
    for (map, records) in parsed.maps.maps() {
        for (id, json) in records {
            let fields = serde_json::from_str(json).expect("the parser wrote it");
            lines[parsed.locations[id].line - 1] = render_fields(map, fields);
        }
    }
    let mut new = lines.join("\n").trim_end_matches('\n').to_string();
    if !new.is_empty() {
        new.push('\n');
    }
    let (back, _) = parse(new.as_bytes());
    let same = back.errors.is_empty()
        && back.maps == parsed.maps
        && back.allows == parsed.allows
        && back.stamps == parsed.stamps;
    same.then_some(new).ok_or_else(|| {
        Error::new(
            format!("Formatting would change the contents of {name}"),
            "Leave this file unformatted",
        )
    })
}

/// How a page in one folder names another folder: `../`, `../story/` or nothing.
fn link_prefix(from: &Path, to: &Path) -> String {
    let shared = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let up = from.iter().skip(shared).map(|_| "..".into());
    let down = to.iter().skip(shared).map(|p| p.to_string_lossy());
    let parts: Vec<_> = up.chain(down).collect();
    parts.iter().map(|part| format!("{part}/")).collect()
}

fn page_footer(body: &[u8]) -> String {
    format!("<!-- ikb render: {:x} -->\n", Sha256::digest(body))
}

fn generated_page(bytes: &[u8]) -> bool {
    let Some(start) = bytes.iter().rposition(|&b| b == b'<') else {
        return false;
    };
    let (body, footer) = bytes.split_at(start);
    footer == page_footer(body).as_bytes()
}

/// The whole project as a page, which `out` names the file of.
pub fn render(project: &Project, out: Option<&Path>) -> Result<Value> {
    let mut texts = Strings::new();
    let prose = ProseSource::folder(&project.root)?;
    for (map, records) in project.maps.maps() {
        let records = records
            .iter()
            .filter_map(|(id, json)| Record::parse(map, id, json).ok());
        for span in records.flat_map(|r| r.spans) {
            if let Ok(text) = prose.load(&span.doc_id) {
                texts.insert(span.doc_id, text.to_string());
            }
        }
    }
    let Some(out) = out else {
        return Ok(
            json!({"ok": true, "markdown": render_project_markdown(&project.maps, &texts, "")?}),
        );
    };
    let folder = match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let folder = at(folder, canonical(folder))?;
    let prefix = link_prefix(&folder, &project.root);
    let page = render_project_markdown(&project.maps, &texts, &prefix)?;
    let old = match std::fs::read(out) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        read => Some(at(out, read)?),
    };
    // The page is written over again, a manuscript never.
    if old.as_ref().is_some_and(|old| !generated_page(old)) {
        return Err(Error::new(
            format!("{} is not an unedited 'ikb render' page", out.display()),
            "Name a new file in --out",
        ));
    }
    let mut new = (page.trim_end().to_string() + "\n").into_bytes();
    new.extend_from_slice(page_footer(&new).as_bytes());
    write_all(&[Edit {
        path: out.into(),
        old,
        new,
    }])?;
    Ok(json!({"ok": true, "out": out.to_string_lossy()}))
}
