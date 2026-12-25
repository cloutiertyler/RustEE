//! A ship's hull bob (`notes/movement.md` 6.1): every naval physics action ends in
//! `EEPMNaval::ApplyHullBob` (0054ecf5, the model's slot 2), so the bob's phase moves on every
//! tick a ship's physics runs, under way or lying still.
//!
//! - **Who bobs.** The classes on the naval model (`crate::physics::Model::Naval`). Their
//!   movement (`EEPMNaval::UpdateMovement` 0054eb00) bobs only with a waypoint ahead, as it does
//!   nothing else without one; their turn toward a target (`TurnTowardTarget` 0054ee13), their
//!   stop (`UpdateStop` 00550008) and their turn to a facing (`TurnToFacing` 005501e0) always
//!   bob.
//! - **The bob.** The phase (`u+0x220`) moves by the step's milliseconds (`EEPhysics+0x98`)
//!   times π/2000 (`DAT_0082d090`) and loses 2π (`DAT_00828018`) while above π
//!   (`DAT_00828020`). With `f = (UMCos(π/2 − phase) + 1)·0.5`, stored, the hull's height is
//!   `−bob·f` (class `+0x48c`), set outright: the naval step puts a ship's point at height 0
//!   (`notes/movement.md` 6.1), and the pitch is `(f − 0.5)·bob pitch` (class `+0x490`), each
//!   product on the stack, stored. The yaw is kept. The height counts: combat's elevation
//!   bonus and a shot's source read it.
//!
//! - **The yaw.** The bob reads the yaw back from the transformation (`UMArcTan2` of its forward
//!   column) before it rebuilds it with the new pitch, and through the engine's tables that is
//!   seldom the yaw set. The physics action before it commits a level orientation (pitch 0,
//!   [`World::commit_level`]); a ship at rest
//!   (`UpdateStop` with no speed and no yaw rate) is levelled by slot 17
//!   (`EEPMNaval::RemoveBob` 0054ff76), which reads the yaw back through the old pitch first.

use crate::physics::Model;
use crate::scalar::{HALF_PI, PI, X87, cos};
use crate::world::World;

/// How far the bob's phase moves per game millisecond (`DAT_0082d090`, π/2000).
const BOB_RATE: f32 = f32::from_bits(0x3acd_e32f);
/// One turn, as the bob wraps its phase (`DAT_00828018`).
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
/// The wraps a phase can need: a saved or drawn phase is within a turn or two of `(−π, π]`.
const WRAPS_MAX: u32 = 64;
const _: () = assert!(BOB_RATE > 0.0 && BOB_RATE < 0.01 && TWO_PI > PI);

/// A bob's phase moved on by a step of `milliseconds`, and the sine its height takes there
/// (0054ed57 to 0054eda8 for a ship, 0054c48d to 0054c4d7 for a helicopter). The sum and its
/// wraps stay on the stack: the phase is kept from it by one store (`fst`), and the sine's
/// argument `π/2 − phase` is taken from it unrounded and stored on its own. A phase drawn past π
/// wraps to a smaller number, whose last bits a sum rounded before the wrap would lose.
pub(crate) fn bob_moved(phase: f32, milliseconds: f32) -> (f32, f32) {
    assert!(phase.is_finite() && milliseconds >= 0.0, "a phase and a step");
    let mut moved = X87::load(milliseconds) * BOB_RATE + phase;
    for _ in 0..WRAPS_MAX {
        if moved <= PI {
            break;
        }
        moved = moved - TWO_PI;
    }
    let kept = moved.store();
    assert!(kept <= PI, "the phase wraps past π");
    (kept, cos((X87::load(HALF_PI) - moved).store()))
}

/// The pitch a hull shows at `sine` of its bob's phase: `(f − 0.5)·bob_pitch`, with
/// `f = (sine + 1)·0.5` stored first, and that `f`. A saved ship keeps the phase, and its pitch
/// nowhere but in its transformation.
pub(crate) fn bobbed_pitch(sine: f32, bob_pitch: f32) -> (f32, f32) {
    let share = ((X87::load(sine) + 1.0) * 0.5).store();
    let pitch = ((X87::load(share) - 0.5) * bob_pitch).store();
    assert!((0.0..=1.0).contains(&share), "a share of the bob");
    assert!(pitch.abs() <= bob_pitch.abs(), "within its swing");
    (share, pitch)
}

impl World<'_> {
    /// The hull bob of ship `index` after its physics action (`EEPMNaval::ApplyHullBob`
    /// 0054ecf5); see the module's description. Anything not on the naval model is left alone.
    pub(crate) fn hull_bob(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        if crate::physics::model(class.unit_class) != Model::Naval {
            return;
        }
        let (bob, bob_pitch) = (class.flight.bob, class.flight.bob_pitch);
        let step = self.time_step().milliseconds;
        let (phase, sine) = bob_moved(unit.attitude.bob_phase, step);
        let (share, pitch) = bobbed_pitch(sine, bob_pitch);
        let z = -(X87::load(bob) * share).store();
        let read = crate::motion::pitched_heading(unit.yaw, unit.attitude.pitch);
        let yaw = unit.kept_yaw.unwrap_or(read);
        let ship = self.unit_mut(index);
        (ship.z, ship.attitude.pitch, ship.attitude.bob_phase) = (z, pitch, phase);
        (ship.yaw, ship.kept_yaw, ship.file_axes) = (yaw, None, None);
        assert!(phase <= PI, "the phase wraps past π");
        assert!((0.0..=1.0).contains(&share), "a share of the bob");
        self.settle_tile(index);
    }

    /// A ship's bob, laid on or taken off, commits its transformation
    /// (`CommitTransformation_005f043b`), moving or not: a carrier made anew, which stood apart
    /// from its tile (`World::stands_apart`), is then on the one its place lies in.
    fn settle_tile(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        if unit.off_map.is_none() {
            return;
        }
        assert!(!unit.held, "a ship at sea");
        let (x, y) = (unit.x, unit.y);
        self.relocate_far(index, x, y);
        assert!(self.units()[crate::map::index(index)].off_map.is_none(), "on its own tile");
    }

    /// A ship's physics action has committed a level orientation (`SetOrientationYPR(yaw, 0,
    /// 0)`), so what reads its yaw back next, its bob, reads it through no pitch. Other models
    /// keep their attitude.
    pub(crate) fn commit_level(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.yaw.is_finite(), "a yaw");
        if crate::physics::model(self.class_of(unit).unit_class) == Model::Naval {
            self.unit_mut(index).attitude.pitch = 0.0;
        }
        self.forget_heading(index);
    }

    /// A ship at rest loses its bob (`EEPMNaval::RemoveBob` 0054ff76): its yaw is read back
    /// through the pitch it holds and set level.
    pub(crate) fn remove_bob(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        if crate::physics::model(self.class_of(unit).unit_class) != Model::Naval {
            return;
        }
        let read = crate::motion::pitched_heading(unit.yaw, unit.attitude.pitch);
        let yaw = unit.kept_yaw.unwrap_or(read);
        assert!(yaw.is_finite(), "a yaw");
        let ship = self.unit_mut(index);
        (ship.yaw, ship.kept_yaw, ship.attitude.pitch) = (yaw, None, 0.0);
        ship.file_axes = None;
        self.settle_tile(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classes::Class;
    use crate::world::tests::Fixture;

    /// A fixture with a ship class (unit class 4) that bobs 0.25 deep and pitches by 0.1, and
    /// its class index.
    fn harbour() -> (Fixture, u16) {
        let mut fixture = Fixture::new();
        let flight =
            crate::flight::Build { bob: 0.25, bob_pitch: 0.1, ..crate::flight::Build::default() };
        let ship = Class { unit_class: 4, flight, ..fixture.classes[1] };
        fixture.classes.push(ship);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        (fixture, class)
    }

    /// From a phase, one bob moves it by 50 ms times π/2000 (stored), sets the height to
    /// `−0.25·f` and the pitch to `(f − 0.5)·0.1`, with `f` stored first; past π it wraps.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the x87's stores, as f64 to f32")]
    fn a_bob_moves_the_phase_and_sets_height_and_pitch() {
        let (mut fixture, class) = harbour();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).attitude.bob_phase = 1.0;
        world.hull_bob(index);
        let moved = f64::from(50.0f32) * f64::from(BOB_RATE) + 1.0;
        let phase = moved as f32;
        // The sine from the unrounded phase (0054ed9a).
        let sine = cos((f64::from(HALF_PI) - moved) as f32);
        let share = ((f64::from(sine) + 1.0) * 0.5) as f32;
        let ship = *world.unit(id).unwrap();
        assert_eq!(ship.attitude.bob_phase, phase);
        assert_eq!(ship.z, -((f64::from(0.25f32) * f64::from(share)) as f32));
        assert_eq!(ship.attitude.pitch, ((f64::from(share) - 0.5) * f64::from(0.1f32)) as f32);
        assert!(ship.z < 0.0, "the hull sinks into the water");
        world.unit_mut(index).attitude.bob_phase = PI;
        world.hull_bob(index);
        let wrapped = world.unit(id).unwrap().attitude.bob_phase;
        assert!(wrapped < 0.0 && wrapped > -PI, "wrapped by a turn: {wrapped}");
    }

    /// A phase drawn past π keeps the bits of its unrounded sum through the wrap (0054ed63 to
    /// 0054ed94 store once, at the end): over the phases a birth can draw, many end elsewhere
    /// than a sum rounded before the wrap does, and none by more than that rounding.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the x87's stores, as f64 to f32")]
    fn a_wrapped_phase_is_stored_once() {
        let mut apart = 0u32;
        for step in 0..1000u16 {
            let drawn = 3.2 + f32::from(step) * 0.003;
            let sum = f64::from(50.0f32) * f64::from(BOB_RATE) + f64::from(drawn);
            let (kept, sine) = bob_moved(drawn, 50.0);
            assert_eq!(kept, (sum - f64::from(TWO_PI)) as f32, "from {drawn}");
            let argument = (f64::from(HALF_PI) - (sum - f64::from(TWO_PI))) as f32;
            assert_eq!(sine, cos(argument), "the sine's own argument, from {drawn}");
            let twice = sum as f32 - TWO_PI;
            assert!((twice - kept).abs() < 3.0e-7, "only the rounding");
            apart += u32::from(twice != kept);
        }
        assert!(apart > 100, "a second rounding shows: {apart}");
    }

    /// A ship at rest goes through its transformation twice a tick: slot 17 reads its yaw back
    /// through the pitch it bobbed to and levels it (0054ff76), then the bob reads it back level
    /// (0054ecf5). Through the engine's tables the yaw read back is seldom the one set, so ships
    /// at rest do not keep the yaw they stopped at; a land unit at rest keeps its own.
    #[test]
    fn a_resting_ships_yaw_is_read_back_twice_a_tick() {
        use crate::behavior::physics::Physics;
        use crate::motion::pitched_heading;
        let (mut fixture, class) = harbour();
        let mut world = fixture.world(5);
        let ship = world.spawn(1, class, 4.5, 4.5, None).unwrap();
        let walker = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let [index, beside] = [ship, walker].map(|id| world.index_of(id).unwrap());
        let mut stepped = 0u32;
        for step in 0..200u16 {
            let yaw = -3.0 + f32::from(step) * 0.029_7;
            for at in [index, beside] {
                let unit = world.unit_mut(at);
                unit.action = crate::behavior::action::IDLE;
                (unit.yaw, unit.physics, unit.speed, unit.yaw_rate) =
                    (yaw, Physics::Stand, 0.0, 0.0);
            }
            let pitch = 0.04;
            world.unit_mut(index).attitude.pitch = pitch;
            world.physics_action(index);
            world.physics_action(beside);
            let expected = pitched_heading(pitched_heading(yaw, pitch), 0.0);
            assert_eq!(world.unit(ship).unwrap().yaw, expected, "from {yaw}");
            assert_eq!(world.unit(walker).unwrap().yaw, yaw, "a land unit at rest");
            stepped += u32::from(expected != yaw);
        }
        assert!(stepped > 100, "the tables move most headings: {stepped}");
    }

    /// A ship's record keeps its phase, and its pitch nowhere but in its transformation: the
    /// phase gives the bob's own pitch back, and a level transformation none.
    #[test]
    fn a_loaded_ship_takes_its_pitch_from_its_phase() {
        let (mut fixture, class) = harbour();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).attitude.bob_phase = 0.7;
        world.hull_bob(index);
        let ship = *world.unit(id).unwrap();
        assert_ne!(ship.attitude.pitch, 0.0, "it pitches");
        let (_, sine) = bob_moved(ship.attitude.bob_phase, 0.0);
        let (_, pitch) = bobbed_pitch(sine, 0.1);
        assert_eq!(pitch, ship.attitude.pitch, "the phase's own");
        assert_eq!(bobbed_pitch(0.0, 0.0).1, 0.0, "a class that does not pitch");
    }

    /// A ship the factory makes keeps the phase its `Reset` drew (`u · 2π`), which its bob then
    /// moves on from, Idle's two draws following; a land unit made the same way draws
    /// and keeps its phase too, unread but saved.
    #[test]
    fn a_made_ship_keeps_its_drawn_phase() {
        let (mut fixture, class) = harbour();
        let mut world = fixture.world(5);
        let mut replay = rts_engine::random::Random::with_state(world.random_state());
        let id = world.spawn_made(1, class, (4.5, 4.5)).unwrap();
        let expected = (replay.quotient() * TWO_PI).store();
        assert_eq!(world.unit(id).unwrap().attitude.bob_phase, expected, "the drawn phase");
        let _ = (replay.generate(), replay.generate());
        assert_eq!(world.random_state(), replay.state(), "three draws");
        // A walker keeps its phase too, unread but saved (`EEComplexUnit::Save` 005e6c29).
        let mut replay = rts_engine::random::Random::with_state(world.random_state());
        let walker = world.spawn_made(1, 2, (6.5, 4.5)).unwrap();
        let expected = (replay.quotient() * TWO_PI).store();
        assert_eq!(world.unit(walker).unwrap().attitude.bob_phase, expected, "its phase kept");
    }

    /// A ship is made at sea level, whichever way it is made and however wide: the class slots
    /// 12 and 13 (00607173, 006063a5) of the warships, the naval priests and transports, the
    /// carriers, the fishing boats and the fish give the point height 0. A land unit starts at
    /// its ground's height, and so does a warship restored from a file until its record gives
    /// its own.
    #[test]
    fn a_made_ship_starts_at_sea_level() {
        let afloat = [(4, 1), (4, 2), (14, 1), (18, 1), (21, 1), (22, 1)].map(|c| (c, true));
        // The land priest is one of the walkers (NeoEE, game 98008: a new priest at 0.408248).
        let ashore = [(5, 1), (6, 1), (13, 1)].map(|c| (c, false));
        for ((unit_class, wide), level) in afloat.into_iter().chain(ashore) {
            let (mut fixture, class) = harbour();
            fixture.classes[usize::from(class)].unit_class = unit_class;
            fixture.classes[usize::from(class)].tile_size = wide;
            let mut world = fixture.world(5);
            world.map_mut().set_heights((0, 0), (12, 12), -1.5);
            let at = (4.5, 4.5);
            let made = world.spawn_made(1, class, at).unwrap();
            let facing = world.spawn_facing(1, class, (7.5, 7.5), None).unwrap();
            for id in [made, facing] {
                let z = world.unit(id).unwrap().z;
                assert_eq!(z == 0.0, level, "unit class {unit_class}, {wide} wide: {z}");
            }
            let restored = world.spawn(1, class, 2.5, 4.5, None).unwrap();
            assert_eq!(world.unit(restored).unwrap().z, -1.5, "a file's, from its ground");
        }
    }

    /// A bobbed ship's transformation is `SetOrientationYPR(yaw, pitch, 0)` at its point
    /// (0054ecf5's rebuild), so a point ahead of it (a muzzle, a deck point)
    /// takes the bob's pitch; a land unit's stays level.
    #[test]
    fn a_ships_placement_takes_its_bob() {
        let (mut fixture, class) = harbour();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).attitude.bob_phase = 1.0;
        world.hull_bob(index);
        let ship = *world.unit(id).unwrap();
        assert!(ship.attitude.pitch != 0.0, "a pitch");
        let rows = world.placement(&ship);
        let at = [ship.x, ship.y, ship.z];
        assert_eq!(rows, crate::models::oriented(ship.yaw, ship.attitude.pitch, 0.0, at));
        let ahead = crate::turrets::apply(&rows, [0.0, 1.0, 0.0], true);
        assert_ne!(ahead[2], ship.z, "a point ahead moves with the bow");
        let walker = world.spawn(1, 1, 6.5, 4.5, None).unwrap();
        let level = world.placement(world.unit(walker).unwrap());
        assert_eq!(level[9], 0.0, "no pitch on land");
    }

    /// A land unit has no hull to bob: nothing changes.
    #[test]
    fn land_units_do_not_bob() {
        let (mut fixture, _) = harbour();
        let mut world = fixture.world(5);
        let id = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let before = *world.unit(id).unwrap();
        world.hull_bob(world.index_of(id).unwrap());
        assert_eq!(*world.unit(id).unwrap(), before);
    }
}
