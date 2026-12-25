//! Tag points as the effects find them (`notes/rendering.md` 10.9, "Tag points"): a graphic
//! loads each model's tag points into lists by kind, a tag joining kind `k` when its name
//! starts with the `k`th of the 70 names at `00829924` (`FindPlayerColorMaterials_004d2f81`,
//! strides of 0x40), and an effect asks for its kind's list in the unit's current animation
//! (`FUN_004d291f`) and places a tag through each model up the hierarchy at the unit's frame
//! (`EETagPoint::GetPoint` 004d4ec4), then through the unit's transformation scaled by its
//! scale (`FUN_004daa16`). A light's tag name also carries its colour and its blinking
//! (`EEE2DLightGlow::Initialize` 004db2df), read here as [`Blink`].

use model::Model;
use render::math::{IDENTITY, Matrix};

/// The tag kinds' names, by kind, as the user's `Empire Earth.exe` has them at `00829924`.
/// "invalid" names no tag (no model names one so).
pub const KIND_NAMES: [&[u8]; 70] = [
    b"damage_trail",
    b"2ddebris",
    b"invalid",
    b"exhaust_trail",
    b"2dexplosion",
    b"2dfire",
    b"impact",
    b"impact",
    b"invalid",
    b"weapon_mount",
    b"invalid",
    b"damage_trail",
    b"water_splash",
    b"light",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"blast_wave",
    b"invalid",
    b"invalid",
    b"invalid",
    b"winter_breath",
    b"invalid",
    b"2dexplosion",
    b"3ddebris",
    b"invalid",
    b"exhaust_trail",
    b"3dexplosion",
    b"3dfire",
    b"weapon_mount",
    b"weapon_mount",
    b"terrain_deformation",
    b"weapon_mount",
    b"water_ripple",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
    b"invalid",
];

/// The kinds the effects ask for: an explosion's place (a shockwave on a unit), a damaged unit's
/// fires (the fire emitter's kind), a hit's sparks and blood, a weapon's mount (a beam's start),
/// the light glows, and where the shield and the virus stand on a unit (`blast_wave`, kind 18,
/// `PlaceEffectAtUnitTagPoint_004ef319`).
pub const DAMAGE_TRAIL: u32 = 0;
pub const EXPLOSION: u32 = 4;
pub const FIRE: u32 = 5;
pub const IMPACT: u32 = 6;
pub const WEAPON_MOUNT: u32 = 9;
pub const LIGHT: u32 = 13;
pub const BLAST_WAVE: u32 = 18;
pub const WINTER_BREATH: u32 = 22;
pub const WATER_RIPPLE: u32 = 34;

/// Tag points one model hierarchy gives an effect at most.
pub const POINTS_MAX: usize = 64;
/// Models a hierarchy is walked through at most, and how deep.
const NODES_MAX: usize = 64;
const DEPTH_MAX: u32 = 8;

const _: () = assert!(KIND_NAMES.len() == 70, "the table's 70 entries");
const _: () = assert!(POINTS_MAX >= 1 && NODES_MAX >= 1);

/// Kind `kind`'s name; kinds past the table are "invalid".
pub fn kind_name(kind: u32) -> &'static [u8] {
    let name = KIND_NAMES.get(kind as usize).copied().unwrap_or(b"invalid");
    assert!(!name.is_empty(), "every kind is named");
    assert!(name.len() < 0x40, "a name fits its slot");
    name
}

/// A tag point found: where it is in the unit's own space before its scale, and its name.
pub type Point<'m> = ([f32; 3], &'m [u8]);

/// Every tag point of kind `kind` in `model` and its children, in the order a graphic lists
/// them (the root's, then each child's in order, depth first) **[likely]**, at frame `frame`
/// (each model's last frame when it has fewer): its position through its own model's frame
/// transformation and each parent's up to the root, as `EETagPoint::GetPoint` places it.
/// Writes at most `out.len()` and returns how many were written.
pub fn points<'m>(model: &Model<'m>, frame: u32, kind: u32, out: &mut [Point<'m>]) -> usize {
    let prefix = kind_name(kind);
    if prefix == b"invalid" {
        return 0;
    }
    named(model, frame, prefix, out)
}

/// [`points`] for the tags whose names start with `prefix` (a graphic's `attack` point among
/// them, `FindPlayerColorMaterials_004d2f81`).
pub fn named<'m>(model: &Model<'m>, frame: u32, prefix: &[u8], out: &mut [Point<'m>]) -> usize {
    if prefix.is_empty() || out.is_empty() {
        return 0;
    }
    let mut stack: [Option<(Model<'m>, u32)>; NODES_MAX] = [None; NODES_MAX];
    // Each entry carries its parent's placement, kept beside the stack.
    let mut parents = [IDENTITY; NODES_MAX];
    stack[0] = Some((*model, 0));
    let (mut top, mut visited, mut found) = (1usize, 0usize, 0usize);
    while top > 0 && visited < NODES_MAX {
        top -= 1;
        let (node, depth) = stack[top].take().expect("pushed below");
        let parent = parents[top];
        visited += 1;
        if node.frames == 0 {
            continue;
        }
        let at = frame.min(node.frames - 1);
        let placed = parent.then_after(&Matrix(node.frame_transform(at)));
        for (tag, name) in (0..node.tag_count()).zip(node.tag_names()) {
            if found < out.len() && name.starts_with(prefix) {
                let p = placed.apply(node.tag_position(at, tag));
                out[found] = ([p[0], p[1], p[2]], name);
                found += 1;
            }
        }
        // Children pushed last first, so the first comes off next.
        if depth + 1 < DEPTH_MAX {
            let pushed = crate::model::children_pushed(&node, NODES_MAX - top);
            let mut count = 0usize;
            for (above, child) in pushed {
                stack[top + above] = Some((child, depth + 1));
                parents[top + above] = placed;
                count += 1;
            }
            top += count;
        }
    }
    assert!(found <= out.len(), "within the room given");
    assert!(visited <= NODES_MAX, "a bounded walk");
    found
}

/// A light's look and blinking, from its tag's name `light_R_G_B_ON_PERIOD_OFFSET`
/// (`EEE2DLightGlow::Initialize` 004db2df): the colour in 255ths (times `1/255`,
/// `DAT_0082aae8`), lit for `on` milliseconds of every `period` from `offset` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blink {
    pub colour: [f32; 3],
    pub on: u32,
    pub period: u32,
    pub offset: u32,
}

/// What a glow with no light tags shows (`EEE2DLightGlowSpot`'s white, 500 of every 500
/// milliseconds).
pub const PLAIN: Blink = Blink { colour: [1.0; 3], on: 500, period: 500, offset: 0 };

/// `UString::Find` of `_` from `from`: its position, or `u32::MAX` when there is none.
fn find(name: &[u8], from: u32) -> u32 {
    let start = (from as usize).min(name.len());
    let found = name[start..].iter().position(|b| *b == b'_');
    let at = found.map_or(u32::MAX, |f| u32::try_from(start + f).unwrap_or(u32::MAX));
    assert!(at == u32::MAX || (at as usize) < name.len(), "inside the name");
    assert!(at == u32::MAX || at >= from, "found at or after the start");
    at
}

/// `sscanf("%f")` or `("%d")` of `name[from..to]`: the leading number, if any (a sign, digits,
/// a fraction); `None` when nothing scans.
fn scan(name: &[u8], from: u32, to: u32) -> Option<f32> {
    let (start, end) = ((from as usize).min(name.len()), (to as usize).min(name.len()));
    let text = name.get(start..end.max(start))?;
    let (negative, digits) = match text.first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let (mut value, mut scale, mut any, mut fraction) = (0.0f32, 1.0f32, false, false);
    for byte in digits.iter().take(32) {
        match byte {
            b'0'..=b'9' if fraction => {
                scale *= 0.1;
                value += f32::from(byte - b'0') * scale;
                any = true;
            }
            b'0'..=b'9' => {
                value = value * 10.0 + f32::from(byte - b'0');
                any = true;
            }
            b'.' if !fraction => fraction = true,
            _ => break,
        }
    }
    assert!(value >= 0.0, "digits add up");
    assert!(start <= name.len(), "inside the name");
    any.then_some(if negative { -value } else { value })
}

/// A whole number as `%d` scans it, truncated.
fn whole(value: f32) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "%d of digits")]
    let truncated = value.clamp(0.0, 4.0e9) as u32;
    assert!(value.is_finite(), "a number");
    truncated
}

impl Blink {
    /// Reads `name` as `EEE2DLightGlow::Initialize` does: each field runs from after one `_` to
    /// the next (the offset to the end); a colour field with no `_` after it is 1 (255ths
    /// unscaled), `on` 500, `period` the `on`, `offset` 0. A field that does not scan is taken
    /// as 1 for a colour and 0 for a time **[port: the original leaves its memory as it was]**.
    pub fn read(name: &[u8]) -> Blink {
        let length = u32::try_from(name.len()).unwrap_or(u32::MAX);
        let first = find(name, 0).wrapping_add(1);
        let mut end = find(name, first);
        let red = if first == 0 || length <= end {
            1.0
        } else {
            scan(name, first, end.wrapping_add(1)).unwrap_or(1.0)
        };
        let mut field = |default: Option<f32>| {
            let start = end.wrapping_add(1);
            end = find(name, start);
            if end < length { scan(name, start, end.wrapping_add(1)) } else { default }
        };
        let green = field(Some(1.0)).unwrap_or(1.0);
        let blue = field(Some(1.0)).unwrap_or(1.0);
        let on = field(Some(500.0)).map_or(0, whole);
        let period = field(None).map_or(on, whole);
        let start = end.wrapping_add(1);
        let offset = if start < length { scan(name, start, length).map_or(0, whole) } else { 0 };
        const SCALE: f32 = 1.0 / 255.0;
        let blink =
            Blink { colour: [red * SCALE, green * SCALE, blue * SCALE], on, period, offset };
        assert!(blink.colour.iter().all(|c| c.is_finite()), "a colour");
        blink
    }

    /// Whether the light shows after `clock` milliseconds of its glow
    /// (`EEE2DLightGlow::PlaceGlows` 004db8e7): not before its offset; then while the whole
    /// milliseconds past the offset, modulo the period, are at most `on`. A period of 0 (which
    /// the original would divide by) shows it always **[port]**.
    pub fn lit(&self, clock: f32) -> bool {
        #[allow(clippy::cast_precision_loss, reason = "milliseconds")]
        let offset = self.offset as f32;
        // A clock that is not a number is before every offset.
        if clock.is_nan() || clock < offset {
            return false;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "_ftol")]
        let whole = clock as u32;
        let past = whole.wrapping_sub(self.offset);
        let shown = self.period == 0 || past % self.period <= self.on;
        assert!(clock >= 0.0, "a glow's clock runs forward");
        shown
    }
}

/// The placement of a unit's tag points: its transformation's rows (`GETransformation`, the
/// translation fourth) with the turn scaled by its scale (`FUN_004daa16`).
pub fn place(rows: &[f32; 12], scale: f32, at: [f32; 3]) -> [f32; 3] {
    let row = |r: usize| {
        (rows[r * 4] * at[0] + rows[r * 4 + 1] * at[1] + rows[r * 4 + 2] * at[2]) * scale
            + rows[r * 4 + 3]
    };
    let placed = [row(0), row(1), row(2)];
    assert!(scale.is_finite(), "a scale");
    assert!(rows.iter().all(|v| v.is_finite()), "a finite transformation");
    placed
}

#[cfg(test)]
mod tests {
    use super::{Blink, PLAIN, kind_name};

    /// The names read as the user's models write them: `light_128_0_0_500_1000_0` is a dark red
    /// lit 500 of every 1000 milliseconds from the start; the period defaults to the time lit and
    /// the offset to 0; a name with no fields after `light` is white, lit 500 of every 500.
    #[test]
    fn lights_read_their_colour_and_blinking() {
        let red = Blink::read(b"light_128_0_0_500_1000_0");
        assert_eq!(red.colour, [128.0 / 255.0, 0.0, 0.0]);
        assert_eq!((red.on, red.period, red.offset), (500, 1000, 0));
        let late = Blink::read(b"light_255_255_255_250_1750_750");
        assert_eq!((late.on, late.period, late.offset), (250, 1750, 750));
        assert_eq!(late.colour, [1.0; 3]);
        let short = Blink::read(b"light_0_255_0_100");
        assert_eq!((short.on, short.period, short.offset), (500, 500, 0));
        assert_eq!(short.colour[1], 1.0);
        let plain = Blink::read(b"light");
        assert_eq!(plain.colour, [1.0 / 255.0; 3], "1 in 255ths, as the original scales it");
        assert_eq!((plain.on, plain.period, plain.offset), (PLAIN.on, PLAIN.period, 0));
    }

    /// The blinking follows `PlaceGlows`: dark before the offset, then lit while the
    /// milliseconds past it, modulo the period, are at most the time lit.
    #[test]
    fn lights_blink_on_their_schedule() {
        let blink = Blink { colour: [1.0; 3], on: 250, period: 1750, offset: 750 };
        assert!(!blink.lit(0.0) && !blink.lit(749.9), "dark before the offset");
        assert!(blink.lit(750.0) && blink.lit(1000.9), "lit for 250 ms");
        assert!(!blink.lit(1001.0) && !blink.lit(2499.0), "dark for the rest");
        assert!(blink.lit(2500.0), "lit again a period later");
        let steady = Blink { period: 1, on: 100, ..blink };
        assert!(steady.lit(800.0) && steady.lit(12_345.0), "a period of 1 never goes dark");
        assert_eq!(kind_name(13), b"light");
        assert_eq!(kind_name(6), b"impact");
        assert_eq!(kind_name(200), b"invalid");
    }

    /// A xorshift64* generator: one seed, one sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, limit: u64) -> u64 {
            (self.next() >> 20) % limit
        }
    }

    /// Light names of any shape (random bytes, underscores and digits, cut anywhere, very
    /// long) read without a panic into finite colours, and a clock of any value, even one that
    /// is not a number, asks `lit` without one.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn damaged_light_names_read_and_blink() {
        extern crate std;
        let mut rng = Rng(0x7a65_0001);
        let alphabet = *b"light_0123456789.-+_ x\xff\x00";
        let clocks = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0, 1.0e30, 12_345.5];
        for round in 0..2000u32 {
            let length = if round % 500 == 0 { 70_000 } else { rng.below(48) as usize };
            let name: std::vec::Vec<u8> =
                (0..length).map(|_| alphabet[rng.below(alphabet.len() as u64) as usize]).collect();
            let blink = Blink::read(&name);
            assert!(blink.colour.iter().all(|c| c.is_finite()), "{name:?}");
            for clock in clocks {
                let _ = blink.lit(clock);
            }
        }
        let prefixes = b"light_255_128_64_250_1750_750";
        for cut in 0..=prefixes.len() {
            let blink = Blink::read(&prefixes[..cut]);
            assert!(blink.on <= 4_000_000_000 && blink.colour[0] <= 1.0 + 1.0e-6);
        }
    }

    /// Fields of a light name beyond the scanner's reach (a sign alone, a lone dot, digits
    /// that overflow a whole number) give the defaults and clamp instead of wrapping.
    #[test]
    fn odd_numbers_in_a_light_name() {
        let big = Blink::read(b"light_1_2_3_99999999999999999999_5_6");
        assert_eq!(big.on, 4_000_000_000, "held below the u32 range");
        let none = Blink::read(b"light_-_._+_x_y_z");
        assert_eq!(none.colour, [1.0 / 255.0; 3]);
        assert_eq!((none.on, none.period, none.offset), (0, 0, 0));
        assert!(none.lit(5.0), "a period of 0 never goes dark");
        let negative = Blink::read(b"light_-5_0_0_-100_-200_-300");
        assert_eq!((negative.on, negative.period, negative.offset), (0, 0, 0));
        assert!(negative.colour[0] < 0.0, "a colour keeps its sign, as sscanf gives it");
    }
}
