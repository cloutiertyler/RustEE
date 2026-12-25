//! The project's cargo commands: unpacking the game's archives, checking the database schemas
//! and making the Mac application.

mod db_command;
mod db_generate;
mod mac_app_command;
mod ssa_command;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
usage:
  cargo ssa list ARCHIVE | cargo ssa extract ARCHIVE TARGET
  cargo db check [TABLE...] | cargo db generate [--check]
  cargo db show TABLE [FIRST [COUNT]] | cargo db columns TABLE
  cargo mac-app [TARGET.app] [--program PATH]";

/// The game's file name on this platform (`empire-earth.exe` on Windows).
const GAME_FILE: &str = if cfg!(windows) { "empire-earth.exe" } else { "empire-earth" };

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match command(&arguments) {
        Ok(report) => {
            for line in report {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the command `arguments` name and returns its report.
fn command(arguments: &[String]) -> Result<Vec<String>, String> {
    assert!(arguments.iter().all(|a| !a.contains('\0')), "arguments cannot hold NUL");
    match arguments.first().map(String::as_str) {
        Some("ssa") => ssa_command::run(&arguments[1..]),
        Some("db") => db_command::run(&arguments[1..]),
        Some("mac-app") => mac_app_command::run(&arguments[1..]),
        _ => Err(USAGE.to_owned()),
    }
}

/// Where `cargo build --release --package app` puts the game: the release folder of the target
/// directory cargo uses, `CARGO_TARGET_DIR` when it is set, else the workspace's own `target`.
pub(crate) fn game_executable() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
    let path = PathBuf::from(target).join("release").join(GAME_FILE);
    assert!(path.ends_with(GAME_FILE), "the game's file name last");
    assert!(path.components().count() >= 3, "a target, its release folder and the game");
    path
}
