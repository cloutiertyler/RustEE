//! Where a trained unit comes out of its building (`UpdateProduction_00624df8`, read from the
//! disassembly at 00624f66..0062509e, and `FindPlacementNearBuilding_0062e1cf`, which calls the
//! free-spot search `FUN_0062e201` with no unit) **[sure unless marked]**.
//!
//! - **The search** (`crate::free_spot`): round the building's footprint, whose low corner is
//!   its tile (`+0x1c`, `+0x20`) and whose side its class's tile size (`+0x58c`); from ring 1
//!   (`param_9` clear), room measured from that corner; for the owner's `IsHuman` (slot 29)
//!   ring 1 alone with the walls' corners tested, for any other player rings 1 to 5 with
//!   neither wall test (`param_8`, `!IsHuman`); no related areas. So a person's building with
//!   its first ring full waits, and tries again 5000 ms later (`notes/economy.md` 4.3), and a
//!   new unit never comes out on the building's own tiles, which its tile lists refuse.
//! - **No unit** (`param_2` 0): room is measured for the class alone (`FUN_0062bfca` with a null
//!   unit): no object is the mover itself, no group claim is asked, and a closed gate stops it
//!   (`crate::free_spot::NO_MOVER`).
//! - **The rally** (`param_10`): when the building's goal queue holds a goal (`FUN_005e154f`;
//!   queue 2 for a trained class of family 16 from any building but object 0x41, else queue 1),
//!   its destination (goal slot 10) is the point the rings are sorted toward
//!   (`EEGetSortedRingTiles` 0062c443, truncated to a tile by `FUN_006393d3`), and the unit faces
//!   it (`AngleToPoint_0062d528`); with none, the rings go round and the unit faces π. At an
//!   airport (object 0x42) only an attack sorts, toward where its target stands now (`+0x30`,
//!   slot 0x5c); any other goal there leaves the flag clear. A target aboard another unit still
//!   sorts (0062506a asks only that there is one), and stands at (-10000, -10000), where
//!   `TakeUnitOffMap_005ef8a8` put it: the unit comes out on the ring's lowest side and faces
//!   there (NeoEE, hunt air 9021 from its save at 9,500, tick 3,250: 2.3571668, not half a turn).
//! - **Helicopters** (the class's slot 23) come out level (006250c2..0062517c): the spot's
//!   transformation is pitched and rolled with the ground under it, for each tilting flag of the
//!   class (`FUN_0062e201` at 0062e565), and the unit takes only the facing read back from it
//!   (`ConvertToOrientation`), which such a tilt turns a little. Its own pitch starts at 0:
//!   `CreateUnit` (0061eb9d, slot 13) does not keep the ground's as `CreateUnitAtTile`
//!   (0061ed60, slot 12) does.
//! - **Ships** (`class+0x5d4 & 4`) come out where `FindExitPointAroundFootprint_0062d91e` says
//!   (`crate::ship_exit`).
//!
//! The goals' points are `World::rally_point`'s.

use crate::behavior::Target;
use crate::free_spot::{NO_MOVER, Search};
use crate::missiles::OFF_MAP;
use crate::units::Unit;
use crate::world::World;

/// The last ring a person's building tries (`UpdateProduction_00624df8` at 00624f91).
const HUMAN_RINGS: u32 = 1;
/// The last ring any other player's building tries (00624f9f).
const OTHER_RINGS: u32 = 5;
/// The airport (object 0x42), whose rally point comes from the goal's unit.
const AIRPORT: u16 = 0x42;
/// The yaw of the transformation `FUN_0062e201` answers when nothing sorts the rings (its
/// `local_20`): a unit comes out with it when there is no rally, and so does a passenger set
/// down or a caster Teleport brings back, each committed with the whole transformation
/// (`CommitTransformation_005f043b`).
pub(crate) const PLAIN_YAW: f32 = core::f32::consts::PI;

/// The facing `GETransformation::ConvertToOrientation` (`lle` 10046adc) reads back from the
/// transformation `SetOrientationYPR` (100472d3) makes of `yaw`, `pitch` and `roll`:
/// `UMArcTan2(m10, m00)`, with `m10 = cr·sy − sp·cy·sr` and `m00 = cr·cy + sp·sy·sr`. Pitched
/// and rolled at once, it is not `yaw`.
fn facing_of(yaw: f32, (pitch, roll): (f32, f32)) -> f32 {
    assert!(yaw.is_finite() && pitch.is_finite() && roll.is_finite(), "angles");
    let mut rows = rts_engine::transformation::IDENTITY;
    rts_engine::transformation::set_orientation_ypr(&mut rows, yaw, pitch, roll);
    facing_back(&rows)
}

/// The yaw `ConvertToOrientation` reads back from the transformation `rows`: the turn of its
/// first column, which a pitch and a roll together lean away from the yaw it was made with.
pub(crate) fn facing_back(rows: &crate::turrets::Rows) -> f32 {
    let facing = rts_engine::trig::arc_tan2(rows[4], rows[0]).store();
    assert!(facing.is_finite(), "a facing");
    assert!(facing.abs() <= PLAIN_YAW, "within half a turn");
    facing
}

impl World<'_> {
    /// Where `building` lets out a new unit of `class`, not a ship: the point it stands on and
    /// the yaw it faces. `None` when no ring has room.
    pub(crate) fn exit_spot(
        &self,
        building: &Unit,
        class: u16,
    ) -> Option<((f32, f32), Option<f32>)> {
        assert!(building.alive, "a living building");
        let kind = self.kind(building.owner, class);
        // Ships go round the footprint instead (`crate::ship_exit`).
        assert!(!crate::collision::on_water(kind.unit_class), "a land class");
        let human = self.is_human(building.owner);
        let (center, size) = self.footprint(building);
        let rings = if human { HUMAN_RINGS } else { OTHER_RINGS };
        let search =
            Search { center, size, rings, unchecked: !human, own_tile: false, related: false };
        // The goal's point truncated (`FUN_006393d3`, `ftol`): its tile, off the map too.
        let toward = self.exit_toward(building, kind.family);
        #[allow(clippy::cast_possible_truncation, reason = "ftol, within the map or at -10000")]
        let tile = toward.map(|(x, y)| (x as i32, y as i32));
        let stand_in =
            Unit { id: NO_MOVER, class, owner: building.owner, alive: true, ..Unit::default() };
        let spot = self.free_spot_toward(&stand_in, search, tile)?;
        let yaw = toward.map_or(PLAIN_YAW, |point| {
            rts_engine::trig::arc_tan2(-(point.0 - spot.0), point.1 - spot.1).store()
        });
        // A helicopter comes out level, facing where the tilted spot does.
        let yaw = if crate::physics::model(kind.unit_class) == crate::physics::Model::Helicopter {
            facing_of(yaw, self.ground_tilt_at(spot, yaw, kind.tilts))
        } else {
            yaw
        };
        assert!(spot.0 >= 0.0 && spot.1 >= 0.0, "on the map");
        assert!(yaw.is_finite(), "a facing");
        Some((spot, Some(yaw)))
    }

    /// The point a new unit's rings are sorted toward and it faces (00624f8c..00625005): the
    /// destination (goal slot 10) of the head of the queue it takes ([`World::rally_queue`]).
    /// An airport (object 0x42) sorts only for an attack, toward where the target stands now
    /// (goal slot 0x5c's unit, `+0x30`); its other goals are read and left unused, the flag
    /// staying clear. A target off the map is taken where the original keeps it.
    pub(crate) fn exit_toward(&self, building: &Unit, family: i32) -> Option<(f32, f32)> {
        let queue = self.rally_queue(building, family);
        let point = if building.class == AIRPORT {
            let head = building.sorties[usize::from(queue) - 1];
            let Target::Unit { id, .. } = head.target else { return None };
            let target = self.unit(id)?;
            if target.held { (OFF_MAP, OFF_MAP) } else { (target.x, target.y) }
        } else if queue == 1 {
            self.rally_point(building.rally.first()?)?
        } else {
            return None;
        };
        let away = point == (OFF_MAP, OFF_MAP);
        assert!(away || (point.0 >= 0.0 && point.1 >= 0.0), "on the map, or in another");
        assert!(point.0 < 1024.0 && point.1 < 1024.0, "no map is larger");
        Some(point)
    }
}

#[cfg(test)]
mod tests {
    use crate::behavior::{Goal, Target};
    use crate::command::{Action, Command, NO_TARGET};
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// `UpdateProduction_00624df8`: a person's town center (three tiles, its footprint's low
    /// corner at (4, 4)) lets a citizen out on its first ring, never on its own tiles: with no
    /// rally on the ring's first tile (the side tiles row by row, `EEGetRingTiles`) facing π;
    /// with a rally at (9, 9) on the ring tile nearest it (`EEGetSortedRingTiles`), the corner
    /// (7, 7), facing the rally tile's centre.
    #[test]
    fn a_trained_unit_comes_out_on_the_ring_toward_the_rally() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let building = *world.unit(hall).unwrap();
        assert_eq!(world.footprint(&building), ((4, 4), 3), "the footprint");
        let ((x, y), yaw) = world.exit_spot(&building, 2).unwrap();
        let tile = crate::behavior::places::spot_tile((x, y));
        assert_eq!(tile, (3, 4), "the ring's first side tile");
        assert_eq!(yaw, Some(core::f32::consts::PI), "facing π");
        world.selection_add(1, hall);
        let action = Action::SetRally { building: hall, tile: (9, 9), target: NO_TARGET };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        let building = *world.unit(hall).unwrap();
        let ((x, y), yaw) = world.exit_spot(&building, 2).unwrap();
        assert_eq!(crate::behavior::places::spot_tile((x, y)), (7, 7), "nearest the rally");
        let toward = rts_engine::trig::arc_tan2(-(9.5 - x), 9.5 - y).store();
        assert_eq!(yaw, Some(toward), "facing the rally");
        // Off its tile's centre: the click's own point is faced (`AngleToPoint_0062d528`).
        let index = world.index_of(hall).unwrap();
        let off = crate::rally::Rally::at((9.9f32.to_bits(), 9.1f32.to_bits())).unwrap();
        world.unit_mut(index).rally = crate::rally::Rallies::from_goals(&[off]).unwrap();
        let building = *world.unit(hall).unwrap();
        let ((x, y), yaw) = world.exit_spot(&building, 2).unwrap();
        let toward = rts_engine::trig::arc_tan2(-(9.9 - x), 9.1 - y).store();
        assert_eq!(yaw, Some(toward), "facing the click");
    }

    /// A stable rallied to an attack, saved and loaded: the goal's record has no point and the
    /// load leaves zeros (0060b4b6, 0060b38a, 00628755), so a horseman trained after it comes
    /// out toward the map's origin and faces it, where before it came out toward its target.
    /// NeoEE's own numbers (sea game 4, saved at 12,000, tick 1193 after the load): let out at
    /// (55.275, 66.725) facing 2.4497638. The port's own save keeps it so.
    #[test]
    fn a_loaded_attack_rally_leads_to_the_origin() {
        extern crate std;
        use crate::rally::{Rallies, Rally};
        use scenario::persist::Field;
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let enemy = world.spawn(2, 1, 8.5, 8.5, None).unwrap();
        let index = world.index_of(hall).unwrap();
        let click = Rally::Attack { target: enemy, tile: (8, 8), loaded: false };
        let rally = |world: &mut World<'_>, goal| {
            world.unit_mut(index).rally = Rallies::from_goals(&[goal]).unwrap();
            let building = *world.unit(hall).unwrap();
            assert_eq!(world.footprint(&building), ((4, 4), 3), "the footprint");
            let ((x, y), yaw) = world.exit_spot(&building, 2).unwrap();
            (crate::behavior::places::spot_tile((x, y)), (x, y), yaw.unwrap())
        };
        assert_eq!(rally(&mut world, click).0, (7, 7), "toward the target");
        // As the original's record gives it back: the target and its tile, no point.
        let record = scenario::players_fields::Goal {
            kind: 2,
            base: scenario::players_fields::GoalBase {
                flag_1c: 1,
                ..scenario::players_fields::GoalBase::blank()
            },
            fields: scenario::players_fields::GoalFields::AttackUnit {
                target: enemy,
                group: hall,
                tile: [8, 8],
            },
        };
        let unit = *world.unit(hall).unwrap();
        let loaded = crate::restore::rally_of(&world, &unit, &record).unwrap();
        assert_eq!(loaded, Rally::Attack { target: enemy, tile: (8, 8), loaded: true });
        let (tile, (x, y), yaw) = rally(&mut world, loaded);
        assert_eq!(tile, (3, 3), "toward the origin");
        assert_eq!(yaw, rts_engine::trig::arc_tan2(x, -y).store(), "facing it");
        assert_eq!(rts_engine::trig::arc_tan2(55.275, -66.725).store(), 2.449_763_8, "NeoEE");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut world, &bytes[..length]).unwrap();
        assert_eq!(world.unit(hall).unwrap().rally.goals(), [loaded], "kept");
    }

    /// A building's garrison goal read from a file keeps the file's point (0061382c), and a new
    /// unit comes out toward it: a file that holds zeros, as the port wrote it before it wrote
    /// the building's corner (006140af), leads to the map's origin. NeoEE's own numbers (the
    /// save hunt's 1127 at 4,000, tick 354 after the load): a wolf let out of its Town Center
    /// at (84.75, 38.75) facing 1.9997218. The port's own save keeps the point.
    #[test]
    fn a_loaded_garrison_rally_leads_to_its_files_point() {
        extern crate std;
        use crate::rally::{Rallies, Rally};
        use scenario::persist::Field;
        use scenario::players_fields::{ContainerGoal, Goal, GoalBase, GoalFields};
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let index = world.index_of(hall).unwrap();
        let loaded = |world: &World<'_>, point| {
            let container = ContainerGoal { container: hall, point, ..ContainerGoal::blank() };
            let base = GoalBase { flag_1c: 1, ..GoalBase::blank() };
            let fields = GoalFields::LoadGarrison { container, words: [50, 0], flag: 1 };
            let unit = *world.unit(hall).unwrap();
            crate::restore::rally_of(world, &unit, &Goal { kind: 12, base, fields }).unwrap()
        };
        for (point, tile) in [([0.0; 3], (3, 3)), ([9.0, 9.0, 0.0], (7, 7))] {
            let rally = loaded(&world, point);
            let at = Some((point[0].to_bits(), point[1].to_bits()));
            assert_eq!(rally, Rally::Garrison { container: hall, at, lost: 0, count: Some(50) });
            let rallies = Rallies::from_goals(&[rally]).unwrap();
            world.unit_mut(index).rally = rallies;
            let written =
                world.container_fields(world.unit(hall).unwrap(), world.rally_goal(rally).target);
            let Some(GoalFields::LoadGarrison { words, .. }) = written else {
                panic!("a garrison")
            };
            assert_eq!(words[0], 50, "and its count goes back into a file");
            let building = *world.unit(hall).unwrap();
            let ((x, y), yaw) = world.exit_spot(&building, 2).unwrap();
            assert_eq!(crate::behavior::places::spot_tile((x, y)), tile, "toward the point");
            let facing = rts_engine::trig::arc_tan2(x - point[0], point[1] - y).store();
            assert_eq!(yaw, Some(facing), "facing it");
            let clone = Rally::Garrison { container: hall, at: None, lost: 0, count: Some(50) };
            assert_eq!(world.rally_cloned(rallies).goals(), [clone], "a clone's is its own");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            crate::save::load(&mut world, &bytes[..length]).unwrap();
            assert_eq!(world.unit(hall).unwrap().rally.goals(), [rally], "kept");
        }
        // Read back from NeoEE's transformation, whose sine and cosine are a table's.
        let turned = rts_engine::trig::arc_tan2(84.75, -38.75).store() - 1.999_721_8;
        assert!(turned.abs() < 1.0e-4, "NeoEE's facing: {turned}");
    }

    /// NeoEE's own numbers (fleet game 333, tick 5978): a Sea King let out of its airport on
    /// ground pitched 0.1852 and rolled 0.0224 faces 22 cosine table steps past half a turn, its
    /// transformation level (rows (-0.999991, -0.004218, 0) and (0.004218, -0.999991, 0)). On
    /// level ground, or pitched alone, the facing is the spot's.
    #[test]
    fn a_tilted_spot_turns_a_helicopter() {
        let facing = super::facing_of(core::f32::consts::PI, (0.185_230, 0.022_435));
        let row = crate::flight::orientation(facing, 0.0, 0.0);
        assert_eq!(row.map(|v| (v * 1.0e6).round()), NEOEE_ROWS, "{facing}");
        assert_eq!(super::facing_of(core::f32::consts::PI, (0.0, 0.0)), core::f32::consts::PI);
        assert_eq!(super::facing_of(core::f32::consts::PI, (0.2, 0.0)), core::f32::consts::PI);
    }

    /// The rotation in NeoEE's dump, in millionths.
    const NEOEE_ROWS: [f32; 9] =
        [-999_991.0, -4218.0, 0.0, 4218.0, -999_991.0, 0.0, 0.0, 0.0, 1.0e6];

    /// `UpdateProduction_00624df8` at 006250c2: a helicopter trained on a slope stands level with
    /// no pitch of its own, where one made on its tile (`CreateUnitAtTile`) keeps the ground's.
    #[test]
    fn a_trained_helicopter_comes_out_level() {
        let mut fixture = Fixture::new();
        (fixture.classes[2].unit_class, fixture.classes[2].tilts) = (7, (true, true));
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let side = world.map().side();
        for at in (0..=side).flat_map(|y| (0..=side).map(move |x| (x, y))) {
            let height = if at.0 + at.1 > 7 { 1.0 } else { 0.0 };
            assert!(world.map_mut().restore_height(at.1 * (side + 1) + at.0, height));
        }
        let index = world.index_of(hall).unwrap();
        assert!(world.place_beside(index, 2), "let out");
        let made = *world.units().last().unwrap();
        assert_eq!(made.class, 2);
        let tilt = world.ground_tilt_at((made.x, made.y), core::f32::consts::PI, (true, true));
        assert!(tilt.0 != 0.0, "on a slope");
        assert_eq!((made.attitude.pitch, made.held_tilt), (0.0, None), "level");
        assert_eq!(made.yaw, super::facing_of(core::f32::consts::PI, tilt), "the spot's facing");
        let placed = world.spawn_made(1, 2, (made.x, made.y)).unwrap();
        assert_eq!(world.unit(placed).unwrap().attitude.pitch, tilt.0, "made on its tile, tilted");
    }

    /// `UpdateProduction_00624df8` at 0062504e to 00625079: an airport whose attack rally's target
    /// has gone aboard another unit turns what it builds toward (-10000, -10000), where the
    /// original keeps the target, and only an airport with no attack lets it out facing half a turn.
    #[test]
    fn an_airports_target_aboard_another_turns_the_new_unit_off_the_map() {
        let mut fixture = Fixture::new();
        fixture.classes.resize(67, fixture.classes[4]);
        let mut world = fixture.world(5);
        let airport = world.spawn(1, super::AIRPORT, 5.5, 5.5, None).unwrap();
        let target = world.spawn(0, 1, 9.5, 8.5, None).unwrap();
        let index = world.index_of(airport).unwrap();
        let exit = |world: &World<'_>| {
            let ((x, y), yaw) = world.exit_spot(world.unit(airport).unwrap(), 2).unwrap();
            ((x, y), yaw.unwrap())
        };
        assert_eq!(exit(&world).1, core::f32::consts::PI, "no command");
        let attack =
            Goal { target: Target::Unit { id: target, tile: (9, 8) }, player: true, attempts: 0 };
        world.unit_mut(index).sorties = [attack; 3];
        let ((x, y), yaw) = exit(&world);
        assert_eq!(yaw, rts_engine::trig::arc_tan2(x - 9.5, 8.5 - y).store(), "facing it");
        let aboard = world.index_of(target).unwrap();
        world.unit_mut(aboard).held = true;
        let ((x, y), yaw) = exit(&world);
        let away = rts_engine::trig::arc_tan2(x + 10_000.0, -10_000.0 - y).store();
        assert_eq!(yaw, away, "facing where it is kept");
        assert!((yaw - 0.75 * core::f32::consts::PI).abs() < 1.0e-2, "135 degrees: {yaw}");
    }
}
