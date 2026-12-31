//! A project in a temporary folder, and the compiled program run on it.
#![allow(dead_code)] // each test file uses a part of it
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

pub struct Dir(TempDir);

/// How a run ended.
pub struct Ran {
    pub code: i32,
    /// What it printed, errors last.
    pub text: String,
    pub stdout: String,
}

impl Ran {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|e| panic!("{e}: {}", self.text))
    }
    #[track_caller]
    pub fn exits(self, code: i32) -> Self {
        assert_eq!(self.code, code, "{}", self.text);
        self
    }
    #[track_caller]
    pub fn has(self, part: &str) -> Self {
        assert!(self.text.contains(part), "no {part:?} in:\n{}", self.text);
        self
    }
    #[track_caller]
    pub fn lacks(self, part: &str) -> Self {
        assert!(!self.text.contains(part), "{part:?} in:\n{}", self.text);
        self
    }
}

pub fn clean(command: &mut Command) -> &mut Command {
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy().into_owned();
        if text.starts_with("IKB_") || text.starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
}

fn ran(output: Output) -> Ran {
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    let stdout = text(&output.stdout);
    Ran {
        code: output.status.code().unwrap(),
        text: stdout.clone() + &text(&output.stderr),
        stdout,
    }
}

impl Dir {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let dir = Self(TempDir::new().unwrap());
        for (name, text) in files {
            dir.write(name, text);
        }
        dir
    }
    pub fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
    pub fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }
    #[track_caller]
    pub fn edit(&self, name: &str, old: &str, new: &str) {
        let text = self.read(name);
        assert!(text.contains(old), "no {old:?} in {name}");
        self.write(name, &text.replace(old, new));
    }
    pub fn append(&self, name: &str, more: &str) {
        self.write(name, &(self.read(name) + more));
    }
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ikb"));
        clean(command.args(args).current_dir(self.0.path()));
        command
    }
    pub fn ikb(&self, args: &[&str]) -> Ran {
        ran(self.command(args).output().unwrap())
    }
    pub fn git(&self, args: &[&str]) {
        let mut command = Command::new("git");
        let who = [
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@example.org",
            "-c",
            "commit.gpgsign=false",
        ];
        let done = clean(command.args(who).args(args).current_dir(self.0.path()))
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
    }
    pub fn commit(&self) {
        if !self.path(".git").exists() {
            self.git(&["init", "-q"]);
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "-qm", "one"]);
    }
    /// Run a script with `ikb` on its path.
    pub fn bash(&self, script: &str) -> Ran {
        let bin = Path::new(env!("CARGO_BIN_EXE_ikb")).parent().unwrap();
        let path = std::env::var_os("PATH").unwrap();
        let paths = std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&path));
        let mut command = Command::new("bash");
        clean(
            command
                .args(["-euo", "pipefail", "-c", script])
                .current_dir(self.0.path()),
        );
        for name in [
            "GIT_AUTHOR_NAME",
            "GIT_AUTHOR_EMAIL",
            "GIT_COMMITTER_NAME",
            "GIT_COMMITTER_EMAIL",
        ] {
            command.env(name, "ann@example.org");
        }
        ran(command
            .env("PATH", std::env::join_paths(paths).unwrap())
            .output()
            .unwrap())
    }
}

/// Write a `.loro` store that holds the records of some Line-DSL, as the Python library lays one out.
#[cfg(feature = "loro")]
pub fn store(path: &Path, dsl: &str, branches: &[&str]) {
    let parsed = iceberg_core::parse_dsl_files(&[("s.ikb".into(), dsl.into())]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let doc = loro::LoroDoc::new();
    let meta = doc.get_map("meta");
    for (key, value) in [
        ("schema_version", "0.7.0"),
        ("pack", "fiction"),
        ("project_id", "book"),
    ] {
        meta.insert(key, value).unwrap();
    }
    for branch in branches {
        doc.get_map("branches").insert(branch, "{}").unwrap();
    }
    for (map, records) in parsed.maps.maps() {
        for (id, json) in records {
            doc.get_map(map).insert(id, json.as_str()).unwrap();
        }
    }
    doc.commit();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, doc.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
}
