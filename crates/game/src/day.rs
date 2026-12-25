//! The time of day (`notes/triggers.md` 4.8): the sun's position, a fraction of a day kept by the
//! world (`EEWorld+0xb74`, the global `DAT_00918e74`), which advances on each tick while the day
//! cycles (`EEPhysics+0xe0`, `UpdateWindAndSun_00547b6b`). Triggers set it and switch the cycle
//! (game effect kinds 0 and 1) and test the hour it gives (game condition `+0x84`); the view
//! reads it for the fog's colour and the ambient sounds.

use crate::scalar::X87;
use crate::world::World;

/// The sun's position a world starts at (`EEWorld`'s constructor 0052ccc9, `DAT_008254d4`): 0.35,
/// two in the afternoon by the hour test.
pub const SUN_START: f32 = f32::from_bits(0x3eb3_3333);
/// How far the sun moves per game second while the day cycles (`DAT_0082cbcc`, about 1/600: a day
/// of ten game minutes).
const DAY_PER_SECOND: f32 = f32::from_bits(0x3ada_740e);
/// `DAT_008254dc`: the sun wraps to 0 on reaching it.
const DAY: f32 = 1.0;
/// `DAT_00830768`: the hour test's scale, negative so that `_ftol` truncates toward the day's
/// start.
const HOURS_BACK: f32 = -24.0;
/// `DAT_00830790`: an hour, as a fraction of a day (1/24 as an `f32`).
const HOUR: f32 = f32::from_bits(0x3d2a_aaab);

const _: () = assert!(SUN_START > 0.349 && SUN_START < 0.351);
const _: () = assert!(DAY_PER_SECOND > 0.001_666 && DAY_PER_SECOND < 0.001_667);
const _: () = assert!(HOUR > 0.041_666 && HOUR < 0.041_667);

impl World<'_> {
    /// The sun's position, in `0.0..1.0` as the game keeps it.
    pub fn sun(&self) -> f32 {
        assert!(self.sun.is_finite(), "a position, not a malformed number");
        self.sun
    }

    /// Whether the day cycles (`EEPhysics+0xe0`).
    pub fn day_cycles(&self) -> bool {
        assert!(self.sun.is_finite());
        self.day_cycle
    }

    /// Puts the sun at `sun` (`FUN_00531292`, which also relights the scene): a saved game's or
    /// scenario's world chunk (`FUN_0052e7c8` from the game-state record's `+0x4d8`). A number
    /// that is not finite leaves the sun where it was.
    pub fn set_sun(&mut self, sun: f32) {
        if sun.is_finite() {
            self.sun = sun;
        }
        assert!(self.sun.is_finite(), "the sun stays a number");
    }

    /// Starts or stops the day's cycle (game effect kind 1, `+0x138` not 0: 005add33).
    pub(crate) fn set_day_cycle(&mut self, cycles: bool) {
        self.day_cycle = cycles;
        assert_eq!(self.day_cycle, cycles);
    }

    /// Sets the hour (game effect kind 0, 005add76): the sun at `((hour + 18) mod 24) / 24`,
    /// the count loaded whole (`fild qword`), times [`HOUR`], stored as `f32`; so hour 6 is the
    /// day's start.
    pub(crate) fn set_hour(&mut self, hour: u32) {
        let place = hour.wrapping_add(18) % 24;
        self.sun = (X87::load_double(f64::from(place)) * HOUR).store();
        assert!((0.0..DAY).contains(&self.sun), "within the day");
        assert!(place < 24);
    }

    /// One tick of the sun (`UpdateWindAndSun_00547b6b`, before its wind draw): while the day
    /// cycles, the step is the tick's game seconds (`EEPhysics+0x8c`) times [`DAY_PER_SECOND`]
    /// plus the carried remainder `+0x90`, which is always 0 (the step is never negative, so
    /// the remainder is reset to 0 every tick); the sun plus the step, on the stack, wraps to 0
    /// at a whole day and is stored as `f32`.
    pub(crate) fn advance_sun(&mut self) {
        if !self.day_cycle {
            return;
        }
        let step = X87::load(self.step.seconds) * DAY_PER_SECOND + 0.0f32;
        assert!(step >= 0.0f32, "the step is never negative");
        let moved = X87::load(self.sun) + step;
        self.sun = if moved >= DAY { 0.0 } else { moved.store() };
        assert!(self.sun.is_finite() && self.sun < DAY, "within the day");
    }

    /// The hour game conditions test (`FUN_005aa80b` case 6 at 005aabee): the sun times -24,
    /// truncated by `_ftol`, taken from 30 and reduced mod 24 as unsigned words, so
    /// `(6 + ⌊24 × sun⌋) mod 24` for a sun in the day.
    pub fn hour(&self) -> u32 {
        let back = (X87::load(self.sun) * HOURS_BACK).truncate();
        let hour = 30u32.wrapping_sub(u32::from_ne_bytes(back.to_ne_bytes())) % 24;
        assert!(hour < 24, "an hour of the day");
        assert!(self.sun.is_finite());
        hour
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// A world starts at 0.35 of a day, hour 14; setting hour `h` puts the sun at
    /// `((h + 18) mod 24) / 24` and the hour test reads `h` back; the cycle advances a tick's
    /// 0.05 s times about 1/600 and wraps to 0 at a whole day; without it the sun stays.
    #[test]
    fn the_sun_and_the_hour() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        assert_eq!((world.sun(), world.hour()), (super::SUN_START, 14));
        for hour in 0..24 {
            world.set_hour(hour);
            assert_eq!(world.hour(), hour, "hour {hour} reads back");
        }
        world.set_hour(6);
        assert_eq!(world.sun(), 0.0, "six in the morning starts the day");
        world.advance_sun();
        assert_eq!(world.sun(), 0.0, "no cycle, no movement");
        world.set_day_cycle(true);
        world.advance_sun();
        assert!(world.sun() > 0.000_083 && world.sun() < 0.000_084, "{}", world.sun());
        world.set_sun(0.999_95);
        world.advance_sun();
        assert_eq!(world.sun(), 0.0, "a whole day wraps");
        world.set_sun(f32::NAN);
        assert_eq!(world.sun(), 0.0, "a malformed number is ignored");
    }
}
