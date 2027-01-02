//! A project in a temporary folder, and the compiled program run on it.
#![allow(dead_code)] // each test file uses a part of it
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Output, Stdio};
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

/// An `ikb mcp` child process driven over its real stdin/stdout pipes.
pub struct McpServer {
    child: Child,
    out: BufReader<ChildStdout>,
    id: i64,
}

impl McpServer {
    pub fn start(dir: &Dir, args: &[&str]) -> Self {
        let mut command = dir.command(&["mcp"]);
        let mut child = command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Self { child, out, id: 0 }
    }

    pub fn locked(dir: &Dir, lock: &[&str]) -> Self {
        Self::start(dir, &[&["--profile", "pov-read"], lock].concat())
    }

    pub fn send(&mut self, line: &str) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
    }

    pub fn read(&mut self) -> Value {
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let message = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        self.send(&message.to_string());
        let answer = self.read();
        assert_eq!(
            (&answer["jsonrpc"], &answer["id"]),
            (&json!("2.0"), &json!(self.id))
        );
        answer
    }

    pub fn tools(&mut self) -> Vec<Value> {
        self.ask("tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// What a tool answered, whether or not it is a refusal.
    pub fn call(&mut self, name: &str, args: Value) -> Value {
        let answer = self.ask("tools/call", json!({"name": name, "arguments": args}));
        match answer["result"]["content"][0]["text"].as_str() {
            Some(text) => serde_json::from_str(text).unwrap(),
            None => answer["error"].clone(),
        }
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}
