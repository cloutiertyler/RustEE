//! Reads a TrueType font from the system (macOS's Arial, if present; the game asks Windows for
//! Arial by name) and draws a line of text with `view::font`: letters map to glyphs, advances
//! are sensible, the text covers pixels in proportion to its length, and drawing is
//! deterministic. The frame goes to `game/text.bmp` (git-ignored) to look at.

use view::font::{Font, TextScratch, draw_text};
use view::interface::Frame;

#[test]
fn system_arial_draws_text() {
    let Ok(bytes) = std::fs::read("/System/Library/Fonts/Supplemental/Arial.ttf") else {
        eprintln!("no system Arial; skipping");
        return;
    };
    let font = Font::parse(&bytes).unwrap();
    assert!(font.units_per_em >= 256, "a TrueType em");
    let (a, m) = (font.glyph('A'), font.glyph('m'));
    assert!(a != 0 && m != 0 && a != m, "letters have glyphs");
    assert!(font.advance(m) > font.advance(font.glyph('i')), "m is wider than i");
    let (width, height) = (320u32, 60u32);
    let draw = || {
        let mut pixels = vec![0x0020_2020u32; (width * height) as usize];
        let mut frame = Frame::new(width, height, &mut pixels);
        let mut scratch = Box::new(TextScratch::new());
        let wide = draw_text(
            &font,
            "Empire Earth 1234",
            (24.0, 0x00ff_e0a0),
            (8.0, 36.0),
            &mut frame,
            &mut scratch,
        );
        (wide, pixels)
    };
    let ((wide, pixels), (again, repeated)) = (draw(), draw());
    assert_eq!(pixels, repeated, "the same pixels every time");
    assert_eq!(wide, again);
    let lit = pixels.iter().filter(|p| **p != 0x0020_2020).count();
    eprintln!("text {wide:.1} pixels wide, {lit} pixels lit");
    assert!(wide > 150.0 && wide < 300.0, "17 characters at 24 pixels");
    assert!(lit > 800 && lit < 6000, "ink in proportion");
    let mut rgb: Vec<[u8; 3]> = pixels
        .iter()
        .map(|c| {
            let [_, r, g, b] = c.to_be_bytes();
            [r, g, b]
        })
        .collect();
    let image = view::Image { width, height, pixels: &mut rgb };
    let mut file = vec![0u8; view::bmp_bytes(width, height) as usize];
    view::write_bmp(&image, &mut file);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game");
    if root.exists() {
        std::fs::write(root.join("text.bmp"), &file).unwrap();
    }
}
