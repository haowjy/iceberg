//! Reading `.loro` stores, which the Python library writes.
use crate::error::Result;
use iceberg_core::{Pack, RawKbMaps};
use std::path::Path;

/// One branch of a store.
#[derive(Debug)]
pub struct Store {
    pub maps: RawKbMaps,
    pub pack: Pack,
    pub frontier: String,
    pub branches: Vec<String>,
}

#[cfg(not(feature = "loro"))]
pub fn open(path: &Path, _branch: &str) -> Result<Store> {
    Err(crate::error::Error::new(
        format!("This ikb was built without .loro support, so it cannot read {}", path.display()),
        "Rebuild it with --features loro, or leave out --kb, IKB_PATH and the kb of iceberg.toml to read text files",
    ))
}

#[cfg(feature = "loro")]
pub use native::open;

#[cfg(feature = "loro")]
mod native {
    use super::*;
    use crate::error::{at, Error};
    use crate::project::unknown_branch;
    use iceberg_core::Strings;
    use loro::{LoroDoc, LoroValue};
    use serde_json::Value;
    use std::path::PathBuf;

    const SCHEMA_VERSION: &str = "0.7.0";

    fn refuse(path: &Path, problem: impl std::fmt::Display, advice: &str) -> Error {
        Error::new(format!("{}: {problem}", path.display()), advice)
    }

    /// The entries of one map that are text. The rest, such as an empty parent branch, count for nothing in `meta`.
    fn strings(doc: &LoroDoc, map: &str) -> Strings {
        let LoroValue::Map(entries) = doc.get_map(map).get_deep_value() else {
            unreachable!("a map's value is a map");
        };
        let text = |(key, value): (&String, &LoroValue)| match value {
            LoroValue::String(s) => Some((key.clone(), s.to_string())),
            _ => None,
        };
        entries.iter().filter_map(text).collect()
    }

    struct Branch {
        doc: LoroDoc,
        project: Option<String>,
        pack: Pack,
    }

    fn read(path: &Path) -> Result<Branch> {
        let doc = LoroDoc::new();
        let status = doc.import(&at(path, std::fs::read(path))?).map_err(|e| {
            refuse(
                path,
                format!("not a readable Loro document: {e}"),
                "Restore the file from a backup",
            )
        })?;
        if status.pending.is_some() {
            return Err(refuse(
                path,
                "part of its history is missing",
                "Restore the file from a backup",
            ));
        }
        let meta = strings(&doc, "meta");
        let version = meta.get("schema_version").map_or("unknown", String::as_str);
        if version != SCHEMA_VERSION {
            return Err(refuse(
                path,
                format!("its format is {version}, and this ikb reads only {SCHEMA_VERSION}"),
                "Export the store with the version of meridian-iceberg that wrote it",
            ));
        }
        let pack = meta.get("pack").map(String::as_str).unwrap_or_default();
        let pack = serde_json::from_value(Value::from(pack)).map_err(|_| {
            refuse(
                path,
                format!("unknown pack {pack:?}"),
                "Use a store with pack core or fiction",
            )
        })?;
        Ok(Branch {
            project: meta.get("project_id").cloned(),
            pack,
            doc,
        })
    }

    fn branch_path(store: &Path, branch: &str) -> PathBuf {
        let stem = store.file_stem().unwrap_or_default().to_string_lossy();
        let folder = if stem == "main" {
            "branches".into()
        } else {
            format!("{stem}.branches")
        };
        store.with_file_name(folder).join(format!("{branch}.loro"))
    }

    pub fn open(path: &Path, branch: &str) -> Result<Store> {
        if path.extension().is_none_or(|e| e != "loro") {
            return Err(refuse(
                path,
                "a store file must be named *.loro",
                "Name a .loro file, or a project folder with --root",
            ));
        }
        if !path.is_file() {
            return Err(refuse(
                path,
                "there is no such store",
                "Name an existing .loro file",
            ));
        }
        let mut store = read(path)?;
        let named = strings(&store.doc, "branches");
        let safe = |b: &&String| {
            b.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        };
        let mut branches = vec!["main".to_string()];
        branches.extend(
            named
                .keys()
                .filter(safe)
                .filter(|b| branch_path(path, b).is_file())
                .cloned(),
        );
        if !branches.iter().any(|b| b == branch) {
            return Err(unknown_branch(branch, branches));
        }
        if branch != "main" {
            let path = branch_path(path, branch);
            let found = read(&path)?;
            if found.project != store.project {
                return Err(refuse(
                    &path,
                    "it is a branch of another store",
                    "Restore the file from a backup",
                ));
            }
            store = found;
        }
        let mut maps = RawKbMaps::default();
        for (name, _) in RawKbMaps::default().maps() {
            let records = strings(&store.doc, name);
            // A record that is not text cannot be read, and may be the one that hides another.
            if records.len() != store.doc.get_map(name).len() {
                return Err(refuse(
                    path,
                    format!("{name} holds something other than records"),
                    "Restore the file from a backup",
                ));
            }
            *maps.map_mut(name) = records;
        }
        let mut frontier: Vec<_> = store
            .doc
            .oplog_frontiers()
            .iter()
            .map(|id| (id.peer, id.counter))
            .collect();
        frontier.sort_unstable();
        let frontier: Vec<_> = frontier
            .iter()
            .map(|(peer, counter)| format!("{peer}:{counter}"))
            .collect();
        Ok(Store {
            maps,
            pack: store.pack,
            frontier: frontier.join(","),
            branches,
        })
    }
}
