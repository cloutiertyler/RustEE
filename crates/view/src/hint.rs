//! TrueType hinting: the programs a font carries to fit its outlines to whole pixels, run as
//! Windows runs them (`notes/interface.md` 4.3).
//!
//! The original draws its forms' text with GDI (`ExtTextOutA`, `GEFont`'s fonts), which runs a
//! font's instructions before it fills an outline, so a stem at 14 pixels is one sharp column.
//! Written from the published instruction set: the stack machine and its graphics state
//! ([`machine`]), the instructions that move points ([`moves`]), their arithmetic
//! ([`arithmetic`]), and the glyphs, simple and composite, they run over ([`glyph`]).
//!
//! A font's bytes are a stranger's: every loop is bounded, every index is checked, and a program
//! that asks for more than the limits here ends with an error, for its caller to draw the plain
//! outline instead. Nothing allocates.

pub mod arithmetic;
pub mod glyph;
pub mod machine;
mod moves;

use crate::font::{CONTOURS_MAX, Font, FontError, POINTS_MAX};
use arithmetic::{ONE, PIXEL, Round};

/// A glyph's points, with the four its metrics add (the phantom points).
pub const ZONE_MAX: usize = POINTS_MAX + 4;
/// Points of the twilight zone, storage locations, control values, stack entries, functions
/// and nested calls a font may ask for.
pub const TWILIGHT_MAX: usize = 128;
pub const STORAGE_MAX: usize = 512;
pub const CONTROL_VALUES_MAX: usize = 4096;
pub const STACK_MAX: usize = 4096;
pub const FUNCTIONS_MAX: usize = 512;
pub const CALLS_MAX: usize = 64;
/// Instructions one program may run before it counts as endless.
pub const INSTRUCTIONS_MAX: u32 = 1 << 18;
/// The largest size, in pixels per em.
pub const SIZE_MAX: u32 = 1024;
const _: () = assert!(ZONE_MAX <= u16::MAX as usize, "contour ends are u16 point indices");
const _: () = assert!(CALLS_MAX >= 32, "room for nested functions");

/// Why a font's programs could not be run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintError {
    /// The font's own tables are cut short or ask for more than the limits.
    Font(FontError),
    /// A program popped an empty stack or filled it.
    Stack,
    /// A jump, call or definition that leads nowhere.
    Flow,
    /// An instruction that does not exist.
    Opcode(u8),
    /// A program that does not end.
    Endless,
}

impl From<FontError> for HintError {
    fn from(error: FontError) -> HintError {
        HintError::Font(error)
    }
}

/// A point: in font units, scaled, and as the programs moved it, each `[x, y]`; which of its
/// coordinates a program touched; and whether it lies on its curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub unit: [i32; 2],
    pub original: [i32; 2],
    pub current: [i32; 2],
    pub touched: [bool; 2],
    pub on: bool,
}

/// Where a function's body lies in the font's bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Code {
    pub at: u32,
    pub end: u32,
}

/// The graphics state the instructions read and set.
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub references: [i32; 3],
    /// The zones the three zone pointers name: 0 the twilight zone, 1 the glyph's.
    pub zones: [u8; 3],
    pub projection: [i32; 2],
    pub dual: [i32; 2],
    pub freedom: [i32; 2],
    /// How far a step along the freedom vector goes along the projection vector, in 2.14
    /// ([`Hinter::measure_vectors`]).
    pub shared: i32,
    pub repeat: i32,
    pub round: Round,
    pub minimum: i32,
    pub cut_in: i32,
    pub single_cut_in: i32,
    pub single_width: i32,
    pub auto_flip: bool,
    pub delta_base: i32,
    pub delta_shift: i32,
    /// `INSTCTRL`: glyph programs are not run; they start from the default state.
    pub inhibited: bool,
    pub defaults: bool,
    /// `SCANCTRL`'s and `SCANTYPE`'s operands.
    pub scan_control: i32,
    pub scan_type: i32,
}

impl State {
    pub const DEFAULT: State = State {
        references: [0; 3],
        zones: [1; 3],
        projection: [ONE, 0],
        dual: [ONE, 0],
        freedom: [ONE, 0],
        shared: ONE,
        repeat: 1,
        round: Round::ToGrid,
        minimum: PIXEL,
        cut_in: PIXEL * 17 / 16,
        single_cut_in: 0,
        single_width: 0,
        auto_flip: true,
        delta_base: 9,
        delta_shift: 3,
        inhibited: false,
        defaults: false,
        scan_control: 0,
        scan_type: 0,
    };

    /// The state a glyph's program starts from after the font's own left `self`.
    fn for_glyph(&self) -> State {
        let kept = if self.defaults { State::DEFAULT } else { *self };
        let made = State {
            references: [0; 3],
            zones: [1; 3],
            projection: [ONE, 0],
            dual: [ONE, 0],
            freedom: [ONE, 0],
            shared: ONE,
            repeat: 1,
            round: Round::ToGrid,
            ..kept
        };
        assert!(made.zones == [1; 3], "the glyph's own points");
        assert!(made.repeat == 1, "nothing repeated yet");
        made
    }

    /// Whether missing pixels of thin strokes are filled at `size` (`SCANCTRL`: the low byte the
    /// largest size, 255 all of them; 0x100 turns it on there, 0x800 off above it).
    pub fn fills_dropouts(&self, size: u32) -> bool {
        let limit = u32::try_from(self.scan_control & 0xff).unwrap_or(0);
        let within = limit == 255 || size <= limit;
        let on = self.scan_control & 0x100 != 0 && within;
        let off = self.scan_control & 0x800 != 0 && !within;
        assert!(limit <= 255, "a byte");
        on && !off
    }
}

/// What the text is hinted for, which `GETINFO` tells the programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Black and white.
    Plain,
    /// Grey levels, four by four samples a pixel.
    Grey,
    /// ClearType, six samples across a pixel; `smooth` with five down it too (`gasp`'s
    /// symmetric smoothing), which the programs may ask about.
    ClearType { smooth: bool },
}

impl Look {
    pub fn is_cleartype(self) -> bool {
        matches!(self, Look::ClearType { .. })
    }
}

/// A font at a size, ready to hint its glyphs, and the glyph last hinted.
#[derive(Debug)]
pub struct Hinter {
    /// The font ([`Font::mark`]), the size and look the programs were run for.
    ready: Option<((u32, u64), u32, Look)>,
    /// The programs failed for `ready`: its glyphs are drawn plain.
    failed: Option<HintError>,
    size: u32,
    units_per_em: i32,
    look: Look,
    functions: [Code; FUNCTIONS_MAX],
    /// After the font's program and its size's: the control values, storage, twilight zone and
    /// state each glyph starts from.
    kept_values: [i32; CONTROL_VALUES_MAX],
    kept_storage: [i32; STORAGE_MAX],
    kept_twilight: [Point; TWILIGHT_MAX],
    kept_state: State,
    /// The same as the running program has them.
    values: [i32; CONTROL_VALUES_MAX],
    value_count: u32,
    storage: [i32; STORAGE_MAX],
    twilight: [Point; TWILIGHT_MAX],
    state: State,
    stack: [i32; STACK_MAX],
    depth: u32,
    /// The glyph's points and its contours' last points, and the part a program runs over: the
    /// first point and contour, and how many points (the phantom points last).
    pub points: [Point; ZONE_MAX],
    pub ends: [u16; CONTOURS_MAX],
    pub point_count: u32,
    pub contour_count: u32,
    /// How far the glyph last hinted moves the pen, in 64ths, as its program left it.
    pub advance: i32,
    first: u32,
    first_contour: u32,
    count: u32,
    /// A composite's program measures its parts as they were placed, already scaled.
    placed: bool,
    /// `IUP` has run across and up: what the rest of a glyph's program moves is too late in
    /// ClearType ([`Hinter::is_held`]).
    followed: [bool; 2],
    /// What is left of [`INSTRUCTIONS_MAX`].
    budget: u32,
}

const _: () = assert!(FUNCTIONS_MAX <= u16::MAX as usize, "small numbers");

impl Hinter {
    /// A hinter to keep on the heap: it is about 100 KB.
    #[allow(clippy::large_stack_arrays, reason = "built once and boxed by the caller")]
    pub const fn new() -> Hinter {
        const POINT: Point = Point {
            unit: [0; 2],
            original: [0; 2],
            current: [0; 2],
            touched: [false; 2],
            on: false,
        };
        Hinter {
            ready: None,
            failed: None,
            size: 0,
            units_per_em: 1,
            look: Look::Plain,
            functions: [Code { at: 0, end: 0 }; FUNCTIONS_MAX],
            kept_values: [0; CONTROL_VALUES_MAX],
            kept_storage: [0; STORAGE_MAX],
            kept_twilight: [POINT; TWILIGHT_MAX],
            kept_state: State::DEFAULT,
            values: [0; CONTROL_VALUES_MAX],
            value_count: 0,
            storage: [0; STORAGE_MAX],
            twilight: [POINT; TWILIGHT_MAX],
            state: State::DEFAULT,
            stack: [0; STACK_MAX],
            depth: 0,
            points: [POINT; ZONE_MAX],
            ends: [0; CONTOURS_MAX],
            point_count: 0,
            advance: 0,
            contour_count: 0,
            first: 0,
            first_contour: 0,
            count: 0,
            placed: false,
            followed: [false; 2],
            budget: 0,
        }
    }

    /// Runs the font's program and its size's (`fpgm`, `prep`) for `size` pixels per em, unless
    /// they were the last ones run. An error is kept, so a bad font is tried once a size.
    pub fn prepare(&mut self, font: &Font<'_>, size: u32, look: Look) -> Result<(), HintError> {
        let wanted = (font.mark(), size, look);
        if self.ready != Some(wanted) {
            if size == 0 || size > SIZE_MAX {
                return Err(HintError::Font(FontError::Unsupported));
            }
            self.failed = self.run_font(font, size, look).err();
            self.ready = Some(wanted);
        }
        assert!(self.ready == Some(wanted), "this font at this size");
        assert!(self.size == size, "this size");
        match self.failed {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn run_font(&mut self, font: &Font<'_>, size: u32, look: Look) -> Result<(), HintError> {
        (self.size, self.look) = (size, look);
        self.units_per_em = i32::from(font.units_per_em);
        self.functions = [Code::default(); FUNCTIONS_MAX];
        self.storage = [0; STORAGE_MAX];
        self.twilight = [Point::default(); TWILIGHT_MAX];
        self.state = State::DEFAULT;
        (self.first, self.count, self.contour_count, self.point_count) = (0, 0, 0, 0);
        (self.first_contour, self.placed) = (0, false);
        self.value_count = font.control_values(&mut self.values)?;
        for value in &mut self.values[..self.value_count as usize] {
            *value = arithmetic::scaled_up(*value, narrow_size(size), self.units_per_em);
        }
        if let Some(program) = font.program(b"fpgm") {
            self.run(font, program)?;
        }
        self.state = State::DEFAULT;
        if let Some(program) = font.program(b"prep") {
            self.run(font, program)?;
        }
        self.kept_values = self.values;
        self.kept_storage = self.storage;
        self.kept_twilight = self.twilight;
        self.kept_state = self.state;
        assert!(self.value_count as usize <= CONTROL_VALUES_MAX, "within the limits");
        assert!(self.count == 0, "no glyph yet");
        Ok(())
    }

    /// The state the size's program left: what a glyph is filled by.
    pub fn state(&self) -> &State {
        assert!(self.size > 0, "a font prepared");
        assert!(self.state.repeat >= 0, "a count");
        &self.state
    }

    /// A length in font units, in 26.6 pixels at the size.
    fn scale(&self, units: i32) -> i32 {
        assert!(self.units_per_em > 0, "a font's em");
        arithmetic::scaled_up(units, narrow_size(self.size), self.units_per_em)
    }
}

impl Default for Hinter {
    fn default() -> Self {
        let made = Hinter::new();
        assert!(made.ready.is_none(), "no font yet");
        assert!(made.points.len() == ZONE_MAX, "room for a glyph");
        made
    }
}

/// `size` pixels in 26.6.
fn narrow_size(size: u32) -> i32 {
    assert!(size <= SIZE_MAX, "a text's size");
    i32::try_from(size).unwrap_or(0) * PIXEL
}

#[cfg(test)]
mod tests;
