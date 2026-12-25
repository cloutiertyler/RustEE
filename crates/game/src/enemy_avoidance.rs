//! The enemy avoidance a computer player's citizens route with (`EEAIGPModifierEnemyAvoidance`,
//! `notes/movement.md` 2.1.2), read in the decompilation and the disassembly of the user's
//! `Empire Earth.exe`.
//!
//! **Who** **[sure]**. `EEUnitClass::PrepareToMove` (006222a8) asks the unit's player, slot
//! 0xd0, whether to avoid enemies on the way, and if so makes the modifier (`FUN_004140a5`, 0x50
//! bytes, the player's index `+0x45c` at `+0x48`) and passes it to `RequestUnitPath_004a1aff`,
//! which gives it only to the sub-sector graph query (`SubsectorGraphRouteQuery_004a1681`, goal
//! slot 7 `FUN_0041e6e8`, which holds a reference until the goal is reset). The base player
//! (`EEPlayer`, 0060565f) says no. `EEComputerPlayer`'s (0043fee3, missing from the export, read
//! in the disassembly and found through its vtable 008264c0) says yes for a citizen or a fishing
//! boat (unit class `class+0x4b4` 6 or 22), and for a transport (unit class 16, 17, 18 or 29,
//! `FUN_00404b37`) carrying at least one unit (its occupant list `u+0x70`, `FUN_0042e347`) when
//! every one it carries is a citizen or a fishing boat. Every other caller of the path request
//! passes no modifier.
//!
//! **The step cost** (`FUN_004140bf`, the modifier's slot 1, which the graph goal calls in place
//! of `GetEdgeCost` 0041e584 through `FUN_004a65bc`) **[sure]**: the plain one (1 within a
//! sector, 10 along a row or column, 14 across), plus 350 when the players the unit's player is
//! hostile to hold any influence (`FUN_004a0651(player, cells, 1)`, `computer::influence`) in
//! the three cells by three round the cell of the entered sub-sector's centre (`+0x3c`, `+0x40`
//! over the influence grid's nine tiles), at least 1. Its acceptance (slot 2, 00414a3d) is the
//! plain one's (`AcceptNeighbor` 0041e5b6) with the gate test asked for the modifier's player,
//! the same player as the search's, so the port keeps the search's own.

use crate::units::Unit;
use crate::world::World;

/// The unit classes avoiding enemies themselves: citizens (6) and fishing boats (22).
const AVOIDING_CLASSES: [i32; 2] = [6, 22];
/// What a step into a sub-sector with hostile influence round it adds (`0x15e`).
const HOSTILE_STEP_COST: u32 = 350;

impl World<'_> {
    /// Whether `unit`'s player asks its graph queries to avoid enemies (player slot 0xd0:
    /// `EEComputerPlayer`'s 0043fee3, no for every other player).
    pub(crate) fn avoids_enemies(&self, unit: &Unit) -> bool {
        if !self.is_computer(unit.owner) {
            return false;
        }
        let class = self.class_of(unit).unit_class;
        if AVOIDING_CLASSES.contains(&class) {
            return true;
        }
        if !crate::transport::KINDS.contains(&class) {
            return false;
        }
        // A transport's occupants, every one a citizen or a fishing boat, and at least one.
        let mut carried = 0u32;
        for (_, other) in self.marked(crate::rosters::Mark::Carried) {
            if other.ferry == (crate::transport::Ferry::Carried { transport: unit.id }) {
                if !AVOIDING_CLASSES.contains(&self.class_of(other).unit_class) {
                    return false;
                }
                carried += 1;
            }
        }
        assert!(carried <= self.unit_count, "an occupant is a unit");
        assert!(unit.owner != 0, "the world is no computer player");
        carried > 0
    }

    /// The avoiding step cost (`FUN_004140bf`) for `player`'s search stepping into the
    /// sub-sector `into`: the plain `step` (`GetEdgeCost` 0041e584's), plus [`HOSTILE_STEP_COST`] when
    /// hostile influence lies in the cells round `into`'s centre.
    pub(crate) fn avoiding_step_cost(
        &self,
        player: u8,
        step: u32,
        into: &crate::subsectors::SubSector,
    ) -> u32 {
        assert!((1..=14).contains(&step), "a plain step cost");
        let centre = (u32::from(into.center.0), u32::from(into.center.1));
        let cell = crate::computer::influence::cell_of(centre);
        let (x, y) =
            (i32::try_from(cell.0).expect("a cell"), i32::try_from(cell.1).expect("a cell"));
        let hostile = crate::computer::influence::any_hostile_in_cells(
            self,
            (player, true),
            (x - 1, y - 1),
            (x + 1, y + 1),
        );
        let cost = if hostile { step + HOSTILE_STEP_COST } else { step };
        assert!(cost >= step, "the penalty only adds");
        cost.max(1)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::subsectors::SubSector;
    use crate::transport::Ferry;
    use crate::world::tests::Fixture;

    pub(crate) const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// `EEComputerPlayer`'s slot 0xd0 (0043fee3): a computer player's citizen avoids enemies,
    /// a person's does not, nor a computer's fighter; a computer's transport does only while
    /// it carries someone and every one it carries is a citizen.
    #[test]
    fn a_computers_citizens_avoid_enemies() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[2].unit_class = 6;
        fixture.classes[3].unit_class = 16;
        let mut world = fixture.world(9);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        let ours = world.spawn(1, 2, 4.5, 4.5, None).unwrap();
        let theirs = world.spawn(2, 2, 6.5, 4.5, None).unwrap();
        let fighter = world.spawn(1, 1, 8.5, 4.5, None).unwrap();
        let boat = world.spawn(1, 3, 10.5, 4.5, None).unwrap();
        let avoids = |world: &crate::world::World<'_>, id| {
            world.avoids_enemies(world.unit(id).expect("a unit"))
        };
        assert!(avoids(&world, ours), "a computer's citizen");
        assert!(!avoids(&world, theirs), "a person's citizen");
        assert!(!avoids(&world, fighter), "a computer's fighter");
        assert!(!avoids(&world, boat), "an empty transport");
        let carried = world.index_of(ours).unwrap();
        world.unit_mut(carried).ferry = Ferry::Carried { transport: boat };
        world.rostered(carried);
        assert!(avoids(&world, boat), "carrying only a citizen");
        let soldier = world.index_of(fighter).unwrap();
        world.unit_mut(soldier).ferry = Ferry::Carried { transport: boat };
        world.rostered(soldier);
        assert!(!avoids(&world, boat), "carrying a fighter too");
    }

    /// `FUN_004140bf`: a step into a sub-sector whose centre's cell, or a cell beside it,
    /// holds the threat of a player at war with the asker costs 350 more (`0x15e`, 0041416e);
    /// two cells away, or at peace, the plain step stands.
    #[test]
    fn a_step_near_hostile_influence_costs_more() {
        let mut fixture = Fixture::sized(48);
        fixture.players = 3;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        // Player 2's soldier at tile (45, 48): cell (5, 5).
        world.spawn(2, 1, 45.5, 48.5, None).unwrap();
        let into = |x: u16, y: u16| {
            let mut sub = SubSector::default();
            sub.center = (x, y);
            sub
        };
        assert_eq!(world.avoiding_step_cost(1, 10, &into(50, 48)), 360, "its own cell");
        assert_eq!(world.avoiding_step_cost(1, 14, &into(58, 57)), 364, "the cell beside");
        assert_eq!(world.avoiding_step_cost(1, 1, &into(63, 48)), 1, "two cells away");
        assert_eq!(world.avoiding_step_cost(2, 10, &into(50, 48)), 10, "its own threat");
        world.set_war(1, 2, false);
        assert_eq!(world.avoiding_step_cost(1, 10, &into(50, 48)), 10, "at peace");
        assert_eq!(super::HOSTILE_STEP_COST, 0x15e);
    }
}
