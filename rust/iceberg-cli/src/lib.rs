#![doc = include_str!("../README.md")]
mod check;
mod cli;
mod drift;
mod error;
mod files;
mod mcp;
mod project;
mod reads;
mod spans;
mod text;

/// Run the `ikb` command line.
pub fn main() -> std::process::ExitCode {
    cli::run(std::env::args_os().collect())
}
