//! The stack machine: a program's bytes run one instruction at a time, with its jumps, calls,
//! arithmetic and the graphics state. The instructions that move points are in
//! [`moves`](super::moves).

use super::arithmetic::{self, ONE, PIXEL, Round, narrow, scaled};
use super::{
    CALLS_MAX, Code, FUNCTIONS_MAX, HintError, Hinter, INSTRUCTIONS_MAX, Look, Point, STACK_MAX,
    STORAGE_MAX, TWILIGHT_MAX,
};
use crate::font::Font;

/// A call in progress: where to go on after it, and the body to run again `left` more times.
#[derive(Clone, Copy, Default)]
struct Call {
    back: Code,
    body: Code,
    left: i32,
}

/// A program as it runs: the font's bytes, the next instruction, and the calls it is inside.
pub(super) struct Running<'a> {
    bytes: &'a [u8],
    code: Code,
    calls: [Call; CALLS_MAX],
    call_depth: u32,
    /// This is a font's or a size's program, which may define functions and change defaults.
    font_wide: bool,
}

impl Running<'_> {
    fn byte(&mut self) -> Result<u8, HintError> {
        if self.code.at >= self.code.end {
            return Err(HintError::Flow);
        }
        let byte = *self.bytes.get(self.code.at as usize).ok_or(HintError::Flow)?;
        self.code.at += 1;
        assert!(self.code.at <= self.code.end, "inside its program");
        Ok(byte)
    }

    fn word(&mut self) -> Result<i32, HintError> {
        let pair = [self.byte()?, self.byte()?];
        Ok(i32::from(i16::from_be_bytes(pair)))
    }

    /// Passes the operands that follow `opcode` in the program.
    fn pass(&mut self, opcode: u8) -> Result<(), HintError> {
        let length = match opcode {
            0x40 => u32::from(self.byte()?),
            0x41 => u32::from(self.byte()?) * 2,
            0xb0..=0xb7 => u32::from(opcode - 0xb0) + 1,
            0xb8..=0xbf => (u32::from(opcode - 0xb8) + 1) * 2,
            _ => 0,
        };
        self.code.at += length;
        if self.code.at > self.code.end { Err(HintError::Flow) } else { Ok(()) }
    }

    /// Skips from an `IF` not taken to its `ELSE` or `EIF`, or from an `ELSE` reached to its
    /// `EIF`, over the ones nested between.
    fn skip_branch(&mut self, to_else: bool) -> Result<(), HintError> {
        let mut nested = 0u32;
        for _ in 0..u32::from(u16::MAX) {
            let opcode = self.byte()?;
            match opcode {
                0x58 => nested += 1,
                0x1b if nested == 0 && to_else => return Ok(()),
                0x59 if nested == 0 => return Ok(()),
                0x59 => nested -= 1,
                _ => self.pass(opcode)?,
            }
        }
        Err(HintError::Endless)
    }

    /// A jump of `offset` bytes from the instruction just read.
    fn jump(&mut self, offset: i32) -> Result<(), HintError> {
        let from = i64::from(self.code.at) - 1;
        let to = u32::try_from(from + i64::from(offset)).map_err(|_| HintError::Flow)?;
        if offset == 0 || to > self.code.end {
            return Err(HintError::Flow);
        }
        self.code.at = to;
        assert!(self.code.at <= self.code.end, "inside its program");
        Ok(())
    }

    /// A function's body: from here to its `ENDF`, which this passes.
    fn definition(&mut self) -> Result<Code, HintError> {
        let at = self.code.at;
        for _ in 0..u32::from(u16::MAX) {
            let opcode = self.byte()?;
            match opcode {
                0x2d => return Ok(Code { at, end: self.code.at }),
                // No definition holds another.
                0x2c | 0x89 => return Err(HintError::Flow),
                _ => self.pass(opcode)?,
            }
        }
        Err(HintError::Endless)
    }

    fn call(&mut self, body: Code, count: i32) -> Result<(), HintError> {
        if count <= 0 {
            return Ok(());
        }
        let slot = self.calls.get_mut(self.call_depth as usize).ok_or(HintError::Flow)?;
        *slot = Call { back: self.code, body, left: count - 1 };
        self.call_depth += 1;
        self.code = body;
        assert!(self.call_depth as usize <= CALLS_MAX, "within the limit");
        Ok(())
    }

    /// `ENDF`: the body again, or back to the caller.
    fn finish_call(&mut self) -> Result<(), HintError> {
        let top = self.call_depth.checked_sub(1).ok_or(HintError::Flow)?;
        let call = &mut self.calls[top as usize];
        if call.left > 0 {
            call.left -= 1;
            self.code = call.body;
        } else {
            self.code = call.back;
            self.call_depth = top;
        }
        assert!(self.call_depth as usize <= CALLS_MAX, "within the limit");
        Ok(())
    }
}

impl Hinter {
    pub(super) fn push(&mut self, value: i32) -> Result<(), HintError> {
        let slot = self.stack.get_mut(self.depth as usize).ok_or(HintError::Stack)?;
        *slot = value;
        self.depth += 1;
        assert!(self.depth as usize <= STACK_MAX, "within the limit");
        Ok(())
    }

    pub(super) fn pop(&mut self) -> Result<i32, HintError> {
        self.depth = self.depth.checked_sub(1).ok_or(HintError::Stack)?;
        Ok(self.stack[self.depth as usize])
    }

    /// Runs the program at `code` of the font's bytes to its end.
    pub(super) fn run(&mut self, font: &Font<'_>, code: Code) -> Result<(), HintError> {
        self.depth = 0;
        self.budget = INSTRUCTIONS_MAX;
        let mut running = Running {
            bytes: font.bytes(),
            code,
            calls: [Call::default(); CALLS_MAX],
            call_depth: 0,
            font_wide: self.count == 0,
        };
        for _ in 0..INSTRUCTIONS_MAX {
            if running.code.at >= running.code.end {
                return if running.call_depth == 0 { Ok(()) } else { Err(HintError::Flow) };
            }
            let opcode = running.byte()?;
            self.step(opcode, &mut running)?;
        }
        Err(HintError::Endless)
    }

    fn step(&mut self, opcode: u8, running: &mut Running<'_>) -> Result<(), HintError> {
        match opcode {
            0x00..=0x0e => self.set_vectors(opcode),
            0x10..=0x1a | 0x1d..=0x1f | 0x3d | 0x4d | 0x4e | 0x5e | 0x5f => self.set_state(opcode),
            0x76 | 0x77 | 0x7a | 0x7c | 0x7d | 0x85 | 0x8d => self.set_state(opcode),
            0x1b | 0x1c | 0x2a..=0x2d | 0x58 | 0x59 | 0x78 | 0x79 | 0x89 => {
                self.flow(opcode, running)
            }
            0x20..=0x26 | 0x8a | 0x40 | 0x41 | 0xb0..=0xbf => self.stack_work(opcode, running),
            0x42..=0x45 | 0x70 | 0x73..=0x75 => self.memory(opcode),
            0x4b | 0x4c | 0x88 | 0x8e => self.surroundings(opcode, running.font_wide),
            0x50..=0x57 | 0x5a..=0x5c | 0x60..=0x6f | 0x8b | 0x8c => self.calculate(opcode),
            // `DEBUG`, `SANGW` and `AA` take an operand and do nothing.
            0x4f | 0x7e | 0x7f => self.pop().map(|_| ()),
            _ => self.move_points(opcode),
        }
    }

    /// The vectors distances are measured and points moved along.
    fn set_vectors(&mut self, opcode: u8) -> Result<(), HintError> {
        let axis = if opcode & 1 != 0 { [ONE, 0] } else { [0, ONE] };
        match opcode {
            0x00..=0x05 => {
                if opcode < 0x04 {
                    (self.state.projection, self.state.dual) = (axis, axis);
                }
                if opcode & 2 == 0 {
                    self.state.freedom = axis;
                }
            }
            0x06..=0x09 => {
                let (second, first) = (self.pop()?, self.pop()?);
                let ends = (
                    self.point(self.state.zones[1], first),
                    self.point(self.state.zones[2], second),
                );
                if let (Some(to), Some(from)) = ends {
                    let line = arithmetic::between(from.current, to.current);
                    // Two points in one place give the x axis, turned or not.
                    let quarter = opcode & 1 != 0 && line != [0, 0];
                    let vector = turned(arithmetic::unit(line[0], line[1]), quarter);
                    if opcode < 0x08 {
                        (self.state.projection, self.state.dual) = (vector, vector);
                    } else {
                        self.state.freedom = vector;
                    }
                }
            }
            0x0a | 0x0b => {
                let (y, x) = (self.pop()?, self.pop()?);
                let part = |v: i32| v.to_le_bytes();
                let short = |v: i32| i32::from(i16::from_le_bytes([part(v)[0], part(v)[1]]));
                let vector = arithmetic::unit(short(x), short(y));
                if opcode == 0x0a {
                    (self.state.projection, self.state.dual) = (vector, vector);
                } else {
                    self.state.freedom = vector;
                }
            }
            0x0c | 0x0d => {
                let vector =
                    if opcode == 0x0c { self.state.projection } else { self.state.freedom };
                self.push(vector[0])?;
                self.push(vector[1])?;
            }
            _ => self.state.freedom = self.state.projection,
        }
        // Told to follow the projection vector (`SFVTPV`), the two are taken as one.
        match opcode {
            0x0c | 0x0d => {}
            0x0e => self.state.shared = ONE,
            _ => self.measure_vectors(),
        }
        assert!(self.state.freedom != [0, 0], "a direction to move in");
        assert!(self.state.projection != [0, 0], "a direction to measure in");
        Ok(())
    }

    fn set_state(&mut self, opcode: u8) -> Result<(), HintError> {
        match opcode {
            0x18 => self.state.round = Round::ToGrid,
            0x19 => self.state.round = Round::ToHalfGrid,
            0x3d => self.state.round = Round::ToDoubleGrid,
            0x7a => self.state.round = Round::Off,
            0x7c => self.state.round = Round::UpToGrid,
            0x7d => self.state.round = Round::DownToGrid,
            0x4d => self.state.auto_flip = true,
            0x4e => self.state.auto_flip = false,
            _ => {
                let value = self.pop()?;
                match opcode {
                    0x10..=0x12 => self.state.references[usize::from(opcode - 0x10)] = value,
                    0x13..=0x16 => self.set_zones(opcode, value)?,
                    0x17 => self.state.repeat = value.clamp(0, i32::from(u16::MAX)),
                    0x1a => self.state.minimum = value,
                    0x1d => self.state.cut_in = value,
                    0x1e => self.state.single_cut_in = value,
                    0x1f => self.state.single_width = self.scale(value),
                    0x5e => self.state.delta_base = value,
                    0x5f => self.state.delta_shift = value.clamp(0, 6),
                    0x76 => self.state.round = Round::decode(value, false),
                    0x77 => self.state.round = Round::decode(value, true),
                    0x85 => self.state.scan_control = value,
                    _ => self.state.scan_type = value,
                }
            }
        }
        assert!(self.state.repeat >= 0, "a count");
        assert!((0..=6).contains(&self.state.delta_shift), "a part of a pixel");
        Ok(())
    }

    /// `SZP0` to `SZPS`.
    fn set_zones(&mut self, opcode: u8, value: i32) -> Result<(), HintError> {
        let zone = u8::try_from(value).ok().filter(|z| *z < 2).ok_or(HintError::Flow)?;
        match opcode {
            0x13..=0x15 => self.state.zones[usize::from(opcode - 0x13)] = zone,
            _ => self.state.zones = [zone; 3],
        }
        assert!(self.state.zones.iter().all(|z| *z < 2), "two zones");
        Ok(())
    }

    /// Branches, jumps, functions and their calls.
    fn flow(&mut self, opcode: u8, running: &mut Running<'_>) -> Result<(), HintError> {
        match opcode {
            0x58 => {
                if self.pop()? == 0 {
                    running.skip_branch(true)?;
                }
            }
            0x1b => running.skip_branch(false)?,
            0x59 => {}
            0x1c => {
                let offset = self.pop()?;
                running.jump(offset)?;
            }
            0x78 | 0x79 => {
                let (condition, offset) = (self.pop()?, self.pop()?);
                if (condition != 0) == (opcode == 0x78) {
                    running.jump(offset)?;
                }
            }
            0x2c => {
                let number = self.pop()?;
                if !running.font_wide {
                    return Err(HintError::Flow);
                }
                let body = running.definition()?;
                let slot = usize::try_from(number).ok().and_then(|n| self.functions.get_mut(n));
                *slot.ok_or(HintError::Flow)? = body;
            }
            0x2d => running.finish_call()?,
            0x2a | 0x2b => {
                let number = self.pop()?;
                let count = if opcode == 0x2a { self.pop()? } else { 1 };
                let found = usize::try_from(number).ok().and_then(|n| self.functions.get(n));
                let body = found.copied().filter(|b| b.end > b.at).ok_or(HintError::Flow)?;
                running.call(body, count)?;
            }
            // `IDEF`: an instruction of the font's own; no font of the interface has one.
            _ => return Err(HintError::Opcode(opcode)),
        }
        assert!(self.functions.len() == FUNCTIONS_MAX, "a place a function");
        Ok(())
    }

    fn stack_work(&mut self, opcode: u8, running: &mut Running<'_>) -> Result<(), HintError> {
        match opcode {
            0x40 | 0x41 | 0xb0..=0xbf => {
                let (count, words) = match opcode {
                    0x40 => (running.byte()?, false),
                    0x41 => (running.byte()?, true),
                    0xb0..=0xb7 => (opcode - 0xb0 + 1, false),
                    _ => (opcode - 0xb8 + 1, true),
                };
                for _ in 0..count {
                    let value = if words { running.word()? } else { i32::from(running.byte()?) };
                    self.push(value)?;
                }
            }
            0x20 => {
                let value = self.pop()?;
                self.push(value)?;
                self.push(value)?;
            }
            0x21 => {
                self.pop()?;
            }
            0x22 => self.depth = 0,
            0x23 => {
                let (first, second) = (self.pop()?, self.pop()?);
                self.push(first)?;
                self.push(second)?;
            }
            0x24 => self.push(i32::try_from(self.depth).unwrap_or(0))?,
            0x25 | 0x26 => {
                let index = u32::try_from(self.pop()?).ok().filter(|i| *i > 0);
                let at = index.and_then(|i| self.depth.checked_sub(i)).ok_or(HintError::Stack)?;
                let value = self.stack[at as usize];
                if opcode == 0x26 {
                    self.stack.copy_within(at as usize + 1..self.depth as usize, at as usize);
                    self.depth -= 1;
                }
                self.push(value)?;
            }
            _ => {
                let (a, b, c) = (self.pop()?, self.pop()?, self.pop()?);
                self.push(b)?;
                self.push(a)?;
                self.push(c)?;
            }
        }
        assert!(self.depth as usize <= STACK_MAX, "within the limit");
        Ok(())
    }

    /// Storage and control values; a place outside them reads 0 and takes nothing, as Windows
    /// lets shipped fonts do.
    fn memory(&mut self, opcode: u8) -> Result<(), HintError> {
        let values = self.value_count as usize;
        match opcode {
            0x42 | 0x44 | 0x70 => {
                let (value, place) = (self.pop()?, self.pop()?);
                let value = if opcode == 0x70 { self.scale(value) } else { value };
                let place = usize::try_from(place).ok();
                let slot = if opcode == 0x42 {
                    place.and_then(|p| self.storage.get_mut(p))
                } else {
                    place.and_then(|p| self.values[..values].get_mut(p))
                };
                if let Some(slot) = slot {
                    *slot = value;
                }
            }
            0x43 | 0x45 => {
                let place = usize::try_from(self.pop()?).ok();
                let kept = if opcode == 0x43 { &self.storage[..] } else { &self.values[..values] };
                let value = place.and_then(|p| kept.get(p)).copied().unwrap_or(0);
                self.push(value)?;
            }
            _ => {
                let pairs = self.pop()?;
                for _ in 0..pairs.clamp(0, i32::from(u16::MAX)) {
                    let (place, exception) = (self.pop()?, self.pop()?);
                    let Some(moved) = self.exception(exception, u32::from(opcode - 0x73)) else {
                        continue;
                    };
                    let slot = usize::try_from(place).ok();
                    if let Some(value) = slot.and_then(|p| self.values[..values].get_mut(p)) {
                        *value = value.saturating_add(moved);
                    }
                }
            }
        }
        assert!(values <= self.values.len(), "the font's own values");
        assert!(self.storage.len() == STORAGE_MAX, "places to store");
        Ok(())
    }

    /// A delta instruction's exception for the size now, as a distance: its high half the size
    /// past the base (and `range` sixteens), its low half how many steps.
    pub(super) fn exception(&self, exception: i32, range: u32) -> Option<i32> {
        let past = (exception >> 4) & 15;
        let wanted = self.state.delta_base + past + i32::try_from(range * 16).unwrap_or(0);
        if i64::from(wanted) != i64::from(self.size) {
            return None;
        }
        let step = (exception & 15) - 8;
        let step = if step >= 0 { step + 1 } else { step };
        assert!(step != 0 && step.abs() <= 8, "eight steps each way");
        Some(step * (1 << (6 - self.state.delta_shift.clamp(0, 6))))
    }

    /// What the programs ask of the machine they run on, and `INSTCTRL`.
    fn surroundings(&mut self, opcode: u8, font_wide: bool) -> Result<(), HintError> {
        match opcode {
            0x4b | 0x4c => self.push(i32::try_from(self.size).unwrap_or(0))?,
            0x88 => {
                let asked = self.pop()?;
                // The version bit: what GDI's rasterizer has answered since ClearType.
                let mut answer = if asked & 1 != 0 { VERSION } else { 0 };
                if asked & 0x20 != 0 && self.look == Look::Grey {
                    answer |= 0x1000;
                }
                // ClearType, with the widths black and white text has.
                if let Look::ClearType { smooth } = self.look {
                    answer |= (asked & 0xc0) << 7;
                    if smooth {
                        answer |= (asked & 0x800) << 7;
                    }
                }
                self.push(answer)?;
            }
            _ => {
                let (selector, value) = (self.pop()?, self.pop()?);
                if font_wide {
                    match selector {
                        1 => self.state.inhibited = value & 1 != 0,
                        2 => self.state.defaults = value & 2 != 0,
                        _ => {}
                    }
                }
            }
        }
        assert!(self.size > 0, "a size to answer with");
        Ok(())
    }

    fn calculate(&mut self, opcode: u8) -> Result<(), HintError> {
        let last = self.pop()?;
        let alone = match opcode {
            0x56 | 0x57 => {
                let odd = self.state.round.apply(last) / PIXEL % 2 != 0;
                Some(i32::from(odd == (opcode == 0x56)))
            }
            0x5c => Some(i32::from(last == 0)),
            0x64 => Some(last.saturating_abs()),
            0x65 => Some(last.saturating_neg()),
            0x66 => Some(last & -PIXEL),
            0x67 => Some(last.saturating_add(PIXEL - 1) & -PIXEL),
            0x68..=0x6b => Some(self.state.round.apply(last)),
            0x6c..=0x6f => Some(last),
            _ => None,
        };
        if let Some(value) = alone {
            return self.push(value);
        }
        let first = self.pop()?;
        let truth = |t: bool| i32::from(t);
        let value = match opcode {
            0x50 => truth(first < last),
            0x51 => truth(first <= last),
            0x52 => truth(first > last),
            0x53 => truth(first >= last),
            0x54 => truth(first == last),
            0x55 => truth(first != last),
            0x5a => truth(first != 0 && last != 0),
            0x5b => truth(first != 0 || last != 0),
            0x60 => first.saturating_add(last),
            0x61 => first.saturating_sub(last),
            0x62 if last == 0 => return Err(HintError::Flow),
            // A quotient is cut, a product rounded.
            0x62 => narrow(i64::from(first) * i64::from(PIXEL) / i64::from(last)),
            0x63 => scaled(first, last, PIXEL),
            0x8b => first.max(last),
            _ => first.min(last),
        };
        assert!(self.depth as usize <= STACK_MAX, "within the limit");
        self.push(value)
    }

    /// Point `index` of `zone`: of the twilight zone, or of the part of the glyph a program runs
    /// over.
    pub(super) fn point(&self, zone: u8, index: i32) -> Option<&Point> {
        let index = u32::try_from(index).ok()?;
        assert!(zone < 2, "two zones");
        assert!((self.first + self.count) as usize <= self.points.len(), "inside the glyph");
        if zone == 0 {
            return self.twilight.get(index as usize);
        }
        (index < self.count).then(|| &self.points[(self.first + index) as usize])
    }

    pub(super) fn point_mut(&mut self, zone: u8, index: i32) -> Option<&mut Point> {
        let index = u32::try_from(index).ok()?;
        assert!(zone < 2, "two zones");
        assert!(self.twilight.len() == TWILIGHT_MAX, "the whole zone");
        if zone == 0 {
            return self.twilight.get_mut(index as usize);
        }
        (index < self.count).then(|| &mut self.points[(self.first + index) as usize])
    }
}

/// `vector`, or the one a quarter turn to its left.
pub(super) fn turned(vector: [i32; 2], quarter: bool) -> [i32; 2] {
    let made = if quarter { [-vector[1], vector[0]] } else { vector };
    assert!(made != [0, 0], "a direction");
    assert!(made[0].abs() <= ONE && made[1].abs() <= ONE, "still a unit's");
    made
}

/// What `GETINFO` says the rasterizer's version is: Windows has answered 40 since version 8.
const VERSION: i32 = 40;
