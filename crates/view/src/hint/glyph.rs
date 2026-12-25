//! A glyph's points at a size, hinted: a simple glyph's own program over its points, and a
//! composite's parts each hinted alone, placed, and then moved together by the composite's.
//!
//! Every glyph has four points more than its outline, from its metrics: its origin and its
//! advance along the baseline, and two up and down (the phantom points). Windows places the
//! picture by the first of them as the program left it.

use super::arithmetic::{PIXEL, scaled};
use super::{Code, HintError, Hinter, Point, ZONE_MAX};
use crate::font::{CONTOURS_MAX, Font, FontError, Outline, POINTS_MAX, i16_at, u16_at};

/// How deep composites may hold composites, and how many parts one glyph may have.
const DEPTH_MAX: usize = 6;
const PARTS_MAX: u32 = 256;
const _: () = assert!(POINTS_MAX + 4 == ZONE_MAX, "a glyph's points and its metrics'");

/// The four metric points, as a program leaves them.
type Phantoms = [Point; 4];

/// A composite being put together: where its next part is described, its first point and
/// contour, its metrics, and the part being made.
#[derive(Clone, Copy, Default)]
struct Assembly {
    cursor: u32,
    first: u32,
    first_contour: u32,
    phantoms: Phantoms,
    part: Part,
}

#[derive(Clone, Copy, Default)]
struct Part {
    glyph: u16,
    flags: u16,
    /// Its offset in font units, or the two points to match.
    place: [i32; 2],
    /// Its scale, 2.14: x to x, x to y, y to x, y to y.
    matrix: [i32; 4],
}

/// What a glyph finished leaves: its first point and contour, and its metric points.
#[derive(Clone, Copy)]
struct Finished {
    first: u32,
    phantoms: Phantoms,
}

impl Part {
    /// Reads the part described at `cursor`; returns it and where the next one is.
    fn read(bytes: &[u8], cursor: u32) -> Result<(Part, u32), FontError> {
        let (flags, glyph) = (u16_at(bytes, cursor)?, u16_at(bytes, cursor + 2)?);
        let mut at = cursor + 4;
        let place = if flags & 1 != 0 {
            let words = (i16_at(bytes, at)?, i16_at(bytes, at + 2)?);
            at += 4;
            let unsigned = |v: i16| i32::from(u16::from_be_bytes(v.to_be_bytes()));
            if flags & 2 != 0 {
                [i32::from(words.0), i32::from(words.1)]
            } else {
                [unsigned(words.0), unsigned(words.1)]
            }
        } else {
            let [x, y] = u16_at(bytes, at)?.to_be_bytes();
            at += 2;
            let signed = |b: u8| i32::from(i8::from_be_bytes([b]));
            if flags & 2 != 0 { [signed(x), signed(y)] } else { [i32::from(x), i32::from(y)] }
        };
        let mut next = || {
            let value = i16_at(bytes, at).map(i32::from);
            at += 2;
            value
        };
        let one = super::ONE;
        let matrix = match flags {
            f if f & 0x08 != 0 => {
                let both = next()?;
                [both, 0, 0, both]
            }
            f if f & 0x40 != 0 => [next()?, 0, 0, next()?],
            f if f & 0x80 != 0 => [next()?, next()?, next()?, next()?],
            _ => [one, 0, 0, one],
        };
        assert!(at > cursor, "forward through the parts");
        Ok((Part { glyph, flags, place, matrix }, at))
    }
}

impl Hinter {
    /// Glyph `glyph` of the font last prepared, hinted, into `points` and `ends`, moved so that
    /// its origin as hinted is at 0. `outline` is room to read it in.
    pub fn hint(
        &mut self,
        font: &Font<'_>,
        glyph: u16,
        outline: &mut Outline,
    ) -> Result<(), HintError> {
        (self.point_count, self.contour_count) = (0, 0);
        self.state = self.kept_state;
        let mut open = [Assembly::default(); DEPTH_MAX];
        let mut depth = 0usize;
        let mut finished = self.begin(font, glyph, (&mut open, &mut depth), outline)?;
        for _ in 0..PARTS_MAX {
            let Some(top) = depth.checked_sub(1) else { break };
            if let Some(part) = finished.take() {
                self.place(&mut open[top], &part)?;
                if open[top].part.flags & 0x20 == 0 {
                    finished = Some(self.assemble(font, &open[top])?);
                    depth = top;
                    continue;
                }
            }
            let (part, cursor) = Part::read(font.bytes(), open[top].cursor)?;
            (open[top].part, open[top].cursor) = (part, cursor);
            finished = self.begin(font, part.glyph, (&mut open, &mut depth), outline)?;
        }
        let Some(whole) = finished.filter(|_| depth == 0) else {
            return Err(HintError::Font(FontError::Unsupported));
        };
        let origin = whole.phantoms[0].current[0];
        self.advance = whole.phantoms[1].current[0].saturating_sub(origin);
        for point in &mut self.points[..self.point_count as usize] {
            point.current[0] = point.current[0].saturating_sub(origin);
        }
        assert!(self.point_count as usize <= POINTS_MAX, "within the limit");
        assert!(self.contour_count as usize <= CONTOURS_MAX, "within the limit");
        Ok(())
    }

    /// Starts a glyph: a simple one is read and hinted whole, a composite opened.
    fn begin(
        &mut self,
        font: &Font<'_>,
        glyph: u16,
        (open, depth): (&mut [Assembly; DEPTH_MAX], &mut usize),
        outline: &mut Outline,
    ) -> Result<Option<Finished>, HintError> {
        let (at, length) = font.glyph_bytes(glyph)?;
        let contours = if length == 0 { 0 } else { i16_at(font.bytes(), at)? };
        let phantoms = self.metric_points(font, glyph, at, length)?;
        if contours >= 0 {
            return self.simple_glyph(font, (at, length), phantoms, outline).map(Some);
        }
        let slot = open.get_mut(*depth).ok_or(FontError::Unsupported)?;
        *slot = Assembly {
            cursor: at + 10,
            first: self.point_count,
            first_contour: self.contour_count,
            phantoms,
            part: Part::default(),
        };
        *depth += 1;
        assert!(*depth <= DEPTH_MAX, "within the limit");
        Ok(None)
    }

    /// The four points of a glyph's metrics, scaled.
    fn metric_points(
        &self,
        font: &Font<'_>,
        glyph: u16,
        at: u32,
        length: u32,
    ) -> Result<Phantoms, FontError> {
        let corner = if length == 0 {
            (0, 0)
        } else {
            (i16_at(font.bytes(), at + 2)?, i16_at(font.bytes(), at + 8)?)
        };
        let origin = i32::from(corner.0) - i32::from(font.side_bearing(glyph));
        let advance = origin + i32::from(font.advance(glyph));
        let (up, down) = (i32::from(font.ascender), i32::from(font.descender));
        let units = [[origin, 0], [advance, 0], [0, up], [0, down]];
        assert!(advance >= origin, "text goes rightward");
        assert!(self.size > 0, "a font prepared");
        Ok(units.map(|unit| {
            let place = unit.map(|v| self.scale(v));
            Point { unit, original: place, current: place, touched: [false; 2], on: true }
        }))
    }

    /// Reads a simple glyph's points after the ones there are, scales them and runs its
    /// program.
    fn simple_glyph(
        &mut self,
        font: &Font<'_>,
        (at, length): (u32, u32),
        phantoms: Phantoms,
        outline: &mut Outline,
    ) -> Result<Finished, HintError> {
        let (first, first_contour) = (self.point_count, self.contour_count);
        let mut code = Code::default();
        (outline.point_count, outline.contour_count) = (0, 0);
        if length > 0 {
            font.simple(at, (0.0, 0.0), outline)?;
            let contours = u32::try_from(outline.contour_count).unwrap_or(0);
            let program = at + 10 + contours * 2;
            let size = u32::from(u16_at(font.bytes(), program)?);
            code = Code { at: program + 2, end: program + 2 + size };
        }
        let count = u32::try_from(outline.point_count).unwrap_or(u32::MAX);
        let contours = u32::try_from(outline.contour_count).unwrap_or(u32::MAX);
        if (first + count) as usize > POINTS_MAX
            || (first_contour + contours) as usize > CONTOURS_MAX
        {
            return Err(FontError::Unsupported.into());
        }
        for (n, &(x, y, on)) in outline.points[..outline.point_count].iter().enumerate() {
            #[allow(clippy::cast_possible_truncation, reason = "whole font units")]
            let unit = [x as i32, y as i32];
            let place = unit.map(|v| self.scale(v));
            self.points[first as usize + n] =
                Point { unit, original: place, current: place, touched: [false; 2], on };
        }
        for (n, end) in outline.ends[..outline.contour_count].iter().enumerate() {
            let end = u32::from(*end).min(count.saturating_sub(1)) + first;
            self.ends[first_contour as usize + n] = u16::try_from(end).unwrap_or(u16::MAX);
        }
        self.contour_count += contours;
        self.point_count += count;
        self.placed = false;
        self.program_over(font, (first, first_contour), phantoms, code)
    }

    /// Runs `code` over the points from `first` on and the metric points after them.
    fn program_over(
        &mut self,
        font: &Font<'_>,
        (first, first_contour): (u32, u32),
        phantoms: Phantoms,
        code: Code,
    ) -> Result<Finished, HintError> {
        let last = self.point_count as usize;
        self.points[last..last + 4].copy_from_slice(&phantoms);
        // The origin and the advance start on whole pixels, as do the two up and down.
        for (n, axis) in [0, 0, 1, 1].into_iter().enumerate() {
            let place = &mut self.points[last + n].current[axis];
            *place = place.saturating_add(PIXEL / 2) & -PIXEL;
        }
        if code.end > code.at && !self.kept_state.inhibited {
            (self.first, self.first_contour) = (first, first_contour);
            self.count = self.point_count + 4 - first;
            self.values = self.kept_values;
            self.storage = self.kept_storage;
            self.twilight = self.kept_twilight;
            self.state = self.kept_state.for_glyph();
            self.followed = [false; 2];
            let ran = self.run(font, code);
            let scan = (self.state.scan_control, self.state.scan_type);
            self.state = self.kept_state;
            (self.state.scan_control, self.state.scan_type) = scan;
            (self.first, self.first_contour, self.count) = (0, 0, 0);
            ran?;
        }
        let mut left = [Point::default(); 4];
        left.copy_from_slice(&self.points[last..last + 4]);
        assert!(self.count == 0, "no program running");
        assert!(first as usize <= last, "its own points");
        Ok(Finished { first, phantoms: left })
    }

    /// Puts a finished part where its composite wants it.
    fn place(&mut self, assembly: &mut Assembly, part: &Finished) -> Result<(), HintError> {
        let Part { flags, place, matrix, .. } = assembly.part;
        let range = part.first as usize..self.point_count as usize;
        if flags & 0xc8 != 0 {
            for point in &mut self.points[range.clone()] {
                let [x, y] = point.current;
                let one = super::ONE;
                point.current = [
                    scaled(x, matrix[0], one).saturating_add(scaled(y, matrix[2], one)),
                    scaled(x, matrix[1], one).saturating_add(scaled(y, matrix[3], one)),
                ];
            }
        }
        let moved = if flags & 2 != 0 {
            let offset = place.map(|v| self.scale(v));
            // `ROUND_XY_TO_GRID`.
            let rounded = offset.map(|v| super::Round::ToGrid.apply(v));
            match (flags & 4 != 0, self.look.is_cleartype()) {
                (true, false) => rounded,
                // Across, ClearType's grid is finer than a pixel and the part stays put.
                (true, true) => [offset[0], rounded[1]],
                _ => offset,
            }
        } else {
            let at = |base: u32, index: i32| {
                let place = base.checked_add(u32::try_from(index).ok()?)?;
                (place < self.point_count).then(|| self.points[place as usize].current)
            };
            let pair = (at(assembly.first, place[0]), at(part.first, place[1]));
            let (Some(to), Some(from)) = pair else {
                return Err(FontError::Unsupported.into());
            };
            super::arithmetic::between(from, to)
        };
        for point in &mut self.points[range] {
            for (place, step) in point.current.iter_mut().zip(moved) {
                *place = place.saturating_add(step);
            }
        }
        // `USE_MY_METRICS`.
        if flags & 0x200 != 0 {
            assembly.phantoms = part.phantoms;
        }
        assert!(assembly.first <= part.first, "a part after the composite's start");
        assert!(part.first <= self.point_count, "points there are");
        Ok(())
    }

    /// A composite with all its parts placed: its own program over them all.
    fn assemble(&mut self, font: &Font<'_>, assembly: &Assembly) -> Result<Finished, HintError> {
        let mut code = Code::default();
        if assembly.part.flags & 0x100 != 0 {
            let size = u32::from(u16_at(font.bytes(), assembly.cursor)?);
            code = Code { at: assembly.cursor + 2, end: assembly.cursor + 2 + size };
        }
        for point in &mut self.points[assembly.first as usize..self.point_count as usize] {
            let place = point.current;
            (point.unit, point.original, point.touched) = (place, place, [false; 2]);
        }
        let phantoms = assembly.phantoms.map(|p| Point {
            unit: p.current,
            original: p.current,
            touched: [false; 2],
            ..p
        });
        self.placed = true;
        let made =
            self.program_over(font, (assembly.first, assembly.first_contour), phantoms, code);
        self.placed = false;
        assert!(assembly.first <= self.point_count, "points there are");
        assert!(code.at <= code.end, "a program");
        made
    }
}
