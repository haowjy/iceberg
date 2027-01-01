//! Writing several files so that a failure leaves them as they were, and the lock that `stamp` holds.
use crate::error::{at, Error, Result};
use crate::project::is_symlink;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// A file to write, and what it must still hold when it is replaced. `None` if it must not exist.
pub struct Edit {
    pub path: PathBuf,
    pub old: Option<Vec<u8>>,
    pub new: Vec<u8>,
}

/// Files staged beside their targets. Whatever is not moved into place is removed.
#[derive(Default)]
struct Staged(Vec<PathBuf>);

impl Drop for Staged {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Staged {
    fn add(&mut self, target: &Path, data: &[u8]) -> std::io::Result<PathBuf> {
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let name: String = name.chars().take(60).collect();
        let stage = format!(".{name}.{}-{}", std::process::id(), self.0.len());
        let path = target.with_file_name(stage);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        self.0.push(path.clone());
        file.write_all(data)?;
        if let Ok(meta) = target.metadata() {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        Ok(path)
    }
}

fn read(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
    }
}

/// Put the old text back, unless something else has written the file since. Whether it holds its old text again.
fn put_back(edit: &Edit, copy: Option<&PathBuf>) -> std::io::Result<bool> {
    let live = read(&edit.path)?;
    if live.as_ref() == Some(&edit.new) {
        match copy {
            Some(copy) => std::fs::rename(copy, &edit.path)?,
            None => std::fs::remove_file(&edit.path)?,
        }
        return Ok(true);
    }
    Ok(live == edit.old)
}

/// Write every file or none. Each is staged beside its target, then moved into place.
pub fn write_all(edits: &[Edit]) -> Result<()> {
    let mut staged = Staged::default();
    let mut ready = Vec::new();
    for edit in edits {
        if is_symlink(&edit.path) {
            return Err(Error::new(
                format!("{} is a link", edit.path.display()),
                "Name the file it leads to",
            ));
        }
        let new = at(&edit.path, staged.add(&edit.path, &edit.new))?;
        // Staged now, so putting a file back needs no disk space.
        let old = edit.old.as_ref().map(|old| staged.add(&edit.path, old));
        ready.push((edit, new, at(&edit.path, old.transpose())?));
    }
    for (i, (edit, new, _)) in ready.iter().enumerate() {
        let swapped = at(&edit.path, read(&edit.path)).and_then(|live| {
            if live != edit.old {
                return Err(Error::new(
                    format!(
                        "{} was saved by something else meanwhile; nothing was written",
                        edit.path.display()
                    ),
                    "Run the command again",
                ));
            }
            at(&edit.path, std::fs::rename(new, &edit.path))
        });
        let Err(cause) = swapped else { continue };
        let mut kept = Vec::new();
        for (edit, _, copy) in &ready[..i] {
            if !put_back(edit, copy.as_ref()).unwrap_or(false) {
                if let Some(copy) = copy {
                    kept.push(format!(
                        "{} (old text in {})",
                        edit.path.display(),
                        copy.display()
                    ));
                    staged.0.retain(|path| path != copy);
                }
            }
        }
        if kept.is_empty() {
            return Err(cause);
        }
        return Err(Error::new(
            format!(
                "The write failed and could not put back {}: {}",
                kept.join(", "),
                cause.payload["error"]
            ),
            "Move each old text back over its file, then run the command again",
        ));
    }
    Ok(())
}

/// Hold off other writers of a project until the file is dropped.
pub fn lock(root: &Path) -> Result<File> {
    // Windows cannot lock a folder. Elsewhere the folder itself is locked, so nothing is left in it.
    let file = if cfg!(windows) {
        let path = root.join(".iceberg.lock");
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
    } else {
        File::open(root)
    };
    let file = at(root, file)?;
    at(root, file.lock())?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn write_all_refuses_when_file_changed_underneath() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("ch01.md");
        std::fs::write(&path, b"original\n").unwrap();
        let edit = Edit {
            path: path.clone(),
            old: Some(b"original\n".to_vec()),
            new: b"stamped\n".to_vec(),
        };
        // Simulate another writer saving the file before write_all commits.
        std::fs::write(&path, b"concurrent edit\n").unwrap();
        let err = write_all(&[edit]).unwrap_err();
        assert!(err.payload["error"]
            .as_str()
            .unwrap()
            .contains("saved by something else meanwhile"));
        assert_eq!(std::fs::read(&path).unwrap(), b"concurrent edit\n");
    }
}
