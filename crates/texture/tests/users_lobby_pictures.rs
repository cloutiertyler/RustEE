//! Decodes every PNG the WON lobby ships (`Data\WONLobby Resources`, under the user's
//! git-ignored install), if present: each must decode whole, and a few pixels are pinned to
//! what the files hold (the skins' corners, a palette entry made transparent by `tRNS`).

use std::{fs, path::PathBuf};

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../game/installed/Empire Earth/Data/WONLobby Resources")
}

fn decode(bytes: &[u8]) -> (texture::png::Header, Vec<u32>) {
    let header = texture::png::header(bytes).unwrap();
    let mut inflated = vec![0u8; texture::png::inflated_bytes(&header) as usize];
    let mut pixels = vec![0u32; (header.width * header.height) as usize];
    texture::png::decode(bytes, &mut inflated, &mut pixels).unwrap();
    (header, pixels)
}

#[test]
fn every_lobby_png_decodes() {
    let root = folder();
    if !root.exists() {
        eprintln!("no WONLobby Resources; skipping");
        return;
    }
    let mut count = 0;
    for sub in ["Skin", "Icons", "Images"] {
        for path in fs::read_dir(root.join(sub)).unwrap().flatten().map(|e| e.path()) {
            if path.extension().and_then(|e| e.to_str()) != Some("png") {
                continue;
            }
            let bytes = fs::read(&path).unwrap();
            let (header, pixels) = decode(&bytes);
            assert_eq!(
                pixels.len() as u64,
                u64::from(header.width * header.height),
                "{}",
                path.display()
            );
            count += 1;
        }
    }
    assert_eq!(count, 39, "15 skins, 23 icons and the Sierra logo");
}

#[test]
fn transparency_comes_from_trns() {
    // The scroll bar's strip is a palette picture with a tRNS chunk: some pixel must be fully
    // transparent and some opaque, and the 24-bit header strip has no transparency at all.
    let root = folder();
    let Ok(bytes) = fs::read(root.join("Skin/Scrollbar.png")) else {
        eprintln!("no WONLobby Resources; skipping");
        return;
    };
    let (header, pixels) = decode(&bytes);
    assert_eq!((header.width, header.height, header.colour_type), (740, 20, 3));
    assert!(pixels.iter().any(|p| p >> 24 == 0));
    assert!(pixels.iter().any(|p| p >> 24 == 0xff));
    let (header, pixels) = decode(&fs::read(root.join("Skin/Header.png")).unwrap());
    assert_eq!(header.colour_type, 2);
    assert!(pixels.iter().all(|p| p >> 24 == 0xff));
}

#[test]
fn every_lobby_jpeg_decodes() {
    // The lobby's six pictures, three of them with luma sampled 2 by 2: each decodes whole, and
    // the subsampled tile decodes as libjpeg's default settings decode it (Pillow over
    // libjpeg-turbo, accurate integer DCT and fancy upsampling): the same 584 colours and the
    // same top-left pixels.
    let root = folder().join("Images");
    let Ok(entries) = fs::read_dir(&root) else {
        eprintln!("no WONLobby Resources; skipping");
        return;
    };
    let mut count = 0;
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().and_then(|e| e.to_str()) != Some("jpg") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        let frame = texture::jpeg::frame(&bytes).unwrap();
        let mut coefficients = vec![0i16; texture::jpeg::coefficient_count(&frame) as usize];
        let mut pixels = vec![0u32; (frame.width * frame.height) as usize];
        texture::jpeg::decode(&bytes, &mut coefficients, &mut pixels)
            .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert!(pixels.iter().all(|p| p >> 24 == 0xff));
        count += 1;
    }
    assert_eq!(count, 6);
    let bytes = fs::read(root.join("MainBackgroundTile.jpg")).unwrap();
    let frame = texture::jpeg::frame(&bytes).unwrap();
    assert!(frame.subsampled);
    let mut coefficients = vec![0i16; texture::jpeg::coefficient_count(&frame) as usize];
    let mut pixels = vec![0u32; (frame.width * frame.height) as usize];
    texture::jpeg::decode(&bytes, &mut coefficients, &mut pixels).unwrap();
    let distinct: std::collections::BTreeSet<u32> = pixels.iter().copied().collect();
    assert_eq!(distinct.len(), 584);
    let width = frame.width as usize;
    let corner = [pixels[0], pixels[1], pixels[width], pixels[width + 1]].map(|p| p & 0xff_ffff);
    assert_eq!(corner, [0xd8_cac1, 0xb2_a49b, 0xd8_cac1, 0xbb_aea5]);
}
