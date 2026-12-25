//! Malformed textures and pictures: seeded noise, mutants and cut copies of real files (the
//! user's `game/`, skipped when absent) and of synthetic ones. Every input must come back as
//! `Err` or as an image whose every pixel is readable; none may panic.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use std::{fs, path::PathBuf};

const SEEDS: u32 = 6000;
/// Buffers beyond this are not allocated; the decoder must refuse the smaller buffer instead.
const PIXELS_MAX: u32 = 1 << 20;

fn game(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game").join(path)
}

/// A TGA of `width` by `height` at `depth` bits.
fn tga(width: u16, height: u16, depth: u8) -> Vec<u8> {
    let mut bytes = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend([depth, if depth == 32 { 8 } else { 0 }]);
    let count = usize::from(width) * usize::from(height) * usize::from(depth / 8);
    bytes.extend((0..count).map(|i| u8::try_from(i % 251).unwrap()));
    bytes
}

fn sst(frames: u32, levels: u32, side: u16) -> Vec<u8> {
    let mut bytes = vec![0, u8::try_from(levels).unwrap()];
    for value in [frames, u32::from(side), u32::from(side)] {
        bytes.extend(value.to_le_bytes());
    }
    for _ in 0..frames {
        for level in 0..levels {
            bytes.push(0);
            bytes.extend(tga((side >> level).max(1), (side >> level).max(1), 32));
        }
    }
    bytes
}

/// Up to `count` real files with `extension` under `folder` of the install, the smallest first.
fn real(folder: &str, extension: &str, count: usize) -> Vec<Vec<u8>> {
    let Ok(entries) = fs::read_dir(game(folder)) else { return Vec::new() };
    let mut files: Vec<Vec<u8>> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .filter_map(|p| fs::read(p).ok())
        .filter(|b| b.len() < 1 << 18)
        .collect();
    files.sort_by_key(Vec::len);
    files.truncate(count);
    files
}

fn read_sst(bytes: &[u8]) {
    let Ok(sst) = texture::Sst::parse(bytes) else { return };
    for frame in 0..sst.frames {
        for level in 0..sst.levels {
            let image = sst.image(frame, level);
            let _ = image.rgba(0, 0);
            let _ = image.rgba(image.width - 1, image.height - 1);
        }
    }
}

#[test]
fn damaged_containers_never_panic() {
    let mut corpus = vec![sst(2, 3, 16), sst(1, 1, 1), sst(3, 2, 8)];
    corpus.extend(real("data/textures", "sst", 6));
    fuzz::cases("sst", SEEDS, &corpus, read_sst);
}

#[test]
fn damaged_plain_images_never_panic() {
    let mut corpus = vec![tga(4, 3, 24), tga(5, 5, 32), tga(1, 1, 32)];
    corpus.extend(real("data/textures", "tga", 4));
    fuzz::cases("tga", SEEDS, &corpus, |bytes| {
        if let Ok(image) = texture::parse_tga(bytes) {
            let _ = image.rgba(image.width - 1, image.height - 1);
        }
    });
}

fn decode_png(bytes: &[u8]) {
    let Ok(header) = texture::png::header(bytes) else { return };
    let inflated = texture::png::inflated_bytes(&header);
    let count = header.width * header.height;
    let (inflated, count) = if count > PIXELS_MAX { (16, 4) } else { (inflated, count) };
    // A buffer too small must be refused, not overrun.
    let mut small = vec![0u8; 3];
    let mut few = vec![0u32; 2];
    let _ = texture::png::decode(bytes, &mut small, &mut few);
    let mut inflated = vec![0u8; inflated as usize];
    let mut pixels = vec![0u32; count as usize];
    let _ = texture::png::decode(bytes, &mut inflated, &mut pixels);
}

#[test]
fn damaged_pngs_never_panic() {
    let root = "installed/Empire Earth/Data/WONLobby Resources";
    let mut corpus = Vec::new();
    for sub in ["Skin", "Icons", "Images"] {
        corpus.extend(real(&format!("{root}/{sub}"), "png", 4));
    }
    if corpus.is_empty() {
        eprintln!("no WONLobby Resources; fuzzing noise only");
    }
    fuzz::cases("png", SEEDS, &corpus, decode_png);
}

fn decode_jpeg(bytes: &[u8]) {
    let _ = texture::jpeg::frame(bytes);
    let mut coefficients = vec![0i16; 1];
    let mut pixels = vec![0u32; 1];
    let _ = texture::jpeg::decode(bytes, &mut coefficients, &mut pixels);
    let Ok(frame) = texture::jpeg::frame(bytes) else { return };
    if frame.width * frame.height > PIXELS_MAX {
        return;
    }
    let mut coefficients = vec![0i16; texture::jpeg::coefficient_count(&frame) as usize];
    let mut pixels = vec![0u32; (frame.width * frame.height) as usize];
    let _ = texture::jpeg::decode(bytes, &mut coefficients, &mut pixels);
}

#[test]
fn damaged_jpegs_never_panic() {
    let tile = "neoee-pc/dxm/mods/dxm/WONLobby Resources/Images/MainBackgroundTile.jpg";
    let mut corpus: Vec<Vec<u8>> = fs::read(game(tile)).into_iter().collect();
    corpus.extend(real("installed/Empire Earth/Data/WONLobby Resources/Images", "jpg", 3));
    if corpus.is_empty() {
        eprintln!("no jpegs; fuzzing noise only");
    }
    fuzz::cases("jpeg", SEEDS, &corpus, decode_jpeg);
}
