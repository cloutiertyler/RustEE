//! The weapons fired lately, for the view (`notes/rendering.md` 10.9): the effects the original
//! makes as a unit fires (`UnitFireWeaponOnce_0061e11c`), which the simulation never reads.
//!
//! After it launches the shot or lands the hit, the firing function, when the attacker's
//! animation has weapon mounts (`+0x114 + 4 · animation`, a list whose count it takes first),
//! makes the class's muzzle flash (`class+0x38c`, the record's graphic effect 2) on the attacker
//! (`CreateEffect_004fae07`), and the class's attack effect (`class+0x3c4`, graphic effect 20:
//! the muzzle smoke, the tracers, the tower's shots, a beam) between the attacker and its target
//! (`CreateEffectBetweenUnits_004fb4df`), or toward the aim point when it fires at the ground
//! (`FUN_004fb6d4`). The world keeps the last few strikes as it keeps the flares
//! (`crate::flares`): never saved, hashed or read by the simulation.
//!
//! An explosion object is kept the same way ([`Blast`]): `FUN_006238f3` plays its class's graphic
//! effect 2 as its last act, in the kill itself (`FUN_004fb842` at the point it was made), so the
//! effect is on its way whether or not a frame is drawn before the object lands.

use crate::world::World;

/// The strikes kept for the view: more than a frame's ticks of a large battle fire.
pub const STRIKES_MAX: usize = 512;

/// A weapon fired: the tick, the attacker's id, its target's id (or [`crate::shots::GROUND`]),
/// the point it aimed at, whether its animation has weapon mounts (only then does the original
/// make the effects), and whether it fires over obstacles or high, when the original throws its
/// muzzle smoke toward a point above the target (`class+0x5e9`, or `stats+0x15c` with the
/// unit's `+0x342`, the muzzle smoke's constructor 004df853).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strike {
    pub tick: u32,
    pub attacker: u32,
    pub target: u32,
    pub point: [f32; 3],
    pub mounted: bool,
    pub lofted: bool,
}

/// The blasts kept for the view: more exploding units than die in a frame's ticks.
pub const BLASTS_MAX: usize = 64;

/// An explosion object made (`FUN_006238f3`, `World::explode`): its class and the point it was
/// made at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blast {
    pub class: u16,
    pub at: [f32; 3],
}

/// The last [`STRIKES_MAX`] strikes and [`BLASTS_MAX`] blasts, oldest overwritten first, and how
/// many of each were ever made.
#[derive(Clone, Copy, Debug)]
pub struct Strikes {
    strikes: [Strike; STRIKES_MAX],
    made: u32,
    blasts: [Blast; BLASTS_MAX],
    blasts_made: u32,
}

impl Default for Strikes {
    fn default() -> Strikes {
        let strikes = Strikes {
            strikes: [Strike::default(); STRIKES_MAX],
            made: 0,
            blasts: [Blast::default(); BLASTS_MAX],
            blasts_made: 0,
        };
        assert_eq!(strikes.made, 0, "none made");
        assert!(strikes.strikes.iter().all(|s| !s.mounted), "none kept");
        strikes
    }
}

impl Strikes {
    fn push(&mut self, strike: Strike) {
        let at = crate::map::index(self.made) % STRIKES_MAX;
        self.strikes[at] = strike;
        self.made = self.made.wrapping_add(1);
        assert_eq!(self.strikes[at], strike, "kept");
        assert!(strike.point.iter().all(|v| v.is_finite()), "aimed somewhere");
    }

    /// Keeps an explosion object of `class` made at `at` for the view.
    pub(crate) fn push_blast(&mut self, class: u16, at: [f32; 3]) {
        let slot = crate::map::index(self.blasts_made) % BLASTS_MAX;
        self.blasts[slot] = Blast { class, at };
        self.blasts_made = self.blasts_made.wrapping_add(1);
        assert!(at.iter().all(|v| v.is_finite()), "made somewhere");
        assert!(at[2] > 0.0, "raised above 0 as it is made");
    }
}

impl World<'_> {
    /// The strikes made lately, oldest first, and how many were ever made: a view that keeps
    /// the count it last saw takes the ones after it.
    pub fn fired_weapons(&self) -> (impl Iterator<Item = &Strike>, u32) {
        let made = self.strikes.made;
        let kept = crate::map::index(made).min(STRIKES_MAX);
        let start = if kept < STRIKES_MAX { 0 } else { crate::map::index(made) % STRIKES_MAX };
        assert!(kept <= STRIKES_MAX, "a bounded ring");
        assert!(start < STRIKES_MAX, "a slot of the ring");
        let list = &self.strikes.strikes;
        ((0..kept).map(move |i| &list[(start + i) % STRIKES_MAX]), made)
    }

    /// The explosion objects made lately, oldest first, and how many were ever made, as
    /// [`World::fired_weapons`] gives the strikes.
    pub fn blasts(&self) -> (impl Iterator<Item = &Blast>, u32) {
        let made = self.strikes.blasts_made;
        let kept = crate::map::index(made).min(BLASTS_MAX);
        let start = if kept < BLASTS_MAX { 0 } else { crate::map::index(made) % BLASTS_MAX };
        assert!(kept <= BLASTS_MAX, "a bounded ring");
        assert!(start < BLASTS_MAX, "a slot of the ring");
        let list = &self.strikes.blasts;
        ((0..kept).map(move |i| &list[(start + i) % BLASTS_MAX]), made)
    }

    /// Unit `index` fired at `target` (a unit id or [`crate::shots::GROUND`]), aiming at
    /// `point`: kept for the view, with whether its animation has weapon mounts. Called before
    /// the firing moves the unit on to its next mount.
    pub(crate) fn note_strike(&mut self, index: u32, target: u32, point: [f32; 3]) {
        assert!(index < self.unit_count, "a unit of the table");
        let attacker = self.units[crate::map::index(index)];
        assert!(attacker.alive, "only the living fire");
        let mounted = self.mount_count(&attacker) > 0;
        let class = self.class_of(&attacker);
        let lofted = class.ignores_line_of_fire || (class.shoots_high && attacker.high);
        let tick = self.tick();
        self.strikes.push(Strike { tick, attacker: attacker.id, target, point, mounted, lofted });
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// Each weapon fired is kept for the view, in order, with its target and aim point: a strike
    /// at a unit and one at the ground. Without models no animation has weapon mounts, so none
    /// is marked mounted.
    #[test]
    fn strikes_are_kept_for_the_view() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].reload_milliseconds = 150;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        assert_eq!(world.fired_weapons().1, 0, "nothing fired yet");
        world.strike(a, t);
        world.strike_ground(a, [5.0, 9.0, 0.0]);
        let (kept, made) = world.fired_weapons();
        let kept: std::vec::Vec<_> = kept.copied().collect();
        assert_eq!(made, 2, "two fired");
        assert_eq!((kept[0].attacker, kept[0].target), (archer, target), "at the target");
        assert_eq!(kept[1].target, crate::shots::GROUND, "then at the ground");
        assert_eq!(kept[1].point[..2], [5.0, 9.0], "aimed at the point");
        assert!(kept.iter().all(|s| !s.mounted), "no models, no mounts");
    }
}
