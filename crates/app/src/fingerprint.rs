//! The numbers that tell two machines' games apart (`notes/neoee_host.md`): a fingerprint
//! of the
//! source the program was built from, and one of the user's files its rules are read from. The
//! LAN screen shows both for people to compare; nothing is sent.
//!
//! `build.rs` includes this file to fingerprint the source, so the program and its build script
//! count alike. FNV-1a over 64 bits: for telling an old copy from a new one, not against
//! somebody who means to deceive.

use std::path::{Path, PathBuf};

/// The crates a game played over the network depends on: the deterministic simulation and what
/// it reads, the network, the world's making, and the program that puts them together (its LAN
/// room, its game settings and its turn of the world).
#[cfg_attr(not(test), allow(dead_code, reason = "the build script's"))]
pub const CRATES: [&str; 12] = [
    "app",
    "db",
    "game",
    "lan",
    "lockstep",
    "model",
    "random_map",
    "rts_engine",
    "scenario",
    "ssa",
    "tai",
    "world_builder",
];

/// The most files and folders a walk looks at.
const ENTRIES_MAX: usize = 1 << 16;

/// An FNV-1a hash, 64 bits.
#[derive(Clone, Copy, Debug)]
pub struct Fingerprint(u64);

impl Fingerprint {
    pub const NEW: Fingerprint = Fingerprint(0xcbf2_9ce4_8422_2325);

    pub fn add(&mut self, bytes: impl IntoIterator<Item = u8>) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    /// A file: its name, then its bytes, each ended so that neither runs into the next.
    pub fn file(&mut self, name: &str, bytes: impl IntoIterator<Item = u8>) {
        assert!(!name.is_empty(), "a file's name");
        assert!(!name.contains('\\'), "its parts divided the same on every system");
        self.add(name.bytes().chain([0]));
        self.add(bytes);
        self.add([0xff, 0]);
    }

    /// The whole number.
    #[cfg_attr(not(test), allow(dead_code, reason = "the build script has no use for it"))]
    pub fn number(self) -> u64 {
        self.0
    }

    /// Short enough to read aloud: "3F2A-91C0".
    pub fn text(self) -> String {
        let folded = (self.0 >> 32) ^ (self.0 & 0xffff_ffff);
        let text = format!("{:04X}-{:04X}", folded >> 16, folded & 0xffff);
        assert!(folded <= u64::from(u32::MAX), "32 bits");
        assert_eq!(text.len(), 9, "two fours");
        text
    }
}

/// The files below `folder` whose extension is `extension`, by path below it with `/` between
/// the parts, in order; none when the folder is not there.
pub fn files(folder: &Path, extension: &str) -> Vec<(String, PathBuf)> {
    assert!(!extension.is_empty(), "an extension");
    let mut folders = vec![(String::new(), folder.to_path_buf())];
    let mut found = Vec::new();
    let mut looked = 0;
    while let Some((below, at)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.flatten() {
            looked += 1;
            if looked > ENTRIES_MAX {
                break;
            }
            let (path, name) = (entry.path(), entry.file_name());
            let name = format!("{below}{}", name.to_string_lossy());
            if path.is_dir() {
                folders.push((format!("{name}/"), path));
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
                found.push((name, path));
            }
        }
    }
    found.sort();
    assert!(found.len() <= ENTRIES_MAX, "bounded");
    found
}

/// The source below the workspace at `root`: each of [`CRATES`]' manifest and Rust files, line
/// endings aside, so that a checkout on Windows counts as one on a Mac. An error names a file
/// that does not read.
#[cfg_attr(not(test), allow(dead_code, reason = "the build script's"))]
pub fn source(root: &Path) -> Result<Fingerprint, String> {
    let mut fingerprint = Fingerprint::NEW;
    let mut count = 0u32;
    for name in CRATES {
        let folder = root.join("crates").join(name);
        let manifest = ("Cargo.toml".to_owned(), folder.join("Cargo.toml"));
        let rust = files(&folder.join("src"), "rs").into_iter();
        for (below, path) in std::iter::once(manifest).chain(rust) {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            fingerprint.file(&format!("{name}/{below}"), bytes.into_iter().filter(|b| *b != b'\r'));
            count += 1;
        }
    }
    assert!(count as usize >= CRATES.len(), "a manifest a crate");
    assert!((count as usize) < ENTRIES_MAX, "bounded");
    Ok(fingerprint)
}
