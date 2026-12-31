#![doc = include_str!("../README.md")]
mod check;
mod cli;
mod drift;
mod error;
mod files;
mod loro_store;
mod mcp;
mod project;
mod reads;
mod spans;
mod text;

/// Run the command line of this process, for both names the program goes by.
pub fn main() -> std::process::ExitCode {
    cli::run(std::env::args_os().collect())
}
