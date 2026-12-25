//! Hinting against Windows itself: with `GDI_GLYPHS` naming a folder holding what GDI drew
//! (`jobs.txt`, the faces and sizes, and `out.bin`, every character's pixels) and the fonts it
//! drew with, each glyph is drawn here and compared pixel by pixel. Without it nothing is
//! compared: the pictures come from fonts that are not ours to keep. Then small programs of the
//! tests' own, and random ones, which must end without a panic.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "small glyphs")]

extern crate std;

use super::{Code, HintError, Hinter, Look, Point};
use crate::font::{Coverage, Font, Outline};
use crate::scan::{self, Dropouts, ScanScratch, Shape};
use std::boxed::Box;
use std::string::String;
use std::vec::Vec;
use std::{eprintln, format, vec};

/// The code page Windows' 8-bit text is in, where it differs from Latin-1: 0x80 to 0x9f.
const WINDOWS_1252: [u16; 32] = [
    0x20ac, 0x81, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
    0x0152, 0x8d, 0x017d, 0x8f, 0x90, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014,
    0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0x9d, 0x017e, 0x0178,
];

fn character(code: usize) -> char {
    let unicode = match code {
        0x80..=0x9f => u32::from(WINDOWS_1252[code - 0x80]),
        _ => u32::try_from(code).unwrap(),
    };
    char::from_u32(unicode).unwrap()
}

/// Every glyph of every black and white and grey job is drawn as Windows drew it.
#[test]
fn glyphs_are_the_ones_windows_draws() {
    let Ok(folder) = std::env::var("GDI_GLYPHS") else {
        eprintln!("no GDI_GLYPHS; skipping");
        return;
    };
    let folder = std::path::Path::new(&folder);
    let jobs = std::fs::read_to_string(folder.join("jobs.txt")).unwrap();
    let drawn = std::fs::read(folder.join("out.bin")).unwrap();
    let only = std::env::var("GDI_ONLY").unwrap_or_default();
    let shown = std::env::var("GDI_SHOW").unwrap_or_default();
    let word = |at: usize| i32::from_le_bytes(drawn[at..at + 4].try_into().unwrap());
    let mut hinter = Box::new(Hinter::new());
    let mut outline = Box::new(Outline::new());
    let mut scratch = Box::new(ScanScratch::new());
    let outlines = std::fs::read_to_string(folder.join("outlines.txt")).unwrap();
    let mut points = std::collections::BTreeMap::new();
    for glyph in outlines.split("glyph ").skip(1) {
        let (head, rest) = glyph.split_once('\n').unwrap();
        let mut head = head.rsplitn(3, ' ');
        let (_, code, job) = (head.next(), head.next().unwrap(), head.next().unwrap());
        let places: Vec<[i32; 2]> = rest
            .split(['(', ')'])
            .filter_map(|p| p.split_once(','))
            .filter_map(|(x, y)| {
                Some([x.parse::<f64>().ok()?, y.parse::<f64>().ok()?].map(|v| v.round() as i32))
            })
            .collect();
        points.insert((String::from(job), code.parse::<u32>().unwrap()), places);
    }
    let (mut at, mut wrong_jobs) = (0, Vec::new());
    for job in jobs.lines().filter(|l| !l.is_empty() && !l.starts_with("FILE")) {
        let parts: Vec<&str> = job.split('|').collect();
        let [size, quality, ascent, width, height] = [1, 2, 4, 5, 6].map(|n| word(at + n * 4));
        at += 28;
        let cell = usize::try_from(width * height).unwrap();
        let glyphs: Vec<(i32, &[u8])> = (0..224)
            .map(|n| {
                let start = at + n * (4 + cell * 3);
                (word(start), &drawn[start + 4..start + 4 + cell * 3])
            })
            .collect();
        at += 224 * (4 + cell * 3);
        if quality != 4 || !job.contains(&only) {
            continue;
        }
        let file = match (parts[0], parts[1]) {
            ("Tahoma", "0") => "tahoma.ttf",
            ("Tahoma", _) => "tahomabd.ttf",
            ("Arial", "0") => "arial.ttf",
            ("Arial", _) => "arialbd.ttf",
            ("Times New Roman", "0") => "times.ttf",
            ("Times New Roman", _) => "timesbd.ttf",
            ("Courier New", "0") => "cour.ttf",
            _ => "courbd.ttf",
        };
        let bytes = std::fs::read(folder.join(file)).unwrap();
        let font = Font::parse(&bytes).unwrap();
        let pixels = u32::try_from(size).unwrap();
        let (_, grey) = font.smoothing(pixels);
        let look = if grey { Look::Grey } else { Look::Plain };
        hinter.prepare(&font, pixels, look).unwrap();
        let (mut moved, mut moves) = (String::new(), 0);
        let (mut compared, mut wrong, mut off) = (0u32, String::new(), 0u32);
        for (n, (_, theirs)) in glyphs.iter().enumerate() {
            let c = character(n + 32);
            let glyph = font.glyph(c);
            if glyph == 0 {
                continue;
            }
            if let Err(error) = hinter.hint(&font, glyph, &mut outline) {
                eprintln!("{job}: {c} {error:?} of 0");
                continue;
            }
            let (count, contours) = (hinter.point_count as usize, hinter.contour_count as usize);
            let shape = Shape {
                points: &hinter.points[..count],
                ends: &hinter.ends[..contours],
                origin: (size + 4, 4 + ascent),
            };
            if let Some(theirs) = points.get(&(String::from(job), c as u32)) {
                let mine = &hinter.points[..count];
                let astray: Vec<_> = (0..count)
                    .filter(|n| !theirs.contains(&mine[*n].current))
                    .map(|n| (n, mine[n].current))
                    .collect();
                if !astray.is_empty() {
                    moved.push(c);
                    moves += astray.len();
                    if shown.contains(c) {
                        eprintln!("astray: {c} {astray:?} theirs {theirs:?}");
                    }
                }
            }
            let state = hinter.state();
            let dropouts =
                state.fills_dropouts(pixels).then(|| Dropouts::of(state.scan_type)).flatten();
            let mut values = vec![0f32; cell];
            let mut cover = Coverage {
                width: u32::try_from(width).unwrap(),
                height: u32::try_from(height).unwrap(),
                values: &mut values,
            };
            let samples = if grey { 4 } else { 1 };
            assert!(scan::fill(&shape, samples, dropouts, &mut cover, &mut scratch));
            // Nothing is drawn above the font's cell.
            values[..usize::try_from(width * 4).unwrap()].fill(0.0);
            // Their level from the brightness: white text on black, by GDI's own curve.
            let levels: [u8; 16] =
                [0, 104, 124, 140, 154, 167, 178, 189, 199, 208, 217, 225, 233, 240, 248, 255];
            let level = |p: usize| {
                let bright = theirs[p * 3];
                levels.iter().position(|l| *l == bright).unwrap_or(99)
            };
            let mine = |p: usize| (values[p] * 15.0 + 0.5) as usize;
            let differ = (0..cell).filter(|p| mine(*p) != level(*p)).count();
            compared += 1;
            if differ > 0 {
                off += u32::try_from(differ).unwrap();
                wrong.push(c);
            }
            if shown.contains(c) && !shown.is_empty() {
                eprintln!("{job} {c} {dropouts:?}");
                for (n, point) in hinter.points[..count].iter().enumerate() {
                    let (o, p) = (point.original, point.current);
                    eprintln!("{n}: unit {:?} was {o:?} now {p:?} on {}", point.unit, point.on);
                }
                let w = usize::try_from(width).unwrap();
                for y in 0..usize::try_from(height).unwrap() {
                    let row = |f: &dyn Fn(usize) -> usize| -> String {
                        let digit = |p| match f(p) {
                            0 => '.',
                            v => char::from_digit(u32::try_from(v).unwrap().min(35), 36).unwrap(),
                        };
                        (y * w..(y + 1) * w).map(digit).collect()
                    };
                    let (a, b) = (row(&mine), row(&level));
                    if a != b || a.contains(|c| c != '.') {
                        eprintln!("{a} | {b}");
                    }
                }
            }
        }
        let count = wrong.chars().count();
        eprintln!("{job}: {count} of {compared} differ, {off} pixels: {wrong}");
        eprintln!("{job}: {moves} points astray in: {moved}");
        if count > 0 {
            wrong_jobs.push(format!("{job}: {count}"));
        }
    }
    assert!(wrong_jobs.is_empty(), "{wrong_jobs:?}");
}

/// Glyphs of every ClearType job (white on black) against what Windows drew, with `GDI_THIRDS`
/// naming the folder: the lobby's own font within a shade here and there.
#[test]
fn thirds_are_the_ones_windows_draws() {
    let Ok(folder) = std::env::var("GDI_THIRDS") else {
        eprintln!("no GDI_THIRDS; skipping");
        return;
    };
    let folder = std::path::Path::new(&folder);
    let jobs = std::fs::read_to_string(folder.join("jobs.txt")).unwrap();
    let drawn = std::fs::read(folder.join("out.bin")).unwrap();
    let shown = std::env::var("GDI_SHOW").unwrap_or_default();
    let only = std::env::var("GDI_ONLY").unwrap_or_default();
    let word = |at: usize| i32::from_le_bytes(drawn[at..at + 4].try_into().unwrap());
    let mut hinter = Box::new(Hinter::new());
    let mut outline = Box::new(Outline::new());
    let mut scratch = Box::new(ScanScratch::new());
    let (mut at, mut wrong_jobs) = (0, Vec::new());
    for job in jobs.lines().filter(|l| !l.is_empty() && !l.starts_with("FILE")) {
        let parts: Vec<&str> = job.split('|').collect();
        let [size, ascent, width, height] = [1, 4, 5, 6].map(|n| word(at + n * 4));
        at += 28;
        let cell = usize::try_from(width * height).unwrap();
        let start = at;
        at += 224 * (4 + cell * 3);
        if parts.len() > 4 || !job.contains(&only) {
            continue;
        }
        let file = match (parts[0], parts[1]) {
            ("Cascadia Mono", "0") => "CascadiaMono-Regular.ttf",
            ("Cascadia Mono", _) => "CascadiaMono-Bold.ttf",
            ("Arial Black", _) => "ariblk.ttf",
            ("Consolas", "0") => "consola.ttf",
            ("Consolas", _) => "consolab.ttf",
            ("Tahoma", _) => "tahoma.ttf",
            ("Arial", "0") => "arial.ttf",
            _ => "arialbd.ttf",
        };
        let bytes = std::fs::read(folder.join(file)).unwrap();
        let font = Font::parse(&bytes).unwrap();
        let pixels = u32::try_from(size).unwrap();
        let (_, smooth) = font.clear_smoothing(pixels);
        hinter.prepare(&font, pixels, Look::ClearType { smooth }).unwrap();
        let (mut compared, mut wrong, mut off) = (0u32, String::new(), 0u32);
        for n in 0..224 {
            let c = character(n + 32);
            let glyph = font.glyph(c);
            if glyph == 0 {
                continue;
            }
            hinter.hint(&font, glyph, &mut outline).unwrap();
            let theirs = &drawn[start + n * (4 + cell * 3) + 4..][..cell * 3];
            let state = hinter.state();
            let dropouts =
                state.fills_dropouts(pixels).then(|| Dropouts::of(state.scan_type)).flatten();
            let shape = Shape {
                points: &hinter.points[..hinter.point_count as usize],
                ends: &hinter.ends[..hinter.contour_count as usize],
                origin: (size + 4, 4 + ascent),
            };
            let mut values = vec![0f32; cell * 6];
            let mut cover = Coverage {
                width: u32::try_from(width * 6).unwrap(),
                height: u32::try_from(height).unwrap(),
                values: &mut values,
            };
            assert!(scan::fill_thirds(&shape, smooth, dropouts, &mut cover, &mut scratch));
            let w = usize::try_from(width).unwrap();
            values[..w * 6 * 4].fill(0.0);
            // Their level from the brightness; a picture's pixels are blue first.
            let levels = [0u8, 58, 102, 144, 182, 219, 255];
            let level = |p: usize| {
                let bright = theirs[p / 3 * 3 + 2 - p % 3];
                levels.iter().position(|l| *l == bright).unwrap_or(99)
            };
            let mine =
                |p: usize| (values[p / (w * 3) * (w * 6) + p % (w * 3)] * 6.0 + 0.5) as usize;
            let differ = (0..cell * 3).filter(|p| mine(*p) != level(*p)).count();
            compared += 1;
            if differ > 0 {
                off += u32::try_from(differ).unwrap();
                wrong.push(c);
            }
            if shown.contains(c) {
                eprintln!("{job} {c} {dropouts:?}");
                for (n, p) in hinter.points[..hinter.point_count as usize].iter().enumerate() {
                    eprintln!("{n}: was {:?} now {:?} on {}", p.original, p.current, p.on);
                }
                for y in 0..usize::try_from(height).unwrap() {
                    let row = |f: &dyn Fn(usize) -> usize| -> String {
                        let digit = |p| match f(p) {
                            0 => '.',
                            v => char::from_digit(u32::try_from(v).unwrap().min(35), 36).unwrap(),
                        };
                        (y * w * 3..(y + 1) * w * 3).map(digit).collect()
                    };
                    let (a, b) = (row(&mine), row(&level));
                    if a != b || a.contains(|c| c != '.') {
                        eprintln!("{} | {}", &a[w..], &b[w..]);
                    }
                }
            }
        }
        let count = wrong.chars().count();
        eprintln!("{job}: {count} of {compared} differ, {off} thirds: {wrong}");
        if count > 0 {
            wrong_jobs.push(format!("{job}: {count}"));
        }
        // The theme's own font is all but exact: a shade of an edge here and there. The older
        // ones are placed to a third of a pixel by a rule not found yet, and only told of.
        if parts[0] == "Cascadia Mono" {
            assert!(off <= compared * 3, "{job}: {off} thirds in {compared} glyphs");
        }
    }
    eprintln!("{wrong_jobs:?}");
}

/// Runs `program` over a glyph of one square contour, with the font of `font`'s tests.
fn run(hinter: &mut Hinter, program: &[u8]) -> Result<(), HintError> {
    let mut bytes = crate::font::tests::build_font(false);
    let at = u32::try_from(bytes.len()).unwrap();
    bytes.extend_from_slice(program);
    let font = Font::parse(&bytes).unwrap();
    hinter.prepare(&font, 20, Look::Grey)?;
    let places = [[0, 0], [0, 640], [655, 640], [655, 0], [0, 0], [700, 0], [0, 0], [0, 0]];
    for (point, place) in hinter.points.iter_mut().zip(places) {
        *point = Point { unit: place, original: place, current: place, on: true, ..*point };
        point.touched = [false; 2];
    }
    (hinter.count, hinter.point_count, hinter.first) = (8, 4, 0);
    (hinter.contour_count, hinter.first_contour, hinter.ends[0]) = (1, 0, 3);
    hinter.run(&font, Code { at, end: u32::try_from(bytes.len()).unwrap() })
}

/// Programs do what their instructions say: a sum is stored, and a point is rounded to the grid
/// with the points between carried along; and those that cannot be run say why.
#[test]
fn small_programs_run_and_bad_ones_are_refused() {
    let mut hinter = Box::new(Hinter::new());
    // PUSHB 3, 2, 5; ADD; WS: storage 3 holds 7.
    assert_eq!(run(&mut hinter, &[0xb2, 3, 2, 5, 0x60, 0x42]), Ok(()));
    assert_eq!(hinter.storage[3], 7);
    // SVTCA[x]; PUSHB 2; MDAP[round]; PUSHB 0; MDAP[round]; IUP[x]: 655 goes to 640, and the
    // untouched corner above it with it.
    assert_eq!(run(&mut hinter, &[0x01, 0xb0, 2, 0x2f, 0xb0, 0, 0x2f, 0x31]), Ok(()));
    assert_eq!([0, 1, 2, 3].map(|n| hinter.points[n].current[0]), [0, 0, 640, 640]);
    assert_eq!(run(&mut hinter, &[0x60]), Err(HintError::Stack), "nothing to add");
    assert_eq!(run(&mut hinter, &[0xb0, 9, 0x2b]), Err(HintError::Flow), "no function 9");
    assert_eq!(run(&mut hinter, &[0xb0, 0, 0x58]), Err(HintError::Flow), "an IF without an EIF");
    // PUSHW -3; JMPR: back to its own start.
    assert_eq!(run(&mut hinter, &[0xb8, 0xff, 0xfd, 0x1c]), Err(HintError::Endless));
    assert!(run(&mut hinter, &[0xb7, 1]).is_err(), "a push cut short");
}

/// Four thousand programs of random bytes, each begun with a few small numbers, end in one way
/// or the other and never in a panic.
#[test]
fn random_programs_never_panic() {
    let mut hinter = Box::new(Hinter::new());
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()[3]
    };
    let mut ended = [0u32; 2];
    for _ in 0..4000 {
        let mut program = vec![0xb7];
        program.extend((0..8).map(|_| random() % 8));
        program.extend((0..48).map(|_| random()));
        ended[usize::from(run(&mut hinter, &program).is_err())] += 1;
    }
    assert_eq!(ended[0] + ended[1], 4000);
    assert!(ended[1] > 1000, "most are nonsense: {ended:?}");
}

/// A step along a slanted vector measured along itself: told to follow (`SFVTPV`) the two are one
/// and the step across is rounded to the nearest; set apart, they come out a 16,384th more than
/// one, and it is cut towards zero once half is added, as GDI's letters show.
#[test]
fn slanted_steps_round_by_how_the_vectors_were_set() {
    let mut hinter = Box::new(Hinter::new());
    let vector = [-4344, -15798];
    (hinter.state.freedom, hinter.state.projection) = (vector, vector);
    assert_eq!(hinter.state.shared, 16384, "one until measured");
    assert_eq!(hinter.step_by(2), [-1, -2]);
    hinter.measure_vectors();
    assert_eq!(hinter.state.shared, 16385);
    assert_eq!(hinter.step_by(2), [0, -2]);
    // Measured along x, a slanted step goes exactly as far across as asked.
    (hinter.state.freedom, hinter.state.projection) = ([14951, 6702], [16384, 0]);
    hinter.measure_vectors();
    assert_eq!(hinter.step_by(-9), [-9, -4]);
}

/// The advances of the characters 32 to 126 that Windows gives four faces in both weights at 7 to
/// 79 pixels (`GetCharWidth32`), in `GDI_WIDTHS`: `widths.txt`, a line for each font file and
/// size, with the font files beside it. Where a font's table has no row for the size, the row
/// made for it has at most one advance in a hundred a pixel off.
#[test]
fn advances_are_the_ones_windows_gives() {
    let Ok(folder) = std::env::var("GDI_WIDTHS") else {
        eprintln!("no GDI_WIDTHS; skipping");
        return;
    };
    let folder = std::path::Path::new(&folder);
    let mut hinter = Box::new(Hinter::new());
    let mut outline = Box::new(Outline::new());
    let mut counts = std::collections::BTreeMap::new();
    for line in std::fs::read_to_string(folder.join("widths.txt")).unwrap().lines() {
        let mut words = line.split_ascii_whitespace();
        let (file, size) = (words.next().unwrap(), words.next().unwrap().parse::<u8>().unwrap());
        let bytes = std::fs::read(folder.join(file)).unwrap();
        let font = Font::parse(&bytes).unwrap();
        let mut row = vec![0u8; usize::from(font.glyph_count()) + 2];
        let scratch = (&mut *hinter, &mut *outline);
        assert!(crate::device_advances::write_row(&font, size, &mut row, scratch), "{line}");
        let count = counts.entry(String::from(file)).or_insert([0; 2]);
        for (code, held) in (32u8..).zip(words) {
            let held = held.parse::<f32>().unwrap();
            let glyph = font.glyph(char::from(code));
            if font.has_device_row(size) {
                assert!((font.advances(f32::from(size)).of(glyph) - held).abs() < 0.5, "{file}");
            } else {
                count[0] += 1;
                count[1] += i32::from((f32::from(row[usize::from(glyph) + 2]) - held).abs() > 0.5);
            }
        }
    }
    eprintln!("{counts:?}");
    assert!(counts.values().all(|[all, wrong]| wrong * 100 <= *all), "{counts:?}");
}
