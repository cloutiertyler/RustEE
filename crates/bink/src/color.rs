//! The planes as pixels, as the Bink library does it for a 32-bit surface: `YUV_init`
//! (`binkw32.dll` 3000bf20) builds the tables, and the MMX blitter the game's frames take
//! (the 4-pixel group routine at 300204d0, picked by `BinkCopyToBuffer` 30004b80 for surface
//! type 3, `BinkDDSurfaceType` 300036d0's answer for a 32-bit surface with the red mask in the
//! high byte) adds them. Verified against an emulation of the library's own code on every luma,
//! blue difference and red difference there is (33,554,432 pixels, no difference).
//!
//! The coefficients are the studio-range ITU-R BT.601 ones in 15-bit fixed point: luma is
//! `(max(y - 16, 0) * 4 * 0x4a85) >> 16`, and each difference's contribution is a table entry
//! rounded toward zero (`cdq; and edx, 0x7fff; add; sar 15`). Luma is not limited to 235, so a
//! studio white (235) is 254 and a super-white (255) saturates. Each chroma sample is shared by
//! a two-by-two square of pixels, with no smoothing. The library's scalar routine (used for up
//! to three edge pixels of an unaligned row, never on the game's aligned frames) differs only
//! in limiting luma to 235 and, for a blue difference of 0 under luma 1, an out-of-table read;
//! the port has the MMX arithmetic throughout.

#![allow(clippy::cast_sign_loss, reason = "each channel is clamped to a byte first")]

use crate::video::Planes;

/// Fixed-point scale of the tables: values are in 1/32768ths.
const SHIFT: u32 = 15;

/// `(value + (value < 0 ? 0x7fff : 0)) >> 15`, as `YUV_init` rounds every table entry.
const fn toward_zero(value: i32) -> i32 {
    let bias = if value < 0 { 0x7fff } else { 0 };
    let rounded = (value + bias) >> SHIFT;
    assert!(rounded.unsigned_abs() <= value.unsigned_abs(), "rounding never grows a value");
    assert!(value >= 0 && rounded >= 0 || value < 0 && rounded <= 0, "the sign is kept");
    rounded
}

/// The four difference tables, the loop of `YUV_init` (each accumulator starts and steps by the
/// constants the library holds): entry `i` of each is the contribution of a sample value `i`.
const fn difference_tables() -> ([i32; 256], [i32; 256], [i32; 256], [i32; 256]) {
    let (mut red_of_v, mut green_of_u, mut green_of_v, mut blue_of_u) =
        ([0; 256], [0; 256], [0; 256], [0; 256]);
    // 1.596 * 32768 = 52299 steps; 0.391 = 12837; 0.813 = 26639; 2.018 = 66101.
    let (mut red, mut green_u, mut green_v, mut blue) =
        (-0x0066_2580_i32, 0x0019_1280_i32, 0x0034_0780_i32, -0x0081_1a80_i32);
    let mut i = 0;
    while i < 256 {
        red_of_v[i] = toward_zero(red);
        green_of_u[i] = toward_zero(green_u);
        green_of_v[i] = toward_zero(green_v);
        blue_of_u[i] = toward_zero(blue);
        red += 0xcc4b;
        green_u -= 0x3225;
        green_v -= 0x680f;
        blue += 0x1_0235;
        i += 1;
    }
    assert!(red_of_v[128] == 0 && blue_of_u[128] == 0, "no difference, no contribution");
    assert!(red_of_v[0] < 0 && red_of_v[255] > 0, "a red difference above 128 adds red");
    assert!(green_of_u[0] > 0 && green_of_v[0] > 0, "the green terms are negated");
    (red_of_v, green_of_u, green_of_v, blue_of_u)
}

/// The luma table of the MMX routine: subtract 16 (saturating at 0), shift left 2, then the
/// signed high half of the product with 0x4a85.
#[allow(clippy::cast_possible_truncation, reason = "the index is under 256")]
const fn luma_table() -> [i32; 256] {
    let mut table = [0; 256];
    let mut y = 0;
    while y < 256 {
        let shifted = if y > 16 { (y as i32 - 16) << 2 } else { 0 };
        table[y] = (shifted * 0x4a85) >> 16;
        y += 1;
    }
    assert!(table[16] == 0 && table[17] == 1, "black is 16");
    assert!(table[255] == 278, "no limit at 235: a super-white overshoots");
    table
}

const LUMA: [i32; 256] = luma_table();
const RED_OF_V: [i32; 256] = difference_tables().0;
const GREEN_OF_U: [i32; 256] = difference_tables().1;
const GREEN_OF_V: [i32; 256] = difference_tables().2;
const BLUE_OF_U: [i32; 256] = difference_tables().3;

/// One pixel's red, green and blue from luma `y` and differences `u` (blue) and `v` (red).
pub fn rgb(y: u8, u: u8, v: u8) -> (u8, u8, u8) {
    let luma = LUMA[usize::from(y)];
    assert!((0..=278).contains(&luma), "luma of a byte");
    let channel = |value: i32| value.clamp(0, 255) as u8;
    let red = luma + RED_OF_V[usize::from(v)];
    let green = luma + GREEN_OF_U[usize::from(u)] + GREEN_OF_V[usize::from(v)];
    let blue = luma + BLUE_OF_U[usize::from(u)];
    (channel(red), channel(green), channel(blue))
}

/// Writes the picture into `pixels` (`width * height`, rows top down) as `0x00RRGGBB`.
pub fn to_rgb(planes: &Planes, pixels: &mut [u32]) {
    let (width, height) = (planes.width as usize, planes.height as usize);
    assert_eq!(pixels.len(), width * height, "a pixel for each of the picture's");
    assert!(planes.luma_stride as usize >= width && planes.chroma_stride * 2 >= planes.luma_stride);
    let (luma_stride, chroma_stride) = (planes.luma_stride as usize, planes.chroma_stride as usize);
    for y in 0..height {
        let luma = &planes.luma[y * luma_stride..][..width];
        let chroma = (y / 2) * chroma_stride;
        for (x, (pixel, value)) in pixels[y * width..][..width].iter_mut().zip(luma).enumerate() {
            let (r, g, b) = rgb(*value, planes.blue[chroma + x / 2], planes.red[chroma + x / 2]);
            *pixel = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pixels the library's own routine produced (an emulation of `binkw32.dll`'s code over its
    /// tables): studio black and white, a super-white, grays and primaries, and the corners
    /// where a channel saturates. A studio white is 254, not 255.
    #[test]
    fn known_pixels_are_the_libraries() {
        let known: [((u8, u8, u8), u32); 12] = [
            ((16, 128, 128), 0x000000),
            ((235, 128, 128), 0xfefefe),
            ((236, 128, 128), 0xffffff),
            ((128, 128, 128), 0x828282),
            ((81, 90, 240), 0xfd0000),
            ((145, 54, 34), 0x00fe01),
            ((41, 240, 110), 0x0100fe),
            ((100, 60, 200), 0xd34100),
            ((210, 16, 146), 0xfdfe00),
            ((0, 0, 0), 0x009a00),
            ((17, 0, 0), 0x009b00),
            ((255, 255, 255), 0xff7eff),
        ];
        for ((y, u, v), expected) in known {
            let (r, g, b) = rgb(y, u, v);
            let got = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
            assert_eq!(got, expected, "y {y} u {u} v {v}");
        }
    }

    /// The tables' ends and middles, from `YUV_init`'s loop: the chroma tables are odd about 128
    /// up to the rounding toward zero, and luma starts at 16.
    #[test]
    fn the_tables_are_yuv_inits() {
        assert_eq!((RED_OF_V[0], RED_OF_V[128], RED_OF_V[255]), (-204, 0, 202));
        assert_eq!((BLUE_OF_U[0], BLUE_OF_U[128], BLUE_OF_U[255]), (-258, 0, 256));
        assert_eq!((GREEN_OF_U[0], GREEN_OF_U[255]), (50, -49));
        assert_eq!((GREEN_OF_V[0], GREEN_OF_V[255]), (104, -103));
        assert_eq!((LUMA[16], LUMA[17], LUMA[235], LUMA[255]), (0, 1, 254, 278));
        assert_eq!(LUMA[0], 0, "below 16 is black");
    }
}
