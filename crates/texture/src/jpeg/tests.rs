//! The decoder against the Independent JPEG Group's own: three 16 × 16 pictures made for this
//! test (a gradient, a sine and a checker board; not the game's), coded baseline with a restart
//! every block row, progressive with first scans only (the campaigns' kind) and grey. Each
//! decoded picture must hash the same as `djpeg -dct int` decodes it.

extern crate std;
use super::*;
use std::vec;

const BASE: [u8; 452] = [
    255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 255, 219, 0, 67, 0,
    13, 9, 10, 11, 10, 8, 13, 11, 10, 11, 14, 14, 13, 15, 19, 32, 21, 19, 18, 18, 19, 39, 28, 30,
    23, 32, 46, 41, 49, 48, 46, 41, 45, 44, 51, 58, 74, 62, 51, 54, 70, 55, 44, 45, 64, 87, 65, 70,
    76, 78, 82, 83, 82, 50, 62, 90, 97, 90, 80, 96, 74, 81, 82, 79, 255, 219, 0, 67, 1, 14, 14, 14,
    19, 17, 19, 38, 21, 21, 38, 79, 53, 45, 53, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79,
    79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79,
    79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 255, 192, 0, 17, 8, 0, 16, 0, 16, 3, 1, 17,
    0, 2, 17, 1, 3, 17, 1, 255, 196, 0, 21, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4,
    3, 255, 196, 0, 32, 16, 0, 1, 3, 4, 3, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 17, 1, 3, 4, 0, 2, 5,
    33, 18, 34, 65, 6, 193, 255, 196, 0, 24, 1, 0, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4,
    5, 1, 2, 3, 255, 196, 0, 35, 17, 0, 1, 3, 2, 7, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 3, 17,
    0, 5, 4, 18, 33, 34, 81, 129, 145, 21, 49, 50, 255, 221, 0, 4, 0, 1, 255, 218, 0, 12, 3, 1, 0,
    2, 17, 3, 17, 0, 63, 0, 30, 70, 238, 50, 152, 199, 179, 217, 52, 70, 128, 162, 89, 79, 140, 42,
    233, 111, 207, 212, 71, 188, 210, 235, 67, 114, 10, 241, 87, 255, 208, 102, 81, 203, 113, 176,
    153, 133, 98, 158, 72, 110, 30, 34, 85, 24, 21, 181, 154, 184, 187, 243, 245, 17, 239, 52, 194,
    214, 136, 106, 88, 135, 52, 65, 214, 191, 255, 209, 63, 205, 180, 37, 189, 61, 238, 214, 248,
    116, 5, 111, 141, 47, 140, 8, 208, 239, 207, 212, 71, 188, 208, 165, 168, 11, 35, 95, 255, 210,
    171, 92, 157, 149, 38, 82, 162, 95, 98, 32, 222, 134, 199, 237, 73, 69, 144, 68, 63, 165, 62,
    162, 61, 230, 141, 199, 154, 177, 108, 33, 31, 213, 72, 247, 74, 255, 217,
];

const BASE_PIXELS: u64 = 0x82541938f8b478f7;
const BASE_FIRST: [u8; 3] = [0, 118, 6];
const PROG: [u8; 601] = [
    255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 255, 219, 0, 67, 0,
    13, 9, 10, 11, 10, 8, 13, 11, 10, 11, 14, 14, 13, 15, 19, 32, 21, 19, 18, 18, 19, 39, 28, 30,
    23, 32, 46, 41, 49, 48, 46, 41, 45, 44, 51, 58, 74, 62, 51, 54, 70, 55, 44, 45, 64, 87, 65, 70,
    76, 78, 82, 83, 82, 50, 62, 90, 97, 90, 80, 96, 74, 81, 82, 79, 255, 219, 0, 67, 1, 14, 14, 14,
    19, 17, 19, 38, 21, 21, 38, 79, 53, 45, 53, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79,
    79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79,
    79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 79, 255, 194, 0, 17, 8, 0, 16, 0, 16, 3, 1, 17,
    0, 2, 17, 1, 3, 17, 1, 255, 196, 0, 21, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4,
    5, 255, 196, 0, 23, 1, 0, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 4, 5, 6, 255, 218, 0,
    12, 3, 1, 0, 2, 16, 3, 16, 0, 0, 0, 27, 51, 172, 39, 161, 150, 212, 86, 134, 191, 255, 196, 0,
    26, 16, 0, 2, 3, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 4, 2, 5, 18, 6, 17, 255, 218, 0, 8,
    1, 1, 0, 1, 5, 0, 177, 150, 90, 180, 36, 107, 82, 230, 197, 227, 98, 209, 90, 255, 196, 0, 26,
    17, 1, 0, 2, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 1, 3, 4, 5, 21, 17, 255, 218, 0, 8, 1,
    2, 1, 1, 5, 0, 166, 56, 198, 131, 58, 183, 154, 184, 193, 121, 164, 63, 255, 196, 0, 26, 17, 0,
    2, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 5, 4, 17, 33, 255, 218, 0, 8, 1, 3, 1, 1,
    5, 0, 168, 143, 105, 86, 3, 150, 234, 103, 185, 130, 179, 255, 196, 0, 31, 16, 0, 2, 1, 4, 2,
    3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 17, 33, 0, 2, 3, 4, 34, 65, 5, 18, 193, 255, 218, 0, 8, 1,
    1, 0, 6, 63, 0, 193, 227, 240, 242, 16, 212, 37, 88, 116, 172, 47, 216, 59, 151, 64, 86, 109,
    252, 220, 173, 233, 194, 85, 179, 180, 64, 190, 192, 20, 194, 149, 246, 191, 255, 196, 0, 30,
    17, 0, 1, 2, 7, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 17, 1, 2, 0, 3, 18, 34, 81, 129, 145, 50,
    255, 218, 0, 8, 1, 2, 1, 6, 63, 0, 89, 174, 190, 189, 1, 220, 194, 204, 91, 235, 208, 29, 204,
    36, 166, 223, 94, 128, 238, 97, 172, 244, 175, 208, 29, 204, 127, 255, 196, 0, 28, 17, 0, 1, 4,
    3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 3, 33, 4, 17, 49, 145, 255, 218, 0, 8, 1, 3, 1,
    6, 63, 0, 121, 137, 22, 68, 148, 195, 104, 97, 20, 66, 61, 118, 215, 180, 191, 255, 217,
];

const PROG_PIXELS: u64 = 0x82541938f8b478f7;
const PROG_FIRST: [u8; 3] = [0, 118, 6];
const GREY: [u8; 386] = [
    255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 255, 219, 0, 67, 0,
    13, 9, 10, 11, 10, 8, 13, 11, 10, 11, 14, 14, 13, 15, 19, 32, 21, 19, 18, 18, 19, 39, 28, 30,
    23, 32, 46, 41, 49, 48, 46, 41, 45, 44, 51, 58, 74, 62, 51, 54, 70, 55, 44, 45, 64, 87, 65, 70,
    76, 78, 82, 83, 82, 50, 62, 90, 97, 90, 80, 96, 74, 81, 82, 79, 255, 192, 0, 11, 8, 0, 16, 0,
    16, 1, 1, 17, 0, 255, 196, 0, 31, 0, 0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2,
    3, 4, 5, 6, 7, 8, 9, 10, 11, 255, 196, 0, 181, 16, 0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1,
    125, 1, 2, 3, 0, 4, 17, 5, 18, 33, 49, 65, 6, 19, 81, 97, 7, 34, 113, 20, 50, 129, 145, 161, 8,
    35, 66, 177, 193, 21, 82, 209, 240, 36, 51, 98, 114, 130, 9, 10, 22, 23, 24, 25, 26, 37, 38,
    39, 40, 41, 42, 52, 53, 54, 55, 56, 57, 58, 67, 68, 69, 70, 71, 72, 73, 74, 83, 84, 85, 86, 87,
    88, 89, 90, 99, 100, 101, 102, 103, 104, 105, 106, 115, 116, 117, 118, 119, 120, 121, 122, 131,
    132, 133, 134, 135, 136, 137, 138, 146, 147, 148, 149, 150, 151, 152, 153, 154, 162, 163, 164,
    165, 166, 167, 168, 169, 170, 178, 179, 180, 181, 182, 183, 184, 185, 186, 194, 195, 196, 197,
    198, 199, 200, 201, 202, 210, 211, 212, 213, 214, 215, 216, 217, 218, 225, 226, 227, 228, 229,
    230, 231, 232, 233, 234, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250, 255, 218, 0, 8, 1,
    1, 0, 0, 63, 0, 167, 168, 182, 219, 168, 52, 248, 126, 97, 198, 113, 198, 49, 91, 26, 164, 139,
    166, 217, 67, 100, 135, 59, 134, 91, 29, 128, 172, 191, 13, 197, 139, 185, 175, 230, 249, 151,
    182, 120, 198, 42, 236, 91, 165, 186, 185, 186, 32, 58, 1, 142, 120, 199, 56, 254, 181, 255,
    217,
];

const GREY_PIXELS: u64 = 0xd732e7b4d4b6d5c8;
const GREY_FIRST: [u8; 3] = [66, 66, 66];

/// FNV-1a over the pixels' red, green and blue bytes, row by row.
fn hash(pixels: &[u32]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for pixel in pixels {
        for byte in [pixel >> 16, pixel >> 8, *pixel].map(|c| (c & 0xff) as u8) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

fn decoded(file: &[u8]) -> (Frame, vec::Vec<u32>) {
    let frame = frame(file).unwrap();
    let mut coefficients = vec![0i16; coefficient_count(&frame) as usize];
    let mut pixels = vec![0u32; (frame.width * frame.height) as usize];
    let decoded = decode(file, &mut coefficients, &mut pixels).unwrap();
    assert_eq!(decoded, frame);
    (frame, pixels)
}

/// Baseline with restarts, progressive and grey pictures decode exactly as the library does.
#[test]
fn decodes_as_the_library_does() {
    for (file, expected, first, components) in [
        (&BASE[..], BASE_PIXELS, BASE_FIRST, 3),
        (&PROG[..], PROG_PIXELS, PROG_FIRST, 3),
        (&GREY[..], GREY_PIXELS, GREY_FIRST, 1),
    ] {
        let (frame, pixels) = decoded(file);
        assert_eq!((frame.width, frame.height, frame.components), (16, 16, components));
        let [r, g, b] = first;
        assert_eq!(pixels[0], 0xff00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b));
        assert!(pixels.iter().all(|p| p >> 24 == 0xff), "opaque");
        assert_eq!(hash(&pixels), expected);
    }
}

/// Every cut of a file is an error, never a panic; small buffers are refused.
#[test]
fn refuses_short_files_and_buffers() {
    let mut coefficients = vec![0i16; 3 * 4 * 64];
    let mut pixels = vec![0u32; 256];
    for cut in 0..BASE.len() - 2 {
        let _ = decode(&BASE[..cut], &mut coefficients, &mut pixels);
    }
    assert_eq!(decode(&BASE, &mut coefficients[..64], &mut pixels), Err(JpegError::Buffer));
    assert_eq!(decode(&BASE, &mut coefficients, &mut pixels[..255]), Err(JpegError::Buffer));
    assert_eq!(frame(&[0xff, 0xd8]), Err(JpegError::Truncated));
}

/// The range limit after the IDCT wraps as the library's table does: plus 128, clamped, with
/// values taken modulo 1024 first.
#[test]
fn the_range_limit_wraps_like_the_table() {
    assert_eq!(range_limit(0), 128);
    assert_eq!(range_limit(127), 255);
    assert_eq!(range_limit(400), 255);
    assert_eq!(range_limit(-128), 0);
    assert_eq!(range_limit(-1), 127);
    assert_eq!(range_limit(-400), 0);
    assert_eq!(range_limit(600), 0, "past 512 the table holds zeros");
    assert_eq!(range_limit(1024), 128, "modulo 1024");
}

/// A block with only its DC term is flat at the DC over 8, rounded, plus 128.
#[test]
fn a_flat_block_is_its_dc() {
    let mut block = [0i16; 64];
    block[0] = 80;
    let mut samples = [0u8; 64];
    inverse_dct(&block, &[1; 64], &mut samples);
    assert!(samples.iter().all(|s| *s == 138));
    assert_eq!(rgb(128, 128, 128), 0x0080_8080, "grey stays grey");
    assert_eq!(rgb(255, 128, 128), 0x00ff_ffff);
}

/// A progressive frame with chroma sampled 2 by 2 and successive approximation (the lobby
/// theme's `MainBackgroundTile.jpg`, which NeoEE's dreXmod theme ships; the user's file, so the
/// test skips without it) decodes to the same pixels as libjpeg's: the weighted sum of its
/// channels, `3 r + 5 g + 7 b` over the 256 by 256 picture, was taken from an IJG decode.
#[test]
fn a_progressive_subsampled_refined_picture_matches_the_library() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../game/neoee-pc/dxm/mods/dxm/WONLobby Resources/Images/MainBackgroundTile.jpg");
    let Ok(bytes) = std::fs::read(path) else { return };
    let frame = frame(&bytes).unwrap();
    assert_eq!((frame.width, frame.height, frame.subsampled), (256, 256, true));
    let mut coefficients = vec![0i16; coefficient_count(&frame) as usize];
    let mut pixels = vec![0u32; 256 * 256];
    decode(&bytes, &mut coefficients, &mut pixels).unwrap();
    let sum: u64 = pixels
        .iter()
        .map(|p| {
            3 * u64::from((p >> 16) & 0xff)
                + 5 * u64::from((p >> 8) & 0xff)
                + 7 * u64::from(p & 0xff)
        })
        .sum();
    assert_eq!(sum, 199_489_625);
    assert_eq!(pixels[0] & 0xff_ffff, 0x00f8_ebe3);
}
