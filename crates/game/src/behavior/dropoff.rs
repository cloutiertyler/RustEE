//! The drop-off order (`EEMDropoffResource`, message 0x61; `notes/citizens.md` 7.2): a right
//! click with citizens on one of the person's drop sites (`EEAMouseClick::IssueRightClickOrder`
//! 00403cf1) sends the selection there to deliver what it carries.
//!
//! `Execute` (004b586f) finds the building by its id, makes an active group of the sender's
//! selection (`FUN_005db37c`, `FUN_005dd18b`), gives it a gather goal with no resource and the
//! building as its storage, player-initiated (`FUN_0060f6a4(0, building, 1)`), and dispatches it
//! as group action 4011 (`EEActiveGroup::DispatchGoal`, the 0xfab case at 005ddda5). For each
//! member that accepts commands (`+0x335`), with no shift flag (the message carries none):
//!
//! - one with nothing carried (`+0x40` below 1), or a load the building does not take
//!   (`FUN_005e911a`: the building's type 1, any, or the load's own), walks to the building's
//!   footprint tile nearest it (`NearestFootprintTile_0061680d` for a building of more than one
//!   tile): a location goal at that tile's corner, the tile's whole coordinates as the point
//!   (`FUN_00614ce6`), player-initiated, replaces its goal
//!   (`PushUnitGoal_005f05bd` with no keep) and it enters PrepareToMove (8000);
//! - one carrying a load the building takes gives up its worker place (`FUN_005f007a(0)`), and
//!   either its own gather goal takes the building as its storage (`FUN_0061135d`) or, with no
//!   gather goal, a copy of the group's replaces its goal; it enters MoveToStorage (8009).
//!
//! The members are first split (`SplitOffOtherUnitsToMoveToTile_005deb70`): each that does not
//! take commands (`+0x335`), has no hit points, or is neither a citizen nor a fishing boat (unit
//! class 6 or 22) leaves the group, and those of them with hit points whose stats move
//! (`stats+0xac` above 0.0, `DAT_00824e64`) form a move group of their own to the building's
//! tile (or a free footprint tile, `NearestFootprintTile_0061680d`), dispatched as action 8000
//! with its acknowledgement: one synchronized draw `FUN_005531c2(0, n − 1)`. Then, with members
//! left, the drop-off group is dispatched and acknowledged with a draw of its own. Nothing at
//! all without a selection or a building (`FindUnitById_0053b889`).
//!
//! `Execute` on the selection, the split and the two draws are `crate::selection_orders`'s;
//! this module is the 0xfab case for one member.

use super::{Goal, Mode, Point, Target, action, citizen};
use crate::world::World;

impl World<'_> {
    /// Player `player`'s drop-off order for its unit `unit` at the building `building`
    /// (`EEMDropoffResource::Execute` 004b586f, group action 4011): see the module.
    pub(crate) fn order_drop_off(&mut self, player: u8, unit: u32, building: u32) {
        let Some(at) =
            self.index_of(building).filter(|b| self.units()[crate::map::index(*b)].alive)
        else {
            return;
        };
        let Some(index) = self.owned(player, unit) else { return };
        let member = self.units()[crate::map::index(index)];
        // The port's unscripted units take no goals.
        if member.action == 0 || index == at {
            return;
        }
        let storage = self.units()[crate::map::index(at)];
        let takes = {
            let accepted = self.resource_type_of(&storage);
            accepted == 1 || accepted == i32::from(member.load_type)
        };
        if member.load >= 1 && takes {
            self.set_worker_place(index, None, false);
            if let Target::Gather { resource, mode, .. } = member.goal.target {
                let target = Target::Gather { resource, storage: Some(storage.id), mode };
                self.turn_gather(index, target);
            } else {
                let target = Target::Gather {
                    resource: None,
                    storage: Some(storage.id),
                    mode: Mode::Storage,
                };
                self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            }
            self.enter(index, citizen::MOVE_TO_STORAGE);
        } else {
            let from = member.tile();
            let (x, y) = crate::computer::targeting::nearest_footprint_tile(self, &storage, from);
            let x = u16::try_from(x).expect("a tile of the map");
            let y = u16::try_from(y).expect("a tile of the map");
            let point = Point::exact(f32::from(x), f32::from(y), 0.0);
            let target = Target::Location { x, y, point, facing: super::Facing::NONE };
            self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            self.enter(index, action::PREPARE_TO_MOVE);
        }
        let after = self.units()[crate::map::index(index)];
        assert!(after.alive, "a member lives on");
        assert!(after.goal.is_some(), "the order leaves a goal");
    }
}

#[cfg(test)]
mod tests {
    use super::super::citizens::tests::with_fixture;
    use super::super::farms::tests::with_farms;
    use super::*;
    use crate::command::{Action, Command};
    use crate::units::GRANARIES;

    /// Gives citizen `unit` a load of `amount` of resource type `kind`.
    fn carrying(world: &mut World<'_>, unit: u32, kind: u8, amount: u32) {
        let index = world.index_of(unit).unwrap();
        let found = world.unit_mut(index);
        (found.load, found.load_type) = (amount, kind);
    }

    /// A drop-off on a granary (two tiles, taking food; `EEMDropoffResource::Execute`): a
    /// citizen carrying food takes a gather goal with the granary as its storage, the player's,
    /// and enters MoveToStorage; one carrying wood, which the granary does not take, and one
    /// carrying nothing walk to the granary's footprint tile nearest them, the tile's corner as
    /// the goal's point; the food is delivered.
    #[test]
    fn citizens_deliver_at_a_drop_site_or_walk_to_it() {
        let prepare = |fixture: &mut crate::world::tests::Fixture| {
            with_farms(fixture);
            fixture.classes[2].unit_class = 6;
        };
        with_fixture(prepare, |world| {
            let granary = world.spawn(0, GRANARIES[0], 6.0, 6.0, None).unwrap();
            let food = world.spawn(0, 2, 9.5, 6.5, None).unwrap();
            let wood = world.spawn(0, 2, 3.5, 6.5, None).unwrap();
            let empty = world.spawn(0, 2, 6.5, 9.5, None).unwrap();
            world.step();
            carrying(world, food, 2, 5);
            carrying(world, wood, 3, 5);
            for (sequence, unit) in (0u32..).zip([food, wood, empty]) {
                let action = Action::DropOff { unit, building: granary };
                world.submit(Command { tick: world.tick(), player: 0, sequence, action }).unwrap();
            }
            let before = world.player(0).unwrap().stockpile[2];
            world.step();
            let storage =
                Target::Gather { resource: None, storage: Some(granary), mode: Mode::Storage };
            let carrier = *world.unit(food).unwrap();
            assert_eq!(carrier.goal.target, storage, "the granary as its storage");
            assert!(carrier.goal.player, "the player's goal");
            // The granary's footprint is (5, 5) to (6, 6): the wood carrier at (3, 6) is nearest
            // (5, 6), the empty one at (6, 9) nearest (6, 6).
            let walk = |x: u16, y: u16| Target::Location {
                x,
                y,
                point: Point::exact(f32::from(x), f32::from(y), 0.0),
                facing: crate::behavior::Facing::NONE,
            };
            assert_eq!(world.unit(wood).unwrap().goal.target, walk(5, 6), "not taken: a walk");
            assert_eq!(world.unit(empty).unwrap().goal.target, walk(6, 6), "nothing to deliver");
            for _ in 0..300 {
                world.step();
            }
            assert_eq!(world.player(0).unwrap().stockpile[2], before + 5, "the food delivered");
            assert_eq!(world.unit(food).unwrap().load, 0, "nothing left carried");
            assert_eq!(world.unit(wood).unwrap().load, 5, "the wood kept");
        });
    }

    /// A gatherer whose last path fell short of its resource is told to drop its load off before
    /// its next turn: the order changes the storage of the goal it has (`SetStorage` 0061135d),
    /// whose answer stays, so it goes Idle in that turn, its goal gone, and does not walk. One
    /// whose path reached carries its load to the building.
    #[test]
    fn a_gatherer_whose_path_fell_short_stops_at_a_drop_off() {
        let prepare = |fixture: &mut crate::world::tests::Fixture| {
            with_farms(fixture);
            fixture.classes[2].unit_class = 6;
        };
        for short in [true, false] {
            with_fixture(prepare, |world| {
                let granary = world.spawn(0, GRANARIES[0], 6.0, 6.0, None).unwrap();
                let tree = world.spawn(0, 3, 5.5, 8.5, None).unwrap();
                let citizen = world.spawn(0, 2, 9.5, 6.5, None).unwrap();
                world.step();
                carrying(world, citizen, 2, 1);
                let index = world.index_of(citizen).unwrap();
                let target =
                    Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
                world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
                world.unit_mut(index).action = action::PREPARE_TO_MOVE;
                if short {
                    world.check_path_reaches(index, (1, 1));
                }
                let action = Action::DropOff { unit: citizen, building: granary };
                let command = Command { tick: world.tick(), player: 0, sequence: 0, action };
                world.submit(command).unwrap();
                let from = (world.unit(citizen).unwrap().x, world.unit(citizen).unwrap().y);
                world.step();
                let after = *world.unit(citizen).unwrap();
                assert_eq!(after.goal.is_some(), !short, "short {short}");
                assert_eq!(after.action == action::IDLE, short, "short {short}");
                assert!(!short || (after.x, after.y) == from, "it does not walk");
            });
        }
    }
}
