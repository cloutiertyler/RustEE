//! Fingerprints the source this program is built from (`src/fingerprint.rs`), which the LAN
//! screen shows as the build's number, and gives the program's main thread its stack.

#[path = "src/fingerprint.rs"]
#[allow(dead_code, reason = "the program's side of it")]
mod fingerprint;

/// The main thread's stack, in bytes. A Mac gives 8 MB and `.cargo/config.toml` asks as much of
/// Windows for every program here, but making a world took 7.7 MB of it in the release build
/// (2026-12-23). Only the game's program gets this: the tests keep checking that its work fits
/// in 8 MB (`editor::tests`).
const MAIN_STACK_BYTES: u32 = 32 << 20;

/// Asks the linker for [`MAIN_STACK_BYTES`]. On Windows this follows the option of
/// `.cargo/config.toml`, and the last one holds.
fn ask_for_the_stack() {
    let target = |name: &str| std::env::var(name).unwrap_or_default();
    let (system, tools) = (target("CARGO_CFG_TARGET_OS"), target("CARGO_CFG_TARGET_ENV"));
    let option = match (system.as_str(), tools.as_str()) {
        ("macos", _) => format!("-Wl,-stack_size,{MAIN_STACK_BYTES:#x}"),
        ("windows", "msvc") => format!("/STACK:{MAIN_STACK_BYTES}"),
        ("windows", _) => format!("-Wl,--stack,{MAIN_STACK_BYTES}"),
        _ => return,
    };
    println!("cargo::rustc-link-arg-bins={option}");
}

fn main() {
    ask_for_the_stack();
    let app = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo says"));
    let root = app.parent().and_then(std::path::Path::parent).expect("a crate of the workspace");
    for name in fingerprint::CRATES {
        println!("cargo::rerun-if-changed={}", root.join("crates").join(name).display());
    }
    let build = fingerprint::source(root).expect("the source being built reads");
    println!("cargo::rustc-env=EE_BUILD={}", build.text());
}
