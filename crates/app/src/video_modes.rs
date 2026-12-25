//! The settings screen's resolution list, as the original builds it (`notes/platform.md` 6):
//! which of a screen's display modes the game offers (`FUN_0053bd15`), their order in the list
//! (`FUN_005c86fe`'s sort with the predicate `FUN_005c8ec0`), each line's text (`%u x %u x %u
//! Bit`), the line chosen as the screen opens (`FUN_005c82ac`), and which of the matching modes
//! `EESetVideoMode_0053590d` switches to when several refresh rates share a size and depth.

use std::cmp::Ordering;

/// One display mode as `DX7Screen::EnumVideoModeCallback` (dx7hrdisplay 1000cb74) records it:
/// width and height in pixels, the refresh rate in hertz (0 when the system gives none) and the
/// bits a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub bits: u32,
}

/// The smallest mode the game offers: wider than 639 and taller than 479 (`FUN_0053bd15`).
pub const WIDTH_MIN: u32 = 640;
pub const HEIGHT_MIN: u32 = 480;
/// The video memory a card is taken to have at least when it reports less
/// (`FUN_0053bd15`: `0x3e8000`, 4,096,000 bytes).
pub const VIDEO_MEMORY_MIN: u32 = 0x003e_8000;
/// The mode the options start with (the options' constructor `FUN_0052779d` writes 800, 600 and 16
/// at `+0x550`, `+0x54c` and `+0x548`, the "Game Window Width", "Height" and "Bit Depth"
/// defaults `FUN_00527b5a` falls back to).
pub const DEFAULT: (u32, u32, u32) = (800, 600, 16);
/// The most modes a list holds: far above any card's.
pub const MODES_MAX: usize = 1024;

const _: () = assert!(WIDTH_MIN == 0x27f + 1 && HEIGHT_MIN == 0x1df + 1, "the bounds' constants");
const _: () = assert!(DEFAULT.0 >= WIDTH_MIN && DEFAULT.1 >= HEIGHT_MIN, "the default is offered");

/// The modes of one screen the game offers, in the screen's own order (`FUN_0053bd15`, for each
/// screen of each rasterizer): 16 bits a pixel, or 32 where the screen draws in 32
/// (`DX7Screen::Test32BitSupport`, the screen's slot `0xc`); at least 640 × 480; not the same
/// size and depth as the mode just before it (the enumeration lists each refresh rate apart,
/// and only the first of a run is kept); and, when the card reports its memory, one whose three
/// buffers fit in it (`bits / 8 × height × width × 3`, the memory taken as at least
/// [`VIDEO_MEMORY_MIN`]).
pub fn offered(modes: &[Mode], draws_32: bool, video_memory: Option<u32>) -> Vec<Mode> {
    assert!(modes.len() <= MODES_MAX, "a card's modes");
    let memory = video_memory.map(|m| u64::from(m.max(VIDEO_MEMORY_MIN)));
    let mut found = Vec::new();
    let mut before: Option<&Mode> = None;
    for mode in modes {
        let depth = mode.bits == 16 || (mode.bits == 32 && draws_32);
        let large = mode.width >= WIDTH_MIN && mode.height >= HEIGHT_MIN;
        let fresh = before
            .is_none_or(|b| (b.width, b.height, b.bits) != (mode.width, mode.height, mode.bits));
        // The product is taken in 32 bits by the original; no mode under 8192 squared at 32
        // bits overflows it, and 64 bits here keep larger ones honest.
        let need = u64::from(mode.bits >> 3) * u64::from(mode.height) * u64::from(mode.width) * 3;
        let fits = memory.is_none_or(|m| need <= m);
        if depth && large && fresh && fits {
            found.push(*mode);
        }
        before = Some(mode);
    }
    assert!(found.len() <= modes.len(), "a subset");
    assert!(found.iter().all(|m| m.width >= WIDTH_MIN && m.height >= HEIGHT_MIN), "large");
    found
}

/// The list's order (`FUN_005c8ec0`, the predicate `FUN_005c82ac`'s sort takes): the wider
/// first, then the taller, the deeper and the higher refresh rate. The predicate holds when its
/// first mode is the greater, so the list runs from the largest mode down.
pub fn list_order(first: &Mode, second: &Mode) -> Ordering {
    let key = |m: &Mode| (m.width, m.height, m.bits, m.refresh_hz);
    let order = key(second).cmp(&key(first));
    assert!(order != Ordering::Less || key(first) > key(second), "the greater first");
    assert!(order != Ordering::Equal || key(first) == key(second), "equal keys tie");
    order
}

/// The settings screen's resolution lines: the offered modes of the chosen screen, sorted
/// largest first. Modes equal in every compared field are interchangeable, so the original's
/// unstable sort and this stable one give the same lines.
pub fn sorted(modes: &[Mode]) -> Vec<Mode> {
    let mut found = modes.to_vec();
    found.sort_by(list_order);
    assert_eq!(found.len(), modes.len(), "every mode listed");
    assert!(found.windows(2).all(|w| list_order(&w[0], &w[1]) != Ordering::Greater), "sorted");
    found
}

/// A line's text (`s__u_x__u_x__u_Bit_008aad1c`: width, height and bits).
pub fn label(mode: &Mode) -> String {
    let text = format!("{} x {} x {} Bit", mode.width, mode.height, mode.bits);
    assert!(text.ends_with(" Bit"), "the original's format");
    assert!(text.len() <= 40, "a short line");
    text
}

/// The line selected as the screen opens (`FUN_005c82ac`): the first whose width, height and
/// depth are the options' `current`, else the first that is the defaults' ([`DEFAULT`]), else
/// the first line.
pub fn selection(lines: &[Mode], current: (u32, u32, u32)) -> u32 {
    let is = |m: &Mode, (w, h, b): (u32, u32, u32)| m.width == w && m.height == h && m.bits == b;
    let index = lines
        .iter()
        .position(|m| is(m, current))
        .or_else(|| lines.iter().position(|m| is(m, DEFAULT)))
        .unwrap_or(0);
    assert!(index == 0 || index < lines.len(), "a line of the list");
    let index = u32::try_from(index).expect("a short list");
    assert!(index as usize <= lines.len(), "within the list");
    index
}

/// The mode `EESetVideoMode_0053590d` switches to for a width, height and depth among a
/// screen's `modes` (each refresh rate its own), by index: with `best_refresh` clear, the first
/// that matches; with it set, the lowest rate above 60 Hz among the matches, a first match at
/// exactly 60 Hz giving way to any rate above, and otherwise the first match (a first at 50 Hz
/// keeps its place even beside 75 Hz, as the original's comparisons leave it). `None` when none
/// matches, where the original asserts `theMode < theModeCount`.
pub fn switch_to(
    modes: &[Mode],
    (width, height, bits): (u32, u32, u32),
    best_refresh: bool,
) -> Option<u32> {
    assert!(modes.len() <= MODES_MAX, "a card's modes");
    let mut chosen: Option<(usize, u32)> = None;
    for (index, mode) in modes.iter().enumerate() {
        if (mode.width, mode.height, mode.bits) != (width, height, bits) {
            continue;
        }
        if !best_refresh {
            chosen = Some((index, mode.refresh_hz));
            break;
        }
        let rate = mode.refresh_hz;
        let take = match chosen {
            None => true,
            Some((_, best)) => (best == 60 && rate > 60) || (rate > 60 && rate < best),
        };
        if take {
            chosen = Some((index, rate));
        }
    }
    let found = chosen.map(|(index, _)| u32::try_from(index).expect("a short list"));
    assert!(found.is_none_or(|i| (i as usize) < modes.len()), "a mode of the screen");
    assert!(
        found.is_none_or(|i| {
            let m = &modes[i as usize];
            (m.width, m.height, m.bits) == (width, height, bits)
        }),
        "the size and depth asked"
    );
    found
}

#[cfg(test)]
mod tests {
    use super::{Mode, label, offered, selection, sorted, switch_to};

    fn mode(width: u32, height: u32, refresh_hz: u32, bits: u32) -> Mode {
        Mode { width, height, refresh_hz, bits }
    }

    /// `FUN_0053bd15`'s filter: 8 and 24 bits dropped, 32 only where the screen draws in it,
    /// nothing under 640 × 480, a repeated size and depth (another refresh rate) dropped only
    /// when it follows its twin, and modes too large for the card's memory dropped.
    #[test]
    fn the_game_offers_what_fun_0053bd15_keeps() {
        let modes = [
            mode(640, 480, 60, 8),
            mode(640, 480, 60, 16),
            mode(640, 480, 75, 16),
            mode(512, 384, 60, 16),
            mode(800, 600, 60, 32),
            mode(800, 600, 60, 24),
            mode(800, 600, 60, 16),
            mode(640, 480, 85, 16),
            mode(1600, 1200, 60, 32),
        ];
        let without_32 = offered(&modes, false, None);
        assert_eq!(
            without_32,
            [mode(640, 480, 60, 16), mode(800, 600, 60, 16), mode(640, 480, 85, 16)],
            "16 bits only; the 75 Hz twin follows its first and goes, the 85 Hz one does not"
        );
        let with_32 = offered(&modes, true, None);
        assert_eq!(with_32.len(), 5, "the two 32-bit modes join");
        // 1600 × 1200 × 32 needs 4 × 1200 × 1600 × 3 = 23,040,000 bytes.
        let small_card = offered(&modes, true, Some(16 << 20));
        assert!(!small_card.contains(&mode(1600, 1200, 60, 32)), "too large for 16 MB");
        let tiny_card = offered(&modes, true, Some(1));
        // At the 4,096,000-byte floor 800 × 600 × 32 (5,760,000) does not fit, 800 × 600 × 16
        // (2,880,000) does.
        assert!(tiny_card.contains(&mode(800, 600, 60, 16)), "the floor's memory");
        assert!(!tiny_card.contains(&mode(800, 600, 60, 32)), "over the floor");
    }

    /// The list runs from the largest mode down, by width, then height, then depth, and its
    /// lines read as the original prints them.
    #[test]
    fn the_list_runs_largest_first() {
        let lines = sorted(&[
            mode(800, 600, 60, 16),
            mode(1024, 768, 60, 16),
            mode(800, 600, 60, 32),
            mode(1024, 600, 60, 32),
        ]);
        let text: Vec<String> = lines.iter().map(label).collect();
        assert_eq!(
            text,
            [
                "1024 x 768 x 16 Bit",
                "1024 x 600 x 32 Bit",
                "800 x 600 x 32 Bit",
                "800 x 600 x 16 Bit"
            ]
        );
    }

    /// The options' mode is selected; without it the default 800 × 600 × 16; without that the
    /// first line.
    #[test]
    fn the_options_mode_is_selected() {
        let lines = [mode(1024, 768, 60, 32), mode(800, 600, 60, 32), mode(800, 600, 60, 16)];
        assert_eq!(selection(&lines, (800, 600, 32)), 1);
        assert_eq!(selection(&lines, (1280, 1024, 32)), 2, "the default");
        assert_eq!(selection(&lines[..2], (1280, 1024, 32)), 0, "the first");
        assert_eq!(selection(&[], (800, 600, 16)), 0, "an empty list");
    }

    /// `EESetVideoMode`'s refresh rate: the first match, or with the best rate asked the lowest
    /// above 60 Hz, 60 giving way to it and a first rate under 60 keeping its place.
    #[test]
    fn the_switch_picks_the_original_refresh_rate() {
        let modes = [
            mode(800, 600, 60, 16),
            mode(800, 600, 100, 16),
            mode(800, 600, 75, 16),
            mode(800, 600, 85, 16),
            mode(800, 600, 75, 32),
        ];
        assert_eq!(switch_to(&modes, (800, 600, 16), false), Some(0), "the first");
        assert_eq!(switch_to(&modes, (800, 600, 16), true), Some(2), "75 Hz, the lowest over 60");
        assert_eq!(switch_to(&modes, (800, 600, 32), true), Some(4));
        assert_eq!(switch_to(&modes, (640, 480, 16), true), None, "no such mode");
        let low_first = [mode(800, 600, 50, 16), mode(800, 600, 75, 16)];
        assert_eq!(switch_to(&low_first, (800, 600, 16), true), Some(0), "50 Hz stays");
    }
}
