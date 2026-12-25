//! Malformed archives and compressed streams: seeded noise, mutants and cut copies of real
//! and synthetic files (the real ones from `game/installed/`, skipped when absent). Every input
//! must come back as `Err` or as a reading whose parts are all in bounds; none may panic.
//! A failing seed is reported and replays.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use ssa::{Archive, write};
use std::{fs, io::Read, path::PathBuf};

const SEEDS: u32 = 4000;

/// Walks everything a reader of the archive would: directory, tags, every entry's bytes.
fn read_all(bytes: &[u8]) {
    let Ok(archive) = Archive::parse(bytes) else { return };
    let _ = archive.tags().map(|tags| tags.take(64).for_each(drop));
    let _ = archive.tag(b"author");
    for entry in archive.entries().take(64) {
        let Ok(entry) = entry else { break };
        let _ = entry.packed();
        // A damaged size field may ask for gigabytes; the reader's own limit is the archive's,
        // so only modest outputs are allocated here.
        let size = entry.unpacked_bytes();
        if size <= 1 << 20 {
            let mut output = vec![0u8; size as usize];
            let _ = entry.read_into(&mut output);
            // Too small an output is an error too.
            let mut small = vec![0u8; (size / 2) as usize];
            let _ = entry.read_into(&mut small);
        }
    }
}

fn synthetic() -> Vec<u8> {
    let long: Vec<u8> = (0..600u32).map(|i| u8::try_from(i % 7).unwrap()).collect();
    let files = [
        write::File { name: b"a.txt", data: b"abc" },
        write::File { name: b"b\\long.bin", data: &long },
        write::File { name: b"c.cfg", data: &long[..200] },
    ];
    let tags: [(&[u8], &[u8]); 2] = [(b"author", b"me"), (b"title", b"t")];
    let mut output = vec![0u8; 4096];
    let length = write::write(&files, &tags, &mut output).unwrap();
    output.truncate(length as usize);
    output
}

/// The start of a real campaign archive, enough for its directory's front and first entries.
fn real_prefix() -> Option<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../game/installed/Empire Earth/Data/Campaigns/EETheGreeks.ssa");
    let mut bytes = Vec::new();
    fs::File::open(path).ok()?.take(1 << 16).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[test]
fn damaged_archives_never_panic() {
    let mut corpus = vec![synthetic()];
    corpus.extend(real_prefix());
    fuzz::cases("archive", SEEDS, &corpus, read_all);
}

#[test]
fn damaged_compressed_streams_never_panic() {
    // Streams the writer makes, so the valid shape is the one the reader accepts.
    let mut corpus = Vec::new();
    for size in [3usize, 40, 300, 3000] {
        let data: Vec<u8> = (0..size).map(|i| u8::try_from((i * i / 3) % 11).unwrap()).collect();
        let mut stream = vec![0u8; size + 64];
        if let Ok(length) = ssa::dcl::implode(&data, &mut stream) {
            stream.truncate(length as usize);
            corpus.push(stream);
        }
    }
    assert!(!corpus.is_empty());
    for seed_size in [0usize, 1, 64, 4096, 70_000] {
        fuzz::cases("dcl", 1500, &corpus, |bytes| {
            let mut output = vec![0u8; seed_size];
            let _ = ssa::dcl::explode(bytes, &mut output);
        });
    }
}

#[test]
fn compressing_damaged_input_never_panics() {
    // The writer takes data of any shape and any output size.
    fuzz::cases("implode", 600, &[synthetic()], |bytes| {
        for room in [0usize, 5, 100, bytes.len() + 64] {
            let mut output = vec![0u8; room];
            let _ = ssa::dcl::implode(bytes, &mut output);
        }
    });
}
