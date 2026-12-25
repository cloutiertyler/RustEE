//! The class factory (`notes/units.md` 5.1): what a unit made in play gets that a unit restored
//! from a scenario or a save does not. Every slot of `EEUnitClass` that makes a unit
//! (`CreateUnitAtTile` 0061ed60 and 0061e7ba, `CreateUnit` 0061eb9d, `CreateUnitAtPoint`
//! 0061e99b) builds a complex unit through `NewComplexUnit_005ea105`, whose
//! `EEComplexUnit::Initialize_005ed24b` runs `Reset` (005ecd26) with its randomize flag set; a
//! file's units are loaded, not made, and draw nothing.
//!
//! - **The draw [sure for the code, likely for the generator].** `Reset` with the flag sets the
//!   unit's bob phase (`+0x220`) to `URandom::Generate() × 2π` (005ece5a) on the synchronized
//!   generator, as `notes/parity.md` 5's patrol points draw it. Simple units (ambient objects
//!   and resources, `unit_class` 0 and 1, other than object 0xdf) are made by
//!   `NewSimpleUnit_00616776` and draw nothing. The phase is read only by the naval hull's bob
//!   (`EEPMNaval::ApplyHullBob` 0054ecf5), the helicopter's hover bob and the airplane's crash;
//!   ships (`crate::hull`) and helicopters (`crate::flight`) keep it; the rest drop it.
//! - **Hit points.** `EEUnitClass::InitializeUnit` (0062113b) sets them from the owner's stats
//!   for the class (`+0x144`), which upgrades raise, not the class's base (`World::kind`).
//! - **The reload and the facing** ([`World::made_fresh`]): `Reset`'s full reload countdown and
//!   `CreateUnitAtTile`'s yaw π for every complex unit but a building.
//!
//! The port's callers that make units: training (`World::place_beside`), foundations
//! (`World::spawn_foundation`), a trigger's create-unit effect and a calamity's object, through
//! [`World::spawn_made`]. What the port still makes differently is listed in `notes/units.md`
//! 5.1.1.

use crate::units::{SpawnError, Unit};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The object every class makes complex (`CreateUnit`'s `class+0x4b8 == 0xdf`).
const ALWAYS_COMPLEX: u16 = 0xdf;
/// Unit classes below this are made simple (`EEUnitClass_cpp_0062188d`'s first argument 0).
const FIRST_COMPLEX_UNIT_CLASS: i32 = 2;
/// The unit classes `CreateUnitAtPoint` (0061e99b) and `CreateUnitAtTile` (0061ed60) never turn:
/// the buildings but class 19, whose own tile form gives yaw 0 and whose point form is the base's.
const UNTURNED: [i32; 4] = [2, 0x18, 0x19, 0x1d];
/// The yaw a complex unit is made with (`CreateUnitAtTile` 0061ed60: `_DAT_00828020`, and the
/// `+0x188` copy `0x40490fdb`), the `f32` nearest π.
const MADE_YAW: f32 = core::f32::consts::PI;
const _: () = assert!(MADE_YAW.to_bits() == 0x4049_0fdb, "the original's word");
/// The animation a projectile flies with, by its place in [`crate::classes::Class::animations`]:
/// the graphic's animation 13, which its `InitializeUnit` starts (`FUN_005efd6d(0xd, -1, 0)`,
/// 00607dae and 00606093). Its `UpdateUnit` (0060811b, 00606302) never calls the class's
/// AdvanceAnimation (slot 47), so the projectile keeps that animation's first frame until it
/// lands; its physical model is that frame's.
pub(crate) const PROJECTILE_ANIMATION: u8 = crate::animation::WALK;
const _: () = assert!(crate::animation::GRAPHIC_INDEX[PROJECTILE_ANIMATION as usize] == 13);

/// Where the centre of a `size`-tile complex unit made at `point` goes
/// (`EEComplexUnit::Initialize_005ed24b`): on by `size · 0.5 − 0.5`.
fn footprint_center(point: (f32, f32), size: u32) -> (f32, f32) {
    assert!((2..=16).contains(&size), "a footprint of more than one tile");
    #[allow(clippy::cast_precision_loss, reason = "a footprint's tiles")]
    let half = size as f32 * 0.5 - 0.5;
    let center = (point.0 + half, point.1 + half);
    assert!(center.0 > point.0 && center.1 > point.1, "toward the far corner");
    center
}

impl World<'_> {
    /// Makes a unit of `class` for `owner` at `(x, y)` as the class factory does: [`World::spawn`]
    /// with the factory's draw and the owner's hit points.
    pub fn spawn_made(
        &mut self,
        owner: u8,
        class: u16,
        (x, y): (f32, f32),
    ) -> Result<u32, SpawnError> {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let spawned = self.spawn_counted(owner, class, (x, y), None, (true, true));
        assert!(spawned.is_err() || self.unit(*spawned.as_ref().unwrap()).is_some(), "made");
        spawned
    }

    /// As [`World::spawn_made`] while a random map is generated, its ground left as it is
    /// (`World::prepare_ground`), turned to `facing` when one is given, as `CreateUnitAtPoint`
    /// (0061e99b, slot 15) turns a complex unit to its last argument; the unit classes it passes
    /// by ([`UNTURNED`]) and a simple unit (`NewSimpleUnit_00616776` takes no facing) stay as
    /// made.
    ///
    /// The point names the footprint's low tile, not its centre: `Initialize_005ed24b` sets the
    /// tile from it and then moves a complex unit of more than one tile by half its side less a
    /// half. Its height stays the ground's at the point as given (`PointWithTerrainHeight_004c0201`
    /// runs before).
    pub fn spawn_facing(
        &mut self,
        owner: u8,
        class: u16,
        at: (f32, f32),
        facing: Option<f32>,
    ) -> Result<u32, SpawnError> {
        let kind = self.rules.classes.get(usize::from(class)).copied().unwrap_or_default();
        let complex = kind.present && self.made_complex(class);
        let wide = complex && kind.tile_size > 1;
        // A ship is at sea level already (class slot 13, 006063a5).
        let grounded = wide && !crate::units::AFLOAT.contains(&kind.unit_class);
        let center = if wide { footprint_center(at, kind.tile_size) } else { at };
        let id = self.spawn_counted(owner, class, center, None, (true, false))?;
        if let Some(ground) = self.map().height_at(at.0, at.1).filter(|_| grounded) {
            let index = self.index_of(id).expect("just made");
            self.unit_mut(index).z = ground + crate::units::PLACED_LIFT;
        }
        let unit_class = kind.unit_class;
        let turns = complex && !UNTURNED.contains(&unit_class);
        if let Some(facing) = facing.filter(|_| turns) {
            let turned = self.face(id, facing);
            assert!(turned || !facing.is_finite(), "the unit just made");
        }
        assert!(self.unit(id).is_some_and(|u| u.owner == owner), "made for its owner");
        Ok(id)
    }

    /// As [`World::spawn_made`], off the map: `EEUnitClass::CreateUnitAtTile` (0061ed60) on
    /// the unset tile (−10000) adds no half tile and makes the unit there, with the factory's
    /// draws; its `AddUnit` at the tick's end does not activate it (`+0x1c` is −10000), so it
    /// stays off the list, held, as a scenario's units off the map are.
    pub(crate) fn spawn_made_off_map(&mut self, owner: u8, class: u16) -> Result<u32, SpawnError> {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let spawned = self.spawn_as(owner, class, None, None, (None, true, true, true));
        // Slot 48 runs for it too, at the tick's end while one runs (`crate::active`).
        if let (Ok(id), false) = (&spawned, self.added.ticking) {
            self.rally_to_held(owner, *id);
        }
        assert!(spawned.is_err() || self.unit(*spawned.as_ref().unwrap()).is_some_and(|u| u.held));
        spawned
    }

    /// Whether the factory makes a unit of `class` complex (`NewComplexUnit_005ea105`).
    pub fn made_complex(&self, class: u16) -> bool {
        let kind = &self.rules.classes[usize::from(class)];
        let complex = kind.unit_class >= FIRST_COMPLEX_UNIT_CLASS || class == ALWAYS_COMPLEX;
        assert!(kind.present, "a class of the rules");
        assert!(!complex || kind.unit_class >= 0, "a complex unit's unit class");
        complex
    }

    /// The hit points a unit starts with: the owner's for the class when `made`, the class's
    /// base otherwise.
    pub(crate) fn made_hit_points(&self, (owner, class): (u8, u16), made: bool) -> u32 {
        let base = self.rules.classes[usize::from(class)].hit_points;
        let points = if made { self.kind(owner, class).hit_points } else { base };
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(made || points == base, "a restored unit keeps the base");
        points
    }

    /// `Reset`'s randomized bob phase for a complex unit `made` by the factory: one draw from
    /// the synchronized generator, `u · 2π` (`World::draw_bob_phase`). Returns the phase, which
    /// ships (`crate::hull`) and helicopters (`crate::flight`) keep, or `None` with no draw.
    pub(crate) fn reset_drawn(&mut self, class: u16, made: bool) -> Option<f32> {
        if !made || !self.made_complex(class) {
            return None;
        }
        let phase = self.draw_bob_phase();
        assert!((0.0..=core::f32::consts::TAU).contains(&phase), "within a turn");
        assert!(made, "only a made unit draws");
        Some(phase)
    }

    /// The mana regeneration countdown `Reset` (005ecd26) starts a unit with (`+0x2cc`): the
    /// regeneration of the stats it reads at `+0x34`, the owner's for the class (techs and the
    /// civilization included) when the factory `made` it, the class's own for a unit restored
    /// from a file, whose stats the loader has not yet set; 0 for a class that regenerates no
    /// mana, since only the priests' update reads it (`crate::conversion::PRIEST_KINDS`).
    pub(crate) fn reset_mana_countdown(&self, (owner, class): (u8, u16), made: bool) -> i32 {
        let base = &self.rules.classes[usize::from(class)];
        let stats = if made { self.kind(owner, class) } else { base };
        let countdown = if crate::conversion::regenerates_mana(stats) {
            i32::try_from(stats.mana_regeneration).unwrap_or(i32::MAX)
        } else {
            0
        };
        assert!(countdown >= 0, "a countdown, not a debt");
        let regeneration = i32::try_from(base.mana_regeneration).unwrap_or(i32::MAX);
        assert!(
            made || countdown == 0 || countdown == regeneration,
            "a restored unit: the class's"
        );
        countdown
    }

    /// What a complex unit the factory makes starts with beyond a restored one's
    /// (`EEUnitClass::CreateUnitAtTile` 0061ed60 through `Initialize_005ed24b` and `Reset`
    /// 005ecd26, which run once the class and owner are set): the reload countdown full
    /// (`+0x2a0` from the owner's stats `+0x138`, so a new unit waits out a reload before its
    /// first shot), and, unless a building (unit classes 2 and 19 take
    /// `EEUCBuilding::CreateUnitAtTile` 00600d6c's yaw 0, and 24, 25 and 29 are passed by),
    /// the yaw π (`_DAT_00828020`, `SetOrientationYPR(π, pitch, roll)` with the ground's tilts,
    /// which the port reads from the ground as it needs them). A trained unit then faces where
    /// it comes out (`crate::exit_spot`). A simple unit (`NewSimpleUnit_00616776`) gets none of
    /// this.
    pub(crate) fn made_fresh(&self, owner: u8, class: u16, unit: Unit) -> Unit {
        if !self.made_complex(class) {
            return unit;
        }
        let kind = self.kind(owner, class);
        // The countdown itself is set as every unit is built (`World::spawn_as`, in
        // milliseconds as the original keeps it, `crate::ammunition`); a restored one then
        // takes its record's.
        let yaw = if crate::units::is_building(kind) { unit.yaw } else { MADE_YAW };
        let mut fresh = Unit { yaw, ..unit };
        if let Some(tilt) = self.made_tilt(&fresh, kind) {
            (fresh.attitude.pitch, fresh.held_tilt) = (tilt.0, Some(tilt));
        }
        let full = i64::from(kind.reload_milliseconds);
        assert_eq!(i64::from(fresh.reload_milliseconds), full, "a reload waits");
        assert!(fresh.yaw == MADE_YAW || crate::units::is_building(kind), "turned to π");
        fresh
    }

    /// The pitch and roll a new flier or sea animal starts from (0061ed60 at 0061ee95): the
    /// ground's under it along its made facing, for each tilting flag of its class, kept in its
    /// transformation and as its own pitch (`+0x18c`) and roll (`+0x190`), which its model's
    /// first step reads back. Its first choice of which way to turn (`ChooseSteeringOrder`
    /// 005fd12f) sees the tilt too: a bird born with its first waypoint close behind it turns
    /// otherwise when it starts level. `None` for a class that does not tilt, and for a land
    /// unit, whose tilt the port reads from the ground as it needs it.
    fn made_tilt(&self, unit: &Unit, kind: &crate::classes::Class) -> Option<(f32, f32)> {
        let flies = crate::physics::airborne(kind.unit_class)
            || crate::physics::model(kind.unit_class) == crate::physics::Model::Helicopter;
        let own = flies || crate::swimming::swims(kind.unit_class);
        if !own || kind.tilts == (false, false) || unit.off_map.is_some() {
            return None;
        }
        let tilt = self.ground_tilt_at((unit.x, unit.y), MADE_YAW, kind.tilts);
        assert!(kind.tilts.0 || tilt.0 == 0.0, "no pitch without its flag");
        assert!(kind.tilts.1 || tilt.1 == 0.0, "no roll without its flag");
        Some(tilt)
    }

    /// What making a projectile of `class` for `owner` draws from the synchronized generator.
    /// The original makes every projectile a unit through its class's slot 12
    /// (`CreateUnitAtTile`, from `LaunchProjectile_0062028b` and an explosion's `FUN_006238f3`):
    /// `Reset`'s bob phase ([`World::reset_drawn`]), then its `InitializeUnit` (`EEUCProjectile`
    /// 00607dae, `EEUCMissile` 00606093) runs the base one (0062113b), which enters Idle (5000).
    /// Idle's entry (0061ad41), on the attack animation `Reset` leaves it on, picks an idle as a
    /// unit's does: one draw for which of the pair (7 unless the quotient is one half or more and
    /// the class does not shoot high), and one more for where in that animation's loop delay to
    /// start (`FUN_005531c2(0, delay)`). The projectile then starts animation 13 and enters
    /// Advance (10003), so neither pick is ever seen ([`PROJECTILE_ANIMATION`]). A building
    /// class with no attack would skip Idle's pick; no projectile is one. Returns the draws and
    /// the bob phase (0 when none was drawn), which the projectile's record keeps.
    pub(crate) fn projectile_made(&mut self, owner: u8, class: u16) -> (u32, f32) {
        let phase = self.reset_drawn(class, true);
        let idle = self.idle_drawn(owner, class);
        assert!(idle == 0 || idle == 2, "Idle's pick and its delay");
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        (u32::from(phase.is_some()) + idle, phase.unwrap_or(0.0))
    }

    /// The draws of Idle's entry (0061ad41) for a unit of `class` the factory makes for
    /// `owner`, its pick never seen: none for a building with no attack, else which of the
    /// pair, and where in its loop delay to start. Returns the draws.
    fn idle_drawn(&mut self, owner: u8, class: u16) -> u32 {
        let kind = *self.kind(owner, class);
        if crate::units::is_building(&kind) && kind.attack <= 0.0 {
            return 0;
        }
        let drawn = self.random_quotient();
        let high = kind.shoots_high;
        let which = if drawn < 0.5f32 || high {
            crate::animation::IDLE
        } else {
            crate::animation::IDLE_ALTERNATE
        };
        let delay = kind.animations[usize::from(which)].loop_delay_milliseconds;
        let into = self.random_integer(0, delay.min(crate::world::RANDOM_INTEGER_MAX));
        assert!(into <= delay, "inside the delay");
        assert!(which == crate::animation::IDLE || !high, "a high shooter's one idle");
        2
    }

    /// What the class factory spends on a unit the port rebuilds in place, where the original
    /// makes a new one (`ReplaceUnitWithClass_0062f192` and `ChangeUnitOwner_00638670`, both
    /// through `ReplaceUnitForNewOwner_0062f2e5`, which calls the new class's slot 12,
    /// `CreateUnitAtTile` 0061ed60): the bob phase drawn for a complex `class`, then Idle's
    /// entry's draws (`InitializeUnit` 0062113b), whose pick the copy of the old unit's
    /// animation replaces (`EEComplexUnit::CopyFrom` 005e979b), and `owner`'s
    /// next serial, which the world's pending-add drain gives the new unit. The port keeps the
    /// old unit's slot, which takes that serial's id (`World::rebuild_as_new`, its one
    /// caller); the phase is dropped, as the copy from the old unit (the new unit's slot 2) is not
    /// read. Returns whether a draw was made.
    pub(crate) fn rebuilt_in_place(&mut self, owner: u8, class: u16) -> bool {
        let serial = self.serials[usize::from(owner)];
        let drawn = self.reset_drawn(class, true).is_some();
        if drawn {
            self.idle_drawn(owner, class);
        }
        self.reserve_serials(owner, 1);
        assert!(self.serials[usize::from(owner)] >= serial, "a serial spent");
        assert!(drawn == self.made_complex(class), "a complex unit draws once");
        drawn
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// A made citizen (class 2, a complex unit class) draws once more than a spawned one, so
    /// the generator's next draw differs; a restored unit draws nothing. Two runs agree.
    #[test]
    fn a_made_unit_draws_its_bob_phase() {
        let next = |made: bool| {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(7);
            let class = 2;
            assert!(world.made_complex(class) == (world.rules.classes[2].unit_class >= 2));
            if made {
                world.spawn_made(1, class, (5.5, 5.5)).unwrap();
            } else {
                world.spawn(1, class, 5.5, 5.5, None).unwrap();
            }
            world.random_fraction()
        };
        assert_eq!(next(true), next(true), "two runs agree");
        assert_eq!(next(false), next(false), "two runs agree");
        let mut fixture = Fixture::new();
        let world = fixture.world(7);
        if world.made_complex(2) {
            assert_ne!(next(true), next(false), "one draw more");
        }
    }

    /// A projectile made for a shot draws three times from the synchronized generator, as the
    /// factory's unit does: `Reset`'s bob phase, then Idle's pick and its loop delay start
    /// (00607dae through 0062113b and 0061ad41). Replaying three draws from the state before
    /// gives the state after.
    #[test]
    fn a_made_projectile_draws_three_times() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 9;
        fixture.classes[2].attack = 1.0;
        let mut world = fixture.world(7);
        let before = world.random_state();
        assert_eq!(world.projectile_made(1, 2).0, 3, "the bob phase and Idle's two");
        let mut replay = rts_engine::random::Random::with_state(before);
        (0..3).for_each(|_| {
            let _ = replay.generate();
        });
        assert_eq!(world.random_state(), replay.state(), "three draws");
    }
}
