//! The instructions that measure and move points.
//!
//! A point is moved along the freedom vector until its distance along the projection vector is
//! the one wanted. A point that is not there is left alone: Windows runs shipped fonts that name
//! some, and so does this.

use super::arithmetic::{ONE, along, between, narrow, scaled, scaled_cut, unit};
use super::machine::turned;
use super::{HintError, Hinter, Point};

/// How square two vectors may be before a distance along one is taken as along the other.
const SQUARE: i32 = ONE / 16;

impl Hinter {
    fn projected(&self, distance: [i32; 2]) -> i32 {
        along(distance, self.state.projection)
    }

    fn dual_projected(&self, distance: [i32; 2]) -> i32 {
        along(distance, self.state.dual)
    }

    /// Works out how much of a step along the freedom vector the projection vector measures,
    /// after either was set. A vector that is the other but was set alone can come out a
    /// 16,384th off one, and is then rounded as a slanted pair is.
    pub(super) fn measure_vectors(&mut self) {
        let shared = along(self.state.freedom, self.state.projection);
        self.state.shared = if shared.abs() < SQUARE { ONE } else { shared };
        assert!(self.state.shared != 0, "never square");
        assert!(self.state.shared.abs() <= ONE + 2, "unit vectors");
    }

    /// What moving a point so that its measured distance grows by `distance` adds to its x and y.
    pub(super) fn step_by(&self, distance: i32) -> [i32; 2] {
        let (freedom, projection) = (self.state.freedom, self.state.projection);
        let shared = self.state.shared;
        assert!(shared != 0, "never square");
        // Windows rounds the two differently: compared with the outlines GDI gives.
        let even = shared == ONE || projection[1] == 0;
        let across = if even { scaled } else { scaled_cut };
        [across(distance, freedom[0], shared), scaled(distance, freedom[1], shared)]
    }

    /// Whether a glyph's program may not move its points along x and y: in ClearType a glyph
    /// keeps its designed shape across, and nothing moves once `IUP` has run both ways.
    fn is_held(&self) -> [bool; 2] {
        let clear = self.look.is_cleartype() && self.count > 0;
        let late = self.followed == [true; 2];
        assert!(!clear || !self.placed || self.count >= 4, "a glyph's points");
        [clear, clear && late]
    }

    /// Whether `SHPIX` and the delta instructions leave a point alone in ClearType: they were
    /// written for black and white pixels, and count only where a point already stands by its
    /// height, or on a composite moved up or down.
    fn is_exception_held(&self, zone: u8, index: i32) -> bool {
        let [clear, late] = self.is_held();
        let touched = self.point(zone, index).is_some_and(|p| p.touched[1]);
        let composite = self.placed && self.state.freedom[1] != 0;
        assert!(!late || clear, "late only where held");
        clear && (late || !(touched || composite))
    }

    fn move_point(&mut self, zone: u8, index: i32, distance: i32) {
        let (step, freedom) = (self.held_step(self.step_by(distance)), self.state.freedom);
        let Some(point) = self.point_mut(zone, index) else { return };
        shift(point, step, freedom, true);
    }

    /// `step` without what [`Hinter::is_held`] holds.
    fn held_step(&self, step: [i32; 2]) -> [i32; 2] {
        let held = self.is_held();
        [0, 1].map(|axis| if held[axis] { 0 } else { step[axis] })
    }

    /// The distance from `from` to `to` as the font designed it: in font units scaled now, not
    /// each scaled and rounded, unless one is a twilight point, which has none.
    fn designed(&self, from: &Point, to: &Point, twilight: bool) -> i32 {
        if twilight {
            return self.dual_projected(between(from.original, to.original));
        }
        let units = self.dual_projected(between(from.unit, to.unit));
        if self.placed { units } else { self.scale(units) }
    }

    pub(super) fn move_points(&mut self, opcode: u8) -> Result<(), HintError> {
        match opcode {
            0x0f => self.intersect(),
            0x27 | 0x29 | 0x2e | 0x2f | 0x3a | 0x3b | 0x3e | 0x3f => self.single(opcode),
            0x30 | 0x31 => {
                let axis = usize::from(opcode == 0x30);
                if !self.is_held()[1] {
                    self.interpolate_untouched(axis);
                }
                self.followed[axis] = true;
                Ok(())
            }
            0x32..=0x39 | 0x3c | 0x80 => self.repeated(opcode),
            0x46..=0x4a => self.measure(opcode),
            0x5d | 0x71 | 0x72 => self.exceptions(opcode),
            0x81 | 0x82 => self.flip_range(opcode == 0x81),
            0x86 | 0x87 => self.dual_vector(opcode == 0x87),
            0xc0..=0xdf => self.move_relative(opcode),
            0xe0..=0xff => self.move_indirect_relative(opcode),
            _ => Err(HintError::Opcode(opcode)),
        }
    }

    /// `ISECT`: a point put where two lines cross.
    fn intersect(&mut self) -> Result<(), HintError> {
        let (b1, b0) = (self.pop()?, self.pop()?);
        let (a1, a0) = (self.pop()?, self.pop()?);
        let moved = self.pop()?;
        let [first, second, target] = self.state.zones;
        let at = |zone: u8, index: i32| self.point(zone, index).map(|p| p.current);
        let ends = (at(second, a0), at(second, a1), at(first, b0), at(first, b1));
        let (Some(a0), Some(a1), Some(b0), Some(b1)) = ends else { return Ok(()) };
        let (a, b, apart) = (between(a0, a1), between(b0, b1), between(a0, b0));
        let cross = |u: [i32; 2], v: [i32; 2]| {
            i64::from(u[0]) * i64::from(v[1]) - i64::from(u[1]) * i64::from(v[0])
        };
        let dot = i64::from(a[0]) * i64::from(b[0]) + i64::from(a[1]) * i64::from(b[1]);
        let turn = cross(a, b);
        // Lines within three degrees of each other do not cross anywhere sure: the middle.
        let place = if turn.abs().saturating_mul(19) > dot.abs() {
            let reach = cross(apart, b);
            let along = |axis: usize| {
                let product = i128::from(reach) * i128::from(a[axis]);
                let rounded = (product.abs() + i128::from(turn.abs()) / 2) / i128::from(turn.abs());
                let size = i64::try_from(rounded).unwrap_or(i64::MAX);
                let negative = (product < 0) != (turn < 0);
                narrow(i64::from(a0[axis]) + if negative { -size } else { size })
            };
            [along(0), along(1)]
        } else {
            let sum = |axis: usize| {
                i64::from(a0[axis])
                    + i64::from(a1[axis])
                    + i64::from(b0[axis])
                    + i64::from(b1[axis])
            };
            [narrow(sum(0) / 4), narrow(sum(1) / 4)]
        };
        if let Some(point) = self.point_mut(target, moved) {
            (point.current, point.touched) = (place, [true; 2]);
        }
        assert!(self.state.zones == [first, second, target], "the zones stand");
        Ok(())
    }

    /// The instructions on one point or two.
    fn single(&mut self, opcode: u8) -> Result<(), HintError> {
        match opcode {
            // `ALIGNPTS`: two points meet half way.
            0x27 => {
                let (second, first) = (self.pop()?, self.pop()?);
                let zones = (self.state.zones[1], self.state.zones[0]);
                let ends = (self.point(zones.0, first), self.point(zones.1, second));
                if let (Some(a), Some(b)) = ends {
                    let half = self.projected(between(a.current, b.current)) / 2;
                    self.move_point(zones.0, first, half);
                    self.move_point(zones.1, second, -half);
                }
            }
            // `UTP`: a point is as if never moved along the freedom vector.
            0x29 => {
                let index = self.pop()?;
                let freedom = self.state.freedom;
                if let Some(point) = self.point_mut(self.state.zones[0], index) {
                    point.touched[0] &= freedom[0] == 0;
                    point.touched[1] &= freedom[1] == 0;
                }
            }
            0x2e | 0x2f => self.move_absolute(opcode == 0x2f)?,
            0x3e | 0x3f => self.move_indirect_absolute(opcode == 0x3f)?,
            // `MSIRP`: a point put at a distance from the first reference point.
            _ => {
                let (distance, index) = (self.pop()?, self.pop()?);
                let zones = self.state.zones;
                let reference = self.state.references[0];
                let Some(from) = self.point(zones[0], reference).copied() else { return Ok(()) };
                if zones[1] == 0 {
                    let step = self.step_by(distance);
                    if let Some(point) = self.point_mut(0, index) {
                        point.original = from.original;
                        shift_original(point, step);
                        point.current = point.original;
                    }
                }
                if let Some(to) = self.point(zones[1], index) {
                    let now = self.projected(between(from.current, to.current));
                    self.move_point(zones[1], index, distance.saturating_sub(now));
                }
                self.follow(index, opcode == 0x3b);
            }
        }
        assert!(self.state.zones.iter().all(|z| *z < 2), "two zones");
        Ok(())
    }

    /// The reference points after a relative move of `index`.
    fn follow(&mut self, index: i32, becomes_first: bool) {
        self.state.references[1] = self.state.references[0];
        self.state.references[2] = index;
        if becomes_first {
            self.state.references[0] = index;
        }
        assert!(self.state.references[2] == index, "the point moved");
        assert!(self.state.references[1] == self.state.references[0] || becomes_first);
    }

    /// `MDAP`: a point touched where it is, or rounded to the grid.
    fn move_absolute(&mut self, round: bool) -> Result<(), HintError> {
        let index = self.pop()?;
        let zone = self.state.zones[0];
        if let Some(point) = self.point(zone, index) {
            let now = self.projected(point.current);
            let wanted = if round { self.state.round.apply(now) } else { now };
            self.move_point(zone, index, wanted.saturating_sub(now));
        }
        (self.state.references[0], self.state.references[1]) = (index, index);
        assert!(self.state.references[0] == index, "the new reference");
        assert!(zone < 2, "two zones");
        Ok(())
    }

    /// `MIAP`: a point put at a control value, unless it lies too far from it.
    fn move_indirect_absolute(&mut self, round: bool) -> Result<(), HintError> {
        let (place, index) = (self.pop()?, self.pop()?);
        let mut wanted = self.control_value(place);
        let zone = self.state.zones[0];
        let freedom = self.state.freedom;
        if zone == 0
            && let Some(point) = self.point_mut(0, index)
        {
            point.original = [along([wanted, 0], freedom), along([0, wanted], freedom)];
            point.current = point.original;
        }
        if let Some(point) = self.point(zone, index) {
            let now = self.projected(point.current);
            if round {
                if wanted.saturating_sub(now).saturating_abs() > self.state.cut_in {
                    wanted = now;
                }
                wanted = self.state.round.apply(wanted);
            }
            self.move_point(zone, index, wanted.saturating_sub(now));
        }
        (self.state.references[0], self.state.references[1]) = (index, index);
        assert!(self.state.references[1] == index, "the new reference");
        assert!(zone < 2, "two zones");
        Ok(())
    }

    fn control_value(&self, place: i32) -> i32 {
        let values = &self.values[..self.value_count as usize];
        let found = usize::try_from(place).ok().and_then(|p| values.get(p));
        assert!(values.len() <= self.values.len(), "the font's own");
        found.copied().unwrap_or(0)
    }

    /// `distance`, or the single width when it is within its cut-in.
    fn single_width(&self, distance: i32) -> i32 {
        let width = self.state.single_width;
        if distance.saturating_abs().saturating_sub(width).saturating_abs()
            >= self.state.single_cut_in
        {
            return distance;
        }
        assert!(self.state.single_cut_in > 0, "a cut-in set");
        if distance >= 0 { width } else { -width }
    }

    /// `distance` at least the minimum distance, on the side `designed` is.
    fn at_least(&self, distance: i32, designed: i32) -> i32 {
        let minimum = self.state.minimum;
        let held = if designed >= 0 { distance.max(minimum) } else { distance.min(-minimum) };
        assert!(designed < 0 || held >= minimum, "far enough");
        assert!(designed >= 0 || held <= -minimum, "far enough the other way");
        held
    }

    /// `MDRP`: the designed distance from the first reference point kept, rounded.
    fn move_relative(&mut self, opcode: u8) -> Result<(), HintError> {
        let index = self.pop()?;
        let zones = self.state.zones;
        let ends = (
            self.point(zones[0], self.state.references[0]).copied(),
            self.point(zones[1], index).copied(),
        );
        if let (Some(from), Some(to)) = ends {
            let designed = self.designed(&from, &to, zones[0] == 0 || zones[1] == 0);
            let designed = self.single_width(designed);
            let mut wanted =
                if opcode & 4 != 0 { self.state.round.apply(designed) } else { designed };
            if opcode & 8 != 0 {
                wanted = self.at_least(wanted, designed);
            }
            let now = self.projected(between(from.current, to.current));
            self.move_point(zones[1], index, wanted.saturating_sub(now));
        }
        self.follow(index, opcode & 16 != 0);
        assert!(opcode >= 0xc0, "a relative move");
        Ok(())
    }

    /// `MIRP`: a point put at a control value's distance from the first reference point, unless
    /// the designed distance is too far from it.
    fn move_indirect_relative(&mut self, opcode: u8) -> Result<(), HintError> {
        let (place, index) = (self.pop()?, self.pop()?);
        let zones = self.state.zones;
        let mut wanted = self.single_width(self.control_value(place));
        let from = self.point(zones[0], self.state.references[0]).copied();
        let freedom = self.state.freedom;
        if let (0, Some(from)) = (zones[1], from)
            && let Some(point) = self.point_mut(0, index)
        {
            let step = [along([wanted, 0], freedom), along([0, wanted], freedom)];
            point.original = from.original;
            shift_original(point, step);
            point.current = point.original;
        }
        if let (Some(from), Some(to)) = (from, self.point(zones[1], index).copied()) {
            let designed = self.dual_projected(between(from.original, to.original));
            let now = self.projected(between(from.current, to.current));
            if self.state.auto_flip && (designed ^ wanted) < 0 {
                wanted = wanted.saturating_neg();
            }
            if opcode & 4 != 0 {
                // The cut-in is only for points of one zone.
                let apart = wanted.saturating_sub(designed).saturating_abs();
                if zones[0] == zones[1] && apart > self.state.cut_in {
                    wanted = designed;
                }
                wanted = self.state.round.apply(wanted);
            }
            if opcode & 8 != 0 {
                wanted = self.at_least(wanted, designed);
            }
            self.move_point(zones[1], index, wanted.saturating_sub(now));
        }
        self.follow(index, opcode & 16 != 0);
        assert!(opcode >= 0xe0, "an indirect relative move");
        Ok(())
    }

    /// The instructions on as many points as `SLOOP` said, and on whole contours and zones.
    fn repeated(&mut self, opcode: u8) -> Result<(), HintError> {
        match opcode {
            0x34..=0x37 => return self.shift_many(opcode),
            0x39 => return self.interpolate(),
            _ => {}
        }
        let zones = self.state.zones;
        let step = match opcode {
            0x32 | 0x33 => self.reference_shift(opcode == 0x33).map(|(step, _)| step),
            0x38 => {
                let distance = self.pop()?;
                let freedom = self.state.freedom;
                Some([along([distance, 0], freedom), along([0, distance], freedom)])
            }
            _ => None,
        };
        let freedom = self.state.freedom;
        for _ in 0..core::mem::replace(&mut self.state.repeat, 1) {
            let index = self.pop()?;
            match opcode {
                0x3c => {
                    let from = self.point(zones[0], self.state.references[0]);
                    let ends = (from, self.point(zones[1], index));
                    if let (Some(from), Some(to)) = ends {
                        let apart = self.projected(between(from.current, to.current));
                        self.move_point(zones[1], index, apart.saturating_neg());
                    }
                }
                0x80 => {
                    if let Some(point) = self.point_mut(1, index) {
                        point.on = !point.on;
                    }
                }
                _ => {
                    if opcode == 0x38 && zones[2] != 0 && self.is_exception_held(zones[2], index) {
                        continue;
                    }
                    let step = step.map(|step| self.held_step(step));
                    if let (Some(step), Some(point)) = (step, self.point_mut(zones[2], index)) {
                        shift(point, step, freedom, true);
                    }
                }
            }
        }
        assert!(self.state.repeat == 1, "the count is used up");
        assert!(self.state.zones == zones, "the zones stand");
        Ok(())
    }

    /// How far a reference point was moved from where it was scaled to, along the freedom
    /// vector: the first (`SHP[1]`) or the second; and which it is.
    fn reference_shift(&self, first: bool) -> Option<([i32; 2], (u8, i32))> {
        let (zone, index) = if first {
            (self.state.zones[0], self.state.references[1])
        } else {
            (self.state.zones[1], self.state.references[2])
        };
        let point = self.point(zone, index)?;
        let distance = self.projected(between(point.original, point.current));
        assert!(zone < 2, "two zones");
        Some((self.step_by(distance), (zone, index)))
    }

    /// `SHC` and `SHZ`: a contour or a zone moved as a reference point was.
    fn shift_many(&mut self, opcode: u8) -> Result<(), HintError> {
        let number = self.pop()?;
        let Some((step, reference)) = self.reference_shift(opcode & 1 != 0) else {
            return Ok(());
        };
        let whole = opcode >= 0x36;
        let zone = if whole { u8::from(number != 0) } else { self.state.zones[2] };
        let (from, to) = match (whole, zone) {
            (_, 0) => (0, u32::try_from(super::TWILIGHT_MAX).unwrap_or(0)),
            (true, _) => (0, self.count.saturating_sub(4)),
            (false, _) => {
                let Some(range) = u32::try_from(number).ok().and_then(|n| self.contour(n)) else {
                    return Ok(());
                };
                range
            }
        };
        let (step, freedom) = (self.held_step(step), self.state.freedom);
        for index in from..to {
            let index = i32::try_from(index).unwrap_or(i32::MAX);
            if reference == (zone, index) {
                continue;
            }
            if let Some(point) = self.point_mut(zone, index) {
                shift(point, step, freedom, !whole);
            }
        }
        assert!(from <= to, "points in order");
        assert!(zone < 2, "two zones");
        Ok(())
    }

    /// Contour `number`'s points in the part of the glyph the program runs over: the first and
    /// the one after the last.
    fn contour(&self, number: u32) -> Option<(u32, u32)> {
        let place = self.first_contour + number;
        if place >= self.contour_count {
            return None;
        }
        let end = u32::from(self.ends[place as usize]) + 1;
        let start = if place == 0 { 0 } else { u32::from(self.ends[place as usize - 1]) + 1 }
            .max(self.first);
        let range = (start.checked_sub(self.first)?, end.checked_sub(self.first)?);
        assert!(end <= self.point_count, "the glyph's points");
        (range.0 < range.1 && range.1 <= self.count).then_some(range)
    }

    /// `IP`: points kept as far between the two reference points as they were designed.
    fn interpolate(&mut self) -> Result<(), HintError> {
        let zones = self.state.zones;
        let twilight = zones.contains(&0);
        let repeat = core::mem::replace(&mut self.state.repeat, 1);
        let ends = (
            self.point(zones[0], self.state.references[1]).copied(),
            self.point(zones[1], self.state.references[2]).copied(),
        );
        let reach = |from: &Point, to: &Point| {
            let pair = if twilight { (from.original, to.original) } else { (from.unit, to.unit) };
            self.dual_projected(between(pair.0, pair.1))
        };
        let Some((from, to)) = ends.0.zip(ends.1) else {
            for _ in 0..repeat {
                self.pop()?;
            }
            return Ok(());
        };
        let designed = reach(&from, &to);
        let now = self.projected(between(from.current, to.current));
        for _ in 0..repeat {
            let index = self.pop()?;
            let Some(point) = self.point(zones[2], index).copied() else { continue };
            let pair =
                if twilight { (from.original, point.original) } else { (from.unit, point.unit) };
            let part = self.dual_projected(between(pair.0, pair.1));
            let wanted = match (part, designed) {
                (0, _) => 0,
                // The two ends in one place: the point keeps its own designed distance.
                (_, 0) => self.designed(&from, &point, twilight),
                _ => scaled(part, now, designed),
            };
            let place = self.projected(between(from.current, point.current));
            self.move_point(zones[2], index, wanted.saturating_sub(place));
        }
        assert!(self.state.repeat == 1, "the count is used up");
        assert!(self.state.zones == zones, "the zones stand");
        Ok(())
    }

    /// `GC`, `SCFS` and `MD`: coordinates and distances along the projection vector.
    fn measure(&mut self, opcode: u8) -> Result<(), HintError> {
        let zones = self.state.zones;
        match opcode {
            0x46 | 0x47 => {
                let index = self.pop()?;
                let found = self.point(zones[2], index).copied().unwrap_or_default();
                let value = if opcode == 0x47 {
                    self.dual_projected(found.original)
                } else {
                    self.projected(found.current)
                };
                self.push(value)?;
            }
            0x48 => {
                let (wanted, index) = (self.pop()?, self.pop()?);
                let Some(point) = self.point(zones[2], index) else { return Ok(()) };
                let now = self.projected(point.current);
                self.move_point(zones[2], index, wanted.saturating_sub(now));
                if zones[2] == 0
                    && let Some(point) = self.point_mut(0, index)
                {
                    point.original = point.current;
                }
            }
            _ => {
                let (first, second) = (self.pop()?, self.pop()?);
                let ends = (self.point(zones[1], first), self.point(zones[0], second));
                let value = match ends {
                    (Some(from), Some(to)) if opcode == 0x49 => {
                        self.projected(between(from.current, to.current))
                    }
                    (Some(from), Some(to)) => {
                        self.designed(from, to, zones[0] == 0 || zones[1] == 0)
                    }
                    _ => 0,
                };
                self.push(value)?;
            }
        }
        assert!(self.state.zones == zones, "the zones stand");
        Ok(())
    }

    /// `DELTAP1` to `DELTAP3`: points moved at one size alone.
    fn exceptions(&mut self, opcode: u8) -> Result<(), HintError> {
        let range = if opcode == 0x5d { 0 } else { u32::from(opcode - 0x70) };
        let pairs = self.pop()?;
        for _ in 0..pairs.clamp(0, i32::from(u16::MAX)) {
            let (index, exception) = (self.pop()?, self.pop()?);
            let held = self.is_exception_held(self.state.zones[0], index);
            if let Some(moved) = self.exception(exception, range).filter(|_| !held) {
                self.move_point(self.state.zones[0], index, moved);
            }
        }
        assert!(range < 3, "three ranges of sizes");
        Ok(())
    }

    /// `FLIPRGON` and `FLIPRGOFF`: points from one to another put on the curve or off it.
    fn flip_range(&mut self, on: bool) -> Result<(), HintError> {
        let (last, first) = (self.pop()?, self.pop()?);
        let count = i32::try_from(self.count).unwrap_or(0);
        for index in first.max(0)..=last.min(count) {
            if let Some(point) = self.point_mut(1, index) {
                point.on = on;
            }
        }
        assert!(count >= 0, "points");
        Ok(())
    }

    /// `SDPVTL`: the projection vector along two points as they are, and the dual one along them
    /// as they were.
    fn dual_vector(&mut self, quarter: bool) -> Result<(), HintError> {
        let (second, first) = (self.pop()?, self.pop()?);
        let ends = (
            self.point(self.state.zones[1], first).copied(),
            self.point(self.state.zones[2], second).copied(),
        );
        if let (Some(to), Some(from)) = ends {
            let designed = between(from.original, to.original);
            let turn = quarter && designed != [0, 0];
            self.state.dual = turned(unit(designed[0], designed[1]), turn);
            let now = between(from.current, to.current);
            self.state.projection = turned(unit(now[0], now[1]), quarter && now != [0, 0]);
            self.measure_vectors();
        }
        assert!(self.state.dual != [0, 0], "a direction");
        assert!(self.state.projection != [0, 0], "a direction to measure in");
        Ok(())
    }

    /// `IUP`: on each contour, the points a program did not touch follow the touched ones on
    /// either side of them, along `axis`.
    fn interpolate_untouched(&mut self, axis: usize) {
        assert!(axis < 2, "x or y");
        for number in 0..self.contour_count.saturating_sub(self.first_contour) {
            let Some((start, end)) = self.contour(number) else { continue };
            let (start, end) = (start + self.first, end + self.first);
            let points = &mut self.points[start as usize..end as usize];
            follow_touched(points, axis);
        }
        assert!(self.point_count as usize <= self.points.len(), "the glyph's points");
    }
}

/// Adds `step` to a point where the freedom vector has a part, and marks it touched there.
fn shift(point: &mut Point, step: [i32; 2], freedom: [i32; 2], touch: bool) {
    for axis in 0..2 {
        if freedom[axis] != 0 {
            point.current[axis] = point.current[axis].saturating_add(step[axis]);
            point.touched[axis] |= touch;
        }
    }
}

fn shift_original(point: &mut Point, step: [i32; 2]) {
    for (place, step) in point.original.iter_mut().zip(step) {
        *place = place.saturating_add(step);
    }
}

/// One contour's untouched points along `axis`.
fn follow_touched(points: &mut [Point], axis: usize) {
    let count = points.len();
    let Some(first) = points.iter().position(|p| p.touched[axis]) else { return };
    let mut before = first;
    // From each touched point to the next, the last of them back round to the first.
    for step in 1..=count {
        let at = (first + step) % count;
        if !points[at].touched[axis] {
            continue;
        }
        let (a, b) = (points[before], points[at]);
        let mut between = (before + 1) % count;
        for _ in 0..count {
            if between == at {
                break;
            }
            points[between].current[axis] = followed(&points[between], (&a, &b), axis);
            between = (between + 1) % count;
        }
        before = at;
    }
    assert!(before == first, "once round the contour");
}

/// Where an untouched point goes: moved with the nearer touched point when it was designed
/// outside the two, else kept as far between them.
fn followed(point: &Point, (a, b): (&Point, &Point), axis: usize) -> i32 {
    let (low, high) = if a.unit[axis] <= b.unit[axis] { (a, b) } else { (b, a) };
    let own = point.original[axis];
    let moved = |by: &Point| own.saturating_add(by.current[axis].saturating_sub(by.original[axis]));
    if low.unit[axis] == high.unit[axis] {
        // Both in one place: the side the point is on says which it goes with.
        return if own <= low.original[axis] { moved(low) } else { moved(high) };
    }
    if own <= low.original[axis] {
        return moved(low);
    }
    if own >= high.original[axis] {
        return moved(high);
    }
    let part = point.unit[axis].saturating_sub(low.unit[axis]);
    let whole = high.unit[axis].saturating_sub(low.unit[axis]);
    let span = high.current[axis].saturating_sub(low.current[axis]);
    assert!(whole > 0, "two places");
    low.current[axis].saturating_add(scaled_cut(part, span, whole))
}
