//! Whether a tile of the ground lies in a unit's weapon range
//! (`EEComplexUnit::IsLocationInWeaponRange` 005f0e42, read from the disassembly), which the
//! attack-ground goal (LocationInWeaponRange 2054, `EEUGAttackGround::GetDestination` 0060a8eb)
//! and the triggers' nearness by weapon range (005b5af3) ask.
//!
//! - **A melee class** (`class+0x61a`) reaches its own tile and the tiles round its footprint,
//!   sides and corners (class slot 30, `IsTileOnOrBesideFootprint_005ecc45`), but not the other
//!   tiles under it.
//! - **A lobbed weapon** (a projectile of unit class 9 or 11) reaches where an arc does
//!   (`SolveProjectileTrajectory_0062cbb3`) from the unit's position to the tile's whole
//!   coordinates, its low corner, at the tile's stored lowest height (`RTSTile+0x10`); unless
//!   its class may shoot high (`stats+0x15c`), only with a clear line of fire to the tile
//!   (`IsLineOfFireClearToLocation_00637d65`, `crate::line_of_fire`: walls alone block it).
//! - **Any other** reaches when the squared distance from the unit's position to the tile's
//!   whole coordinates (`UnitDistanceSquaredToTile_004446ae`: `fld`, `fisub`, on the stack) is
//!   at most the range squared.
//!
//! **[port]**: a lobbed projectile without a gravity or a range has no arc to solve and is
//! measured as the others are; the data has none.

use crate::classes::Class;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The unit classes of the projectiles that fly an arc (`class+0x4b4`): arrows and shells, and
/// the dropped bombs.
const LOBBED_CLASSES: [i32; 2] = [9, 11];

/// Whether `tile` is the `anchor` tile or on the ring round the `size` square at it
/// (005ecc45: the own tile, `EEGetSquareRingOfSize` 00630c3b, `EEGetCornerTiles`).
fn beside((x, y): (u32, u32), (ax, ay): (u32, u32), size: u32) -> bool {
    assert!(size >= 1, "a footprint");
    let (dx, dy) = (i64::from(x) - i64::from(ax), i64::from(y) - i64::from(ay));
    let across = -1..=i64::from(size);
    let within = across.contains(&dx) && across.contains(&dy);
    let edge = |d: i64| d == -1 || d == i64::from(size);
    let held = (dx, dy) == (0, 0) || within && (edge(dx) || edge(dy));
    assert!(!held || within, "near the footprint");
    held
}

impl World<'_> {
    /// Whether the ground at tile `point` is in unit `index`'s weapon range (005f0e42).
    pub(crate) fn ground_in_range(&self, index: u32, point: (u16, u16)) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        let tile = (u32::from(point.0), u32::from(point.1));
        assert!(class.range >= 0.0, "a range is never negative");
        if class.melee {
            return beside(tile, self.anchor_tile(&unit), class.tile_size.max(1));
        }
        let projectile = usize::try_from(class.projectile).ok().filter(|p| *p > 0);
        let lobbed = projectile
            .and_then(|p| self.rules.classes.get(p))
            .filter(|p| LOBBED_CLASSES.contains(&p.unit_class) && p.acceleration > 0.0)
            .filter(|p| {
                class.range > 0.0 && crate::shots::class_launch_speed(p, class.range) > 0.0
            });
        if let Some(shell) = lobbed {
            return self.arc_reaches(&unit, shell, tile)
                && (class.shoots_high || !self.ground_line_of_fire(&unit, tile).blocked);
        }
        let (dx, dy) =
            (X87::load(unit.x) - f32::from(point.0), X87::load(unit.y) - f32::from(point.1));
        let squared = dx * dx + dy * dy;
        assert!(squared >= 0.0, "a squared distance");
        X87::load(class.range) * class.range >= squared
    }

    /// Whether `unit`'s projectile of class `shell` has an arc to `tile`'s low corner at the
    /// tile's lowest height (0062cbb3's answer, not its angle). Straight up there is one.
    fn arc_reaches(&self, unit: &Unit, shell: &Class, tile: (u32, u32)) -> bool {
        let range = self.class_of(unit).range;
        let speed = crate::shots::class_launch_speed(shell, range);
        assert!(speed > 0.0, "a thrown shot");
        assert!(tile.0 < 1 << 16 && tile.1 < 1 << 16, "a tile");
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map at most 512 wide")]
        let to = (tile.0 as f32, tile.1 as f32);
        let side = self.map().side();
        let on_map = tile.0 < side && tile.1 < side;
        let height = if on_map { self.map().lowest(tile.0, tile.1) } else { 0.0 };
        let rise = X87::load(height) - unit.z;
        let distance = crate::motion::waypoint_distance((unit.x, unit.y), to);
        crate::shots::launch_angle(shell.acceleration, speed, distance, rise, false).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::beside;
    use crate::world::tests::Fixture;

    /// The tiles beside a footprint: a unit's own tile and the eight round it; for a square of
    /// three its anchor and the sixteen round it, but no other tile under it.
    #[test]
    fn melee_reaches_the_ring_round_its_footprint() {
        let count = |size: u32| {
            (0..20)
                .flat_map(|x| (0..20).map(move |y| (x, y)))
                .filter(|t| beside(*t, (8, 8), size))
                .count()
        };
        assert_eq!(count(1), 9, "its tile and eight round it");
        assert_eq!(count(3), 17, "its anchor and sixteen round it");
        assert!(beside((7, 11), (8, 8), 3), "a corner");
        assert!(!beside((9, 9), (8, 8), 3), "under it");
        assert!(!beside((6, 8), (8, 8), 3), "two away");
    }

    /// The ground in range counts from the unit's position to the tile's whole coordinates: a
    /// fighter of range 3 at (5.9, 5.9) reaches tile (3, 5), 2.9 and 0.9 from it, and not
    /// (2, 5), 3.9 away; a melee fighter only the tiles round it, whatever its range.
    #[test]
    fn the_ground_is_measured_to_its_low_corner() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 3.1;
        fixture.classes[2].range = 3.0;
        fixture.classes[2].melee = true;
        let mut world = fixture.world(3);
        let fighter = world.spawn(1, 1, 5.9, 5.9, None).unwrap();
        let fighter = world.index_of(fighter).unwrap();
        assert!(world.ground_in_range(fighter, (3, 5)), "2.9 and 0.9 off");
        assert!(!world.ground_in_range(fighter, (2, 5)), "3.9 off");
        assert!(world.ground_in_range(fighter, (8, 5)), "2.1 off the other way");
        assert!(!world.ground_in_range(fighter, (9, 6)), "3.1 and 0.1 off");
        let clubman = world.spawn(1, 2, 7.5, 7.5, None).unwrap();
        let clubman = world.index_of(clubman).unwrap();
        assert!(world.ground_in_range(clubman, (8, 8)), "beside it");
        assert!(!world.ground_in_range(clubman, (9, 7)), "two off");
    }
}
