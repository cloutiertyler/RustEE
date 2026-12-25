//! Test support for the readers of the user's databases (git-ignored `game/`): a copy of the
//! install's layout in a temporary folder, made of links to the real files except for the
//! databases a test replaces with its own bytes (truncated, noise). Tests that need the
//! install skip, with a note, when it is absent. Nothing here is read by the game.

use std::path::{Path, PathBuf};

/// The repository's root, where `game/` lives.
pub fn real_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder holding a game root; removed when dropped.
pub struct Root(PathBuf);

impl Root {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        // Links are removed, not followed, so the install is never touched.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fresh(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ee-tests5-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("game/data/db")).unwrap();
    folder
}

/// A game root with only `databases`, each as given: the readers' view of an install that has
/// nothing else.
pub fn bare(test: &str, databases: &[(&str, &[u8])]) -> Root {
    let folder = fresh(test);
    for (name, bytes) in databases {
        assert!(name.ends_with(".dat") && !name.contains(['/', '\\']), "a database");
        std::fs::write(folder.join("game/data/db").join(name), bytes).unwrap();
    }
    Root(folder)
}

/// The bytes of the install's database `name`, or none without the install.
pub fn database(name: &str) -> Option<Vec<u8>> {
    std::fs::read(real_root().join("game/data/db").join(name)).ok()
}

/// The install, with each of `databases` replaced by the given bytes: everything else linked.
/// None where the install is absent or links cannot be made.
#[cfg(unix)]
pub fn mirror(test: &str, databases: &[(&str, &[u8])]) -> Option<Root> {
    use std::os::unix::fs::symlink;
    let real = real_root().join("game");
    if !real.join("data/db").exists() {
        eprintln!("no game data; skipping");
        return None;
    }
    let folder = fresh(test);
    let link_all = |from: &Path, to: &Path, skip: &str| {
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            if entry.file_name() != skip {
                symlink(entry.path(), to.join(entry.file_name())).unwrap();
            }
        }
    };
    link_all(&real, &folder.join("game"), "data");
    link_all(&real.join("data"), &folder.join("game/data"), "db");
    let replaced = |name: &std::ffi::OsStr| databases.iter().any(|(n, _)| name == *n);
    for entry in std::fs::read_dir(real.join("data/db")).unwrap().flatten() {
        if !replaced(&entry.file_name()) {
            symlink(entry.path(), folder.join("game/data/db").join(entry.file_name())).unwrap();
        }
    }
    for (name, bytes) in databases {
        std::fs::write(folder.join("game/data/db").join(name), bytes).unwrap();
    }
    Some(Root(folder))
}

#[cfg(not(unix))]
pub fn mirror(_: &str, _: &[(&str, &[u8])]) -> Option<Root> {
    eprintln!("no links on this platform; skipping");
    None
}

/// The lengths worth cutting a table of `length` bytes to: nothing, inside the header, inside
/// the first record, in the middle, and one byte short.
pub fn cuts(length: usize) -> Vec<usize> {
    let mut all =
        vec![0, 1, 3, 4, 8, 63, 64, 100, length / 3, length / 2, length.saturating_sub(1)];
    all.retain(|c| *c < length);
    all.sort_unstable();
    all.dedup();
    all
}

/// Seeded noise: `length` bytes of a xorshift generator.
pub fn noise(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..length)
        .map(|_| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            u8::try_from(state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 56).unwrap()
        })
        .collect()
}
