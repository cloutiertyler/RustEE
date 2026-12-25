//! Explodes every entry of every `.ssa` archive in the user's own install, if it is present
//! (`game/installed/`, git-ignored), and checks each against the size its header declares.
//!
//! This is the decompressor's ground truth: the DCL code tables were reconstructed from
//! documentation, and 3,500 real streams decoding to exactly their declared lengths, each ending
//! on the end code, is what says they are right.

use std::{fs, path::PathBuf};

fn archives() -> Vec<PathBuf> {
    let data =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/installed/Empire Earth/Data");
    let mut paths = vec![data.join("data.ssa")];
    if let Ok(campaigns) = fs::read_dir(data.join("Campaigns")) {
        paths.extend(campaigns.filter_map(|entry| entry.ok().map(|entry| entry.path())));
    }
    paths.retain(|path| path.extension().is_some_and(|e| e == "ssa") && path.is_file());
    paths.sort();
    paths
}

#[test]
fn every_entry_unpacks_to_its_declared_size() {
    let paths = archives();
    if paths.is_empty() {
        eprintln!("no game/installed archives; skipping");
        return;
    }
    let (mut packed, mut stored) = (0u32, 0u32);
    for path in &paths {
        let bytes = fs::read(path).unwrap();
        let archive = ssa::Archive::parse(&bytes).unwrap();
        for entry in archive.entries() {
            let entry = entry.unwrap();
            let mut output = vec![0u8; entry.unpacked_bytes() as usize];
            let name = String::from_utf8_lossy(entry.name);
            let written = entry.read_into(&mut output).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(written, entry.unpacked_bytes(), "{name}");
            if entry.packed().is_some() { packed += 1 } else { stored += 1 }
        }
    }
    eprintln!("{} archives: {packed} packed and {stored} stored entries", paths.len());
    assert!(packed > 3_000, "the user's install has thousands of packed entries");
}
