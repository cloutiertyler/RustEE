//! The class path hook (`EEUnitClass` slot 3, `notes/movement.md` 2.5.2): before a delivered
//! path becomes a unit's waypoints (`EEComplexUnit::PushPathWaypoints` 005ee4e6), the unit's
//! class sees it with the delivery's flag, 1 for a full search's (`InstallDeliveredPath_004a2b29`,
//! after `AppendWaypoints` or `JoinPaths`) and 0 for the bounded search's (`FUN_004a32c0`).
//!
//! The base slot (0060564f) does nothing; the overrides, read from the vtables:
//!
//! - **Thinning** (`EEUCSubmergedNaval` and `EEUCNavalPriest` 006070b8, `EEUCNavalCitizen`
//!   00606e01): with the flag set, the path keeps its goal, its start and every point whose
//!   place counted from the goal is a multiple of `k = round(inner collision sphere)` (fistp,
//!   ties to even); the citizen's override holds `k` at 1 and above, so every fishing boat in
//!   the data (spheres 0.1 to 0.9) keeps its path whole. Submarines (1.5 to 2.5) keep every
//!   other point.
//! - **Sea animals** (`EEUCSeaAnimal::SetPathHeights_006083b2`): whatever the flag, a swimming
//!   height for each point from the start to the goal, with two draws from the synchronized
//!   generator for each and, for the Dolphin (object 0x295), a third on each point between the
//!   start and the goal (`URandom::Generate` below 0.35 dives). Each point keeps its height as
//!   its waypoint's (`Unit::waypoint_heights`), which the swim follows (`crate::swimming`).
//! - **Ships** (`EEUCNaval`, `EEUCNavalTransport` 006072cc → `FUN_006291a0`): with the flag
//!   set, the open-water smoothing that drops waypoints where no unit is near and the way from
//!   the last kept point is clear (`crate::smoothing`).

use crate::world::World;
use rts_engine::scalar::X87;

/// The unit classes (`dbobjects` 0x120) whose classes thin a full search's path: submarines
/// (`EEUCSubmergedNaval`), naval priests (`EEUCNavalPriest`) and fishing boats
/// (`EEUCNavalCitizen`).
const SUBMARINE: i32 = 10;
const NAVAL_PRIEST: i32 = 14;
const NAVAL_CITIZEN: i32 = 22;
/// The sea animals' unit class (`EEUCSeaAnimal`, vtable 00832354).
const SEA_ANIMAL: i32 = 27;
/// Ships (`EEUCNaval`) and naval transports (`EEUCNavalTransport`), which smooth a full
/// search's path.
const SHIP: i32 = 4;
const NAVAL_TRANSPORT: i32 = 18;
/// The Dolphin (`class+0x4b8` 0x295), the sea animal that dives.
const DOLPHIN: u16 = 0x295;
/// The dive's chance (`DAT_008254d4`) and the share of the depth a dive goes to
/// (`DAT_008254d8`, `DAT_00825aa0`); a cruise's share (`DAT_008254f0`, `DAT_00831958`) and
/// the highest a cruise swims (`DAT_00831954`).
const DIVE_CHANCE: f32 = f32::from_bits(0x3eb3_3333);
const DIVE_SHARE: (f32, f32) = (f32::from_bits(0x3ee6_6666), f32::from_bits(0x3f59_999a));
const CRUISE_SHARE: (f32, f32) = (f32::from_bits(0x3dcc_cccd), f32::from_bits(0x3f4f_5c29));
const CRUISE_TOP: f32 = f32::from_bits(0xbf19_999a);
/// The step toward the chosen depth (`DAT_008254ec` to `DAT_0082bc0c` for the Dolphin, to
/// `DAT_00831950` for the rest) and the highest each swims after it (`DAT_00830068`,
/// `DAT_00831954`); every point stays above the bed by `DAT_0083194c`.
const STEP_LOW: f32 = f32::from_bits(0x3e4c_cccd);
const DOLPHIN_STEP_HIGH: f32 = f32::from_bits(0x3f99_999a);
const STEP_HIGH: f32 = f32::from_bits(0x3ef5_c28f);
const DOLPHIN_TOP: f32 = f32::from_bits(0xbdcc_cccd);
const BED_CLEARANCE: f32 = f32::from_bits(0x3db8_51ec);
const _: () = assert!(DIVE_CHANCE > 0.0 && DIVE_CHANCE < 1.0, "a chance");
const _: () = assert!(CRUISE_TOP < 0.0 && DOLPHIN_TOP < 0.0, "below the surface");
const _: () = assert!(STEP_LOW < STEP_HIGH && STEP_HIGH < DOLPHIN_STEP_HIGH);

/// What a class's slot 3 does to a delivered path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hook {
    None,
    /// Thinning; `true` holds the step at 1 and above (the citizen's override).
    Thin(bool),
    SeaAnimal,
    Ship,
}

/// The hook of `unit_class`, as the class factory (`CreateUnitClassesFromDatabase_0062188d`)
/// gives each its vtable.
const fn hook_of(unit_class: i32) -> Hook {
    match unit_class {
        SUBMARINE | NAVAL_PRIEST => Hook::Thin(false),
        NAVAL_CITIZEN => Hook::Thin(true),
        SEA_ANIMAL => Hook::SeaAnimal,
        SHIP | NAVAL_TRANSPORT => Hook::Ship,
        _ => Hook::None,
    }
}

/// The step a thinning class keeps points at: `fistp` of the inner collision sphere (ties to
/// even), held at 1 and above when `held`. Without the hold a step of 0 would divide by zero
/// in the original (no class of the data has one); the port holds it at 1 too **[port]**.
fn thinning_step(sphere: f32, held: bool) -> u32 {
    let rounded = X87::load(sphere).round();
    let step = u32::try_from(rounded.max(1)).expect("positive");
    assert!(step >= 1, "a step that divides");
    assert!(!held || rounded >= 1 || step == 1, "the citizen's hold");
    step
}

/// Thins `tiles` (start first), and their `points`, in place, keeping the start, the goal and
/// every point whose place from the goal is a multiple of `step`; returns how many are kept.
fn thin(tiles: &mut [(u32, u32)], points: &mut [[f32; 3]], step: u32) -> usize {
    assert!(step >= 1, "a step that divides");
    let count = tiles.len();
    let mut kept = 0usize;
    for at in 0..count {
        let from_goal = u32::try_from(count - 1 - at).expect("a short path");
        if at == 0 || from_goal == 0 || from_goal % step == 0 {
            (tiles[kept], points[kept]) = (tiles[at], points[at]);
            kept += 1;
        }
    }
    assert!(kept <= count, "thinning only drops");
    assert!(count < 2 || kept >= 2, "the start and the goal stay");
    kept
}

impl World<'_> {
    /// Unit `index`'s class sees the path `tiles` (start first) a delivery hands it, `full`
    /// for a full search's (slot 3, 005ee4e6); returns how many of the tiles it keeps, at the
    /// front of `tiles`, and their points at the front of `points`, a sea animal's raised to
    /// its swimming height.
    pub(crate) fn class_path_hook(
        &mut self,
        index: u32,
        tiles: &mut [(u32, u32)],
        points: &mut [[f32; 3]],
        full: bool,
    ) -> usize {
        assert!(points.len() >= tiles.len(), "a point for each tile");
        let unit = self.units()[crate::map::index(index)];
        let (unit_class, sphere) = {
            let class = self.class_of(&unit);
            (class.unit_class, class.inner_collision_sphere)
        };
        let count = tiles.len();
        let kept = match hook_of(unit_class) {
            Hook::None => count,
            Hook::Thin(_) | Hook::Ship if !full => count,
            Hook::Ship => self.smooth_ship_path(index, tiles, points),
            Hook::Thin(held) => thin(tiles, points, thinning_step(sphere, held)),
            Hook::SeaAnimal => {
                self.swimming_heights(unit.class == DOLPHIN, unit.z, &mut points[..count]);
                count
            }
        };
        assert!(kept <= count, "a hook only drops points");
        assert!(count == 0 || kept > 0, "a path keeps a point");
        kept
    }

    /// `EEUCSeaAnimal::SetPathHeights_006083b2`, read from the disassembly: from the start to
    /// the goal, each point's height from the ground under it (`GetMeshZ`) and the
    /// height before it (`z` first, the unit's `+0x15c`). A dolphin past the start and short
    /// of the goal may dive (one draw below 0.35) to a share of the depth from `U(0.45, 0.85)`;
    /// any other point aims at `U(0.1, 0.81)` of it, no higher than -0.6. The height then steps
    /// toward the aim by `U(0.2, 1.2)` for a dolphin (no higher than -0.1) or `U(0.2, 0.48)`
    /// (no higher than -0.6), and stays 0.09 above the ground.
    fn swimming_heights(&mut self, dolphin: bool, z: f32, points: &mut [[f32; 3]]) {
        let count = points.len();
        let mut height = z;
        for (at, point) in points.iter_mut().enumerate() {
            let ground = self.map().height_at(point[0], point[1]).unwrap_or(0.0);
            let between = at != 0 && at + 1 != count;
            let dives = dolphin && between && self.random_quotient() < DIVE_CHANCE;
            let aim = if dives {
                (self.random_range_unrounded(DIVE_SHARE.0, DIVE_SHARE.1) * ground).store()
            } else {
                let aim =
                    (self.random_range_unrounded(CRUISE_SHARE.0, CRUISE_SHARE.1) * ground).store();
                if CRUISE_TOP < aim { CRUISE_TOP } else { aim }
            };
            let (step_high, top) =
                if dolphin { (DOLPHIN_STEP_HIGH, DOLPHIN_TOP) } else { (STEP_HIGH, CRUISE_TOP) };
            let step = self.random_range_unrounded(STEP_LOW, step_high);
            height = if height < aim { (step + height).store() } else { (height - step).store() };
            if top < height {
                height = top;
            }
            let bed = X87::load(ground) + BED_CLEARANCE;
            if bed >= height {
                height = bed.store();
            }
            point[2] = height;
        }
        assert!(height.is_finite(), "a height");
        assert!(count <= crate::paths::PATH_TILES, "a delivered path's tiles");
    }
}

#[cfg(test)]
mod tests {
    //! The hooks on paths of known shape: thinning keeps the ends and every `k`-th point from
    //! the goal, the step rounds as fistp does, and a sea animal's path takes the original's
    //! draws, in its order, from a generator copied before the hook.
    use super::{Hook, hook_of, thin, thinning_step};
    use rts_engine::random::Random;

    #[test]
    fn thinning_keeps_the_ends_and_every_step_from_the_goal() {
        let mut tiles: [(u32, u32); 6] = core::array::from_fn(|i| (u32::try_from(i).unwrap(), 0));
        let mut points = [0.5, 1.5, 2.5, 3.25, 4.5, 5.5].map(|x| [x, 0.5, 0.0]);
        let kept = thin(&mut tiles, &mut points, 2);
        // From the goal (5) back: 5, 3, 1 by the step, and the start 0.
        assert_eq!(&tiles[..kept], &[(0, 0), (1, 0), (3, 0), (5, 0)]);
        let xs = [0, 1, 2, 3].map(|at| points[at][0]);
        assert_eq!(xs, [0.5, 1.5, 3.25, 5.5], "each keeps its own point");
        let mut tiles: [(u32, u32); 5] = core::array::from_fn(|i| (u32::try_from(i).unwrap(), 0));
        assert_eq!(thin(&mut tiles, &mut points[..5], 1), 5, "a step of 1 keeps the path whole");
        assert_eq!(thinning_step(2.5, false), 2, "ties to even");
        assert_eq!(thinning_step(1.5, false), 2, "ties to even");
        assert_eq!(thinning_step(0.5, true), 1, "the citizen's hold");
        assert_eq!(thinning_step(0.9, true), 1);
        assert_eq!(hook_of(10), Hook::Thin(false), "submarines");
        assert_eq!(hook_of(22), Hook::Thin(true), "fishing boats");
        assert_eq!(hook_of(27), Hook::SeaAnimal);
        assert_eq!((hook_of(4), hook_of(18)), (Hook::Ship, Hook::Ship), "ships smooth");
    }

    #[test]
    fn a_sea_animals_path_takes_two_draws_a_point_and_a_dolphin_one_more_between() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        let shark = u16::try_from(fixture.classes.len()).unwrap();
        let mut class = fixture.classes[1];
        class.unit_class = 27;
        fixture.classes.push(class);
        let mut world = fixture.world(3);
        let id = world.spawn(1, shark, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut tiles = [(4, 4), (5, 4), (6, 4), (7, 4)];
        let mut copy = Random::with_state(world.random_state());
        let centres = [4.5, 5.5, 6.5, 7.5].map(|x| [x, 4.5, 0.0]);
        let mut kept = centres;
        assert_eq!(world.class_path_hook(index, &mut tiles, &mut kept, false), 4, "kept whole");
        assert!(kept.iter().all(|p| p[2] == super::BED_CLEARANCE), "each point's height kept");
        for _ in 0..8 {
            copy.generate();
        }
        assert_eq!(world.random_state(), copy.state(), "two draws for each of four points");
        // A dolphin draws its dive chance on the two points between the start and the goal.
        let mut heights = centres;
        world.swimming_heights(true, -1.0, &mut heights);
        for _ in 0..10 {
            copy.generate();
        }
        assert_eq!(world.random_state(), copy.state(), "ten draws for a dolphin's four points");
        // Flat land at height 0: every point stays 0.09 above it.
        assert!(heights.iter().all(|p| p[2] == super::BED_CLEARANCE), "above the bed");
    }
}
