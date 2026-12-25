//! The command panel's orders that remove or lay objects (`notes/command_panel.md` 3.8):
//! Replant Farms (`EEMReplantFarms`, 0x81), Disband (`EEMDisband`, 0xa4) and Self Destruct
//! (`EEMSelfDestruct`, 0xa5), and the dispatch of those and Lock (`EEMLockUnlock`, 0x8c).
//!
//! The original's messages act on the sender's whole selection; the port's commands name one
//! unit each, and the panel sends one for each selected unit. A replanted farm is laid where the
//! original's placement test passes (`CanPlaceBuildingOnRect_0062e940`, `crate::placement_test`).

use crate::command::Action;
use crate::units::{FARM, GRANARIES};
use crate::world::{STOCKPILE_SLOTS, World};

/// The share of a disbanded unit's price given back at full health (`DAT_008257b0`, 0.75,
/// read from the binary's `.rdata`).
pub const DISBAND_REFUND: f32 = 0.75;
const _: () = assert!(DISBAND_REFUND < 1.0, "disbanding never gives back the whole price");

/// The farms a replant may lay: the eight squares around the granary.
const REPLANT_SQUARES: u32 = 8;

impl World<'_> {
    /// The orders that send no unit anywhere: a stance, a dequeue, a delete, an upgrade bought
    /// or taken back, and the panel's lock, replant, disband and self-destruct.
    pub(crate) fn apply_panel_order(&mut self, player: u8, action: Action) {
        assert!(self.player(player).is_some(), "orders come from players in the game");
        match action {
            // Only a class with the Set Unit Behavior button takes it (`class+0x621`,
            // `EEMSetUnitBehavior::Execute` 004bff1a); a trigger's stance takes any unit.
            Action::SetBehavior { unit, stance } => {
                if self.unit(unit).is_some_and(|u| self.class_of(u).sets_behavior) {
                    self.order_behavior(player, unit, stance);
                }
            }
            Action::Dequeue { building, tech } => self.order_dequeue(player, building, tech),
            Action::Delete { unit } => self.order_delete(player, unit),
            Action::Improve { unit, stat } => self.order_improve(player, unit, stat),
            Action::Unimprove { unit, stat } => self.order_unimprove(player, unit, stat),
            Action::Lock { unit, locked } => self.order_lock(player, unit, locked),
            Action::Replant { granary } => {
                self.order_replant(granary);
            }
            Action::Disband { unit } => self.order_disband(player, unit),
            Action::SelfDestruct { unit } => self.order_self_destruct(player, unit),
            _ => unreachable!("only orders that send no unit come here"),
        }
        assert!(action.ordered_unit().is_none(), "no unit is sent anywhere");
    }

    /// Player `player` locks or unlocks its unit `unit` (`EEMLockUnlock::Execute` 004b9866):
    /// the unit's byte `+0x33c`, which the original also sets on the gate's parts 1 and 3
    /// counted from the unit's chain (`FUN_006030fc`, `FUN_00603123`; `crate::chains`): for a
    /// gate's head, the doors either side of it. Any unit takes it; only a gate's script and
    /// its passage read it.
    pub(crate) fn order_lock(&mut self, player: u8, unit: u32, locked: bool) {
        let Some(index) = self.owned(player, unit) else { return };
        self.set_locked(index, locked);
        let found = self.units[crate::map::index(index)];
        assert_eq!(found.locked, locked, "set as asked");
        assert_eq!(found.owner, player, "a player locks its own");
    }

    /// Locks or unlocks the unit at `index` and the gate's parts 1 and 3 counted from its chain
    /// (`FUN_006030fc`, `FUN_00603123`), whoever owns it: the lock order's body, and trigger
    /// object behaviours 2 and 3 (`FUN_005b1826`).
    pub(crate) fn set_locked(&mut self, index: u32, locked: bool) {
        assert!(index < self.unit_count, "a unit of the world");
        self.units[crate::map::index(index)].locked = locked;
        for part in [1, 3] {
            if let Some(door) = self.gate_part(index, part) {
                self.units[crate::map::index(door)].locked = locked;
            }
        }
        assert_eq!(self.units[crate::map::index(index)].locked, locked, "set as asked");
    }

    /// Granary `granary` replants (`EEMReplantFarms::Execute` 004bb625 naming one): the farms
    /// around it are its owner's, whoever sent it, and a foundation replants as a finished
    /// granary does: a granary laid or finished sends one from every peer
    /// (`crate::local_input`). Returns the farms laid.
    ///
    /// The order ends with the whole of a tick's end (004bb70a calls 00545c8f,
    /// [`World::flush_additions`]), whether or not a farm was laid: the farms stand on their
    /// tiles at once, so another peer's replant of the same granary in the same communications
    /// tick finds the squares taken.
    pub(crate) fn order_replant(&mut self, granary: u32) -> u32 {
        let Some(index) = self.index_of(granary) else { return 0 };
        let found = self.units[crate::map::index(index)];
        if !found.alive || !GRANARIES.contains(&found.class) {
            return 0;
        }
        let laid = self.replant_around(found.owner, index);
        self.flush_additions();
        assert!(laid <= REPLANT_SQUARES, "at most the eight squares around");
        laid
    }

    /// The panel's Replant Farms (`EEMReplantFarms::Execute` 004bb625 with -1) for `player`'s
    /// selected units `units`, in its selection's order: nothing unless the selection's first,
    /// `leader`, is a granary; else each granary among them has farms laid around it for the
    /// sender, and one flush ends the order (004bb6c5). So two granaries that share a square
    /// both lay a farm on it, as neither's farms are on their tiles before the end. Draws
    /// nothing, and returns that.
    pub(crate) fn execute_replant(&mut self, player: u8, (units, leader): (&[u32], u32)) -> u32 {
        assert!(units.len() <= crate::group_move::MEMBERS_MAX, "a bounded selection");
        let granary = |world: &Self, id: u32| {
            let index = world.index_of(id)?;
            let unit = &world.units[crate::map::index(index)];
            (unit.alive && GRANARIES.contains(&unit.class)).then_some(index)
        };
        if granary(self, leader).is_none() {
            return 0;
        }
        for id in units {
            if let Some(index) = granary(self, *id) {
                let laid = self.replant_around(player, index);
                assert!(laid <= REPLANT_SQUARES, "at most the eight squares around");
            }
        }
        self.flush_additions();
        0
    }

    /// `EEUnitClass_cpp_0061efd9`: when the farm's tech is available to `player`, each
    /// farm-sized square of the three by three around granary `index`'s corner, but the
    /// granary's own, that a farm fits gets an unpaid farm foundation of `player`'s (1 hit
    /// point), in the original's order: rows from the top down, each from the left. Returns the
    /// farms laid.
    fn replant_around(&mut self, player: u8, index: u32) -> u32 {
        let found = self.units[crate::map::index(index)];
        assert!(GRANARIES.contains(&found.class), "a granary");
        if self.player(player).is_none() {
            return 0;
        }
        let farm = self.rules.classes.get(usize::from(FARM)).filter(|c| c.present);
        let tech = farm.and_then(|f| crate::techs::find(self.rules.techs, f.tech_id));
        let (Some(farm), Some(tech)) = (farm, tech) else { return 0 };
        if !self.available(player, tech) {
            return 0;
        }
        let size = farm.tile_size.clamp(1, 16);
        let reach = match size {
            1..=4 => size,
            5 => 10,
            _ => 0,
        };
        let own_size = self.class_of(&found).tile_size.clamp(1, 16);
        let (x, y) = found.corner(own_size);
        let mut laid = 0u32;
        for row in 0..3u32 {
            for column in 0..3u32 {
                let square_y = (y + reach).checked_sub(row * size);
                let square_x = (x + column * size).checked_sub(reach);
                let (Some(square_x), Some(square_y)) = (square_x, square_y) else { continue };
                if (square_x, square_y) != (x, y) && self.lay_farm(player, (square_x, square_y)) {
                    laid += 1;
                }
            }
        }
        assert!(reach <= 10 && size <= 16, "a bounded ring of squares");
        laid
    }

    /// Lays an unpaid farm foundation, already begun, with its corner at `corner` if the placement test passes
    /// each of its tiles (`CanPlaceBuildingOnRect_0062e940` with no unchecked flag, so the ground
    /// must be explored and of the selection's area); true when laid.
    fn lay_farm(&mut self, player: u8, corner: (u32, u32)) -> bool {
        let size = self.kind(player, FARM).tile_size.clamp(1, 16);
        let signed = |v: u32| i32::try_from(v).expect("a tile of the grid");
        let (at, side) = ((signed(corner.0), signed(corner.1)), signed(size));
        let placer = self.placer(Some(player), false);
        if !self.can_place_rect(&placer, FARM, at, (side, side)) {
            return false;
        }
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map at most 512 wide")]
        let (x, y) = (corner.0 as f32, corner.1 as f32);
        let half = size as f32 * 0.5;
        let Ok(site) = self.spawn_foundation(player, FARM, (x + half, y + half)) else {
            return false;
        };
        let placed = self.index_of(site).expect("just spawned");
        self.lay_begun(placed);
        let farm = self.units[crate::map::index(placed)];
        assert_eq!((farm.owner, farm.class, farm.hit_points), (player, FARM, 1), "unpaid");
        assert!(farm.foundation, "a foundation to work");
        true
    }

    /// Player `player` disbands its unit `unit` (`EEMDisband::Execute` 004b575d): a living
    /// unit of a class that allows it gives back three quarters of its price, recomputed now,
    /// scaled by its share of full health, each resource truncated (`EEPlayer::RefundCost`
    /// 005546f5), and is removed at once (the kill slot without the dying animation).
    pub(crate) fn order_disband(&mut self, player: u8, unit: u32) {
        let Some(index) = self.owned(player, unit) else { return };
        let found = self.units[crate::map::index(index)];
        let class = self.class_of(&found);
        if found.hit_points == 0 || !class.disbandable {
            return;
        }
        let before = self.players[usize::from(player)].stockpile;
        if let Some(tech) = crate::techs::find(self.rules.techs, class.tech_id) {
            let price = self.price(player, found.class, tech);
            let back = disband_refund(&price, found.hit_points, class.hit_points);
            for (kind, amount) in back.iter().enumerate().skip(2) {
                self.credit(player, kind, *amount);
            }
        }
        self.units[crate::map::index(index)].hit_points = 0;
        self.kill_as(index, crate::units::Killed::Gone);
        let after = self.players[usize::from(player)].stockpile;
        assert!(!self.units[crate::map::index(index)].alive, "disbanded");
        assert!(after.iter().zip(before).all(|(a, b)| *a >= b), "a refund never takes");
    }

    /// Player `player`'s unit `unit` destroys itself (`EEMSelfDestruct::Execute` 004bd55f):
    /// a living unit whose class leaves an explosion object is killed, as by damage. The
    /// original then has the player acknowledge the order (slot 35,
    /// `PlayOrderAcknowledgement` 00558f45), a sound.
    pub(crate) fn order_self_destruct(&mut self, player: u8, unit: u32) {
        let Some(index) = self.owned(player, unit) else { return };
        let found = self.units[crate::map::index(index)];
        if found.hit_points == 0 || !self.class_of(&found).explodes {
            return;
        }
        self.units[crate::map::index(index)].hit_points = 0;
        self.kill(index);
        assert!(!self.units[crate::map::index(index)].alive, "destroyed");
        assert_eq!(found.owner, player, "a player destroys its own");
        assert!(self.class_of(&found).explodes, "only a class that explodes");
    }
}

/// What disbanding a unit with `hit_points` of `full` gives back of `price`: the factor is
/// `hit_points / full × 0.75` stored as a float (the FPU divides in double precision), and
/// each resource is `price × factor` truncated.
pub fn disband_refund(
    price: &[i32; STOCKPILE_SLOTS],
    hit_points: u32,
    full: u32,
) -> [i32; STOCKPILE_SLOTS] {
    assert!(full > 0, "a class has hit points");
    #[allow(clippy::cast_possible_truncation, reason = "stored as a float, as the original")]
    let factor = (f64::from(hit_points) / f64::from(full) * f64::from(DISBAND_REFUND)) as f32;
    #[allow(clippy::cast_possible_truncation, reason = "a share of a price")]
    let back = price.map(|cost| (f64::from(cost.max(0)) * f64::from(factor)) as i32);
    assert!(factor >= 0.0, "health is never negative");
    assert!(hit_points > full || factor <= DISBAND_REFUND, "at most three quarters");
    assert!(
        hit_points > full || back.iter().zip(price).all(|(b, p)| *b <= (*p).max(0)),
        "no more than the price"
    );
    back
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::classes::Class;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Three quarters at full health, three eighths at half, truncated; nothing at none.
    #[test]
    fn a_refund_scales_with_health() {
        let price = [0, 0, 100, 41, 0, 7, 0];
        assert_eq!(disband_refund(&price, 50, 50), [0, 0, 75, 30, 0, 5, 0]);
        assert_eq!(disband_refund(&price, 25, 50), [0, 0, 37, 15, 0, 2, 0]);
        assert_eq!(disband_refund(&price, 0, 50), [0; STOCKPILE_SLOTS]);
    }

    /// A disbandable citizen at half health is removed and gives back three eighths of its
    /// 10 food, 3; a fighter, whose class does not allow it, stays, as does a citizen another
    /// player orders.
    #[test]
    fn disbanding_removes_and_refunds() {
        let mut fixture = Fixture::new();
        fixture.classes[2].disbandable = true;
        let mut world = fixture.world(1);
        let full = world.rules.classes[2].hit_points;
        let citizen = world.spawn(1, 2, 3.5, 3.5, Some(full / 2)).unwrap();
        let fighter = world.spawn(1, 1, 4.5, 3.5, None).unwrap();
        let before = world.player(1).unwrap().stockpile;
        world.order_disband(1, fighter);
        world.order_disband(0, citizen);
        assert!(world.unit(fighter).unwrap().alive, "its class does not allow it");
        assert!(world.unit(citizen).unwrap().alive, "not the sender's");
        world.order_disband(1, citizen);
        assert!(!world.unit(citizen).unwrap().alive, "disbanded");
        let after = world.player(1).unwrap().stockpile;
        assert_eq!(after[2] - before[2], 3, "10 food × 25/50 × 0.75, truncated");
        assert_eq!(after[3..], before[3..], "nothing else was paid");
    }

    /// A fixture with a farm and a granary, both two tiles wide, and the farm's tech.
    fn farming() -> Fixture {
        let mut fixture = Fixture::new();
        let mut farm = fixture.classes[4];
        (farm.tile_size, farm.tech_id, farm.resource_type) = (2, 9600, 0);
        let granary = Class { tile_size: 2, tech_id: 0, ..farm };
        fixture.classes.resize(usize::from(GRANARIES[0]) + 1, Class::default());
        fixture.classes[usize::from(FARM)] = farm;
        fixture.classes[usize::from(GRANARIES[0])] = granary;
        fixture.techs.push(crate::techs::Tech {
            id: 9600,
            costs: [0, 0, 0, 10, 0, 0, 0],
            object: i32::from(FARM),
            producers: [2, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        fixture
    }

    /// The corner tiles of the farms in the world, in the order they were laid.
    fn farm_corners(world: &World<'_>) -> Vec<(u32, u32)> {
        let farms = world.units().iter().filter(|u| u.class == FARM);
        farms.map(|u| u.corner(2)).collect()
    }

    /// A granary replants the eight farm squares around it but the one a tree stands on and
    /// the one off the fixture's map (its corner tile (2, 2) is not on the map), with unpaid
    /// farm foundations of the granary's owner, whoever sends it (another peer's replant of a
    /// granary it saw laid, `crate::local_input`); a second replant finds every square taken.
    #[test]
    fn a_granary_replants_the_free_squares_around_it() {
        let mut fixture = farming();
        let mut world = fixture.world(1);
        let store = world.spawn(1, GRANARIES[0], 5.0, 5.0, None).unwrap();
        world.spawn(0, 3, 2.5, 6.5, None).unwrap();
        let stockpile = world.player(1).unwrap().stockpile;
        assert!(world.map.tile(2, 2).is_none() && !world.map.fits(2, 2, 2), "off the map");
        world.reveal_map();
        assert_eq!(world.order_replant(store), 6, "eight squares, a tree and the edge");
        let mut corners: Vec<(u32, u32)> = Vec::new();
        for unit in world.units().iter().filter(|u| u.class == FARM) {
            assert!(unit.foundation && unit.hit_points == 1 && unit.owner == 1, "unpaid");
            corners.push(unit.corner(2));
        }
        let expected = [(4, 6), (6, 6), (2, 4), (6, 4), (4, 2), (6, 2)];
        assert_eq!(corners, expected, "rows from the top, each from the left");
        assert_eq!(world.player(1).unwrap().stockpile, stockpile, "farms are paid later");
        assert_eq!(world.order_replant(store), 0, "every square is taken");
    }

    /// The panel's Replant with two granaries selected lays each one's farms before the one
    /// flush at its end (004bb625: 0061efd9 for each, then 00545c8f at 004bb6c5), so the
    /// squares the two share get a farm from both; two replants naming one granary each, with a
    /// flush after each, lay one there. A selection led by a citizen lays nothing.
    #[test]
    fn granaries_replanted_together_share_their_squares() {
        use crate::group_move::{FIRST, LAST};
        let mut fixture = farming();
        let stand = |world: &mut World<'_>| {
            world.reveal_map();
            let first = world.spawn(1, GRANARIES[0], 5.0, 5.0, None).unwrap();
            (first, world.spawn(1, GRANARIES[0], 5.0, 9.0, None).unwrap())
        };
        let mut alone = |second: bool| {
            let mut world = fixture.world(1);
            let stores = stand(&mut world);
            world.order_replant(if second { stores.1 } else { stores.0 });
            farm_corners(&world)
        };
        let (near, far) = (alone(false), alone(true));
        let shared = near.iter().filter(|c| far.contains(c)).count();
        assert!(shared > 0, "the granaries share squares");
        let send = |world: &mut World<'_>, units: [u32; 2]| {
            for (unit, marks) in units.into_iter().zip([FIRST, LAST]) {
                let order = crate::selection_orders::REPLANT;
                let action = Action::Member { order, unit, a: u32::MAX, b: 0, marks };
                let (tick, sequence) = (world.tick(), u32::from(marks == LAST));
                let command = crate::command::Command { tick, player: 1, sequence, action };
                world.submit(command).unwrap();
            }
            world.step();
        };

        let mut world = fixture.world(1);
        let stores = stand(&mut world);
        send(&mut world, [stores.0, stores.1]);
        assert_eq!(farm_corners(&world), [near.clone(), far.clone()].concat(), "both lay all");

        let mut world = fixture.world(1);
        let stores = stand(&mut world);
        world.order_replant(stores.0);
        world.order_replant(stores.1);
        assert_eq!(farm_corners(&world).len(), near.len() + far.len() - shared, "one each");

        let mut world = fixture.world(1);
        let stores = stand(&mut world);
        let citizen = world.spawn(1, 2, 7.5, 7.5, None).unwrap();
        send(&mut world, [citizen, stores.0]);
        assert!(farm_corners(&world).is_empty(), "its first unit is no granary");
    }

    /// A replanted farm is a site already begun (0061f097 passes the class's create slot 0
    /// where a person's site has 1), so it joins its owner's town in the flush that ends the
    /// replant, while a foundation of the same class laid beside it waits.
    #[test]
    fn replanted_farms_join_their_town_at_once() {
        let mut fixture = Fixture::sized(32);
        let farm = Class { tile_size: 2, tech_id: 9600, unit_class: 2, ..fixture.classes[4] };
        fixture.classes.resize(usize::from(GRANARIES[0]) + 1, Class::default());
        fixture.classes[usize::from(FARM)] = farm;
        fixture.classes[usize::from(GRANARIES[0])] = Class { tech_id: 0, ..farm };
        fixture.techs.push(crate::techs::Tech {
            id: 9600,
            object: i32::from(FARM),
            producers: [2, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        let mut world = fixture.world(1);
        world.start_towns();
        world.reveal_map();
        let store = world.spawn(1, GRANARIES[0], 21.0, 21.0, None).unwrap();
        let (mut laid, mut during, mut waits) = (0, 0, 0);
        world.step_with(&mut |w| {
            if laid == 0 {
                waits = w.spawn_foundation(1, FARM, (41.0, 41.0)).unwrap();
                laid = w.order_replant(store);
                during = w.town_list(1).towns().len();
            }
        });
        assert_eq!((laid, during), (8, 1), "eight farms, in one town before the tick ends");
        let farms = world.units().iter().filter(|u| u.class == FARM && u.id != waits);
        for farm in farms {
            assert!(farm.foundation && farm.hit_points == 1, "a site to build");
            assert!(!crate::sight::waiting_to_begin(farm), "already begun");
        }
        assert!(crate::sight::waiting_to_begin(world.unit(waits).unwrap()), "a plain site waits");
        assert_eq!(world.town_list(1).towns()[0].tiles, 8, "a tile for each farm, not the site");
    }

    /// A unit whose class explodes dies at the order; one whose class does not stays.
    #[test]
    fn only_an_exploding_class_self_destructs() {
        let mut fixture = Fixture::new();
        fixture.classes[1].explodes = true;
        let mut world = fixture.world(1);
        let fury = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let citizen = world.spawn(1, 2, 4.5, 3.5, None).unwrap();
        world.order_self_destruct(1, citizen);
        world.order_self_destruct(1, fury);
        assert!(world.unit(citizen).unwrap().alive, "it does not explode");
        let fury = world.unit(fury).unwrap();
        assert!(!fury.alive && fury.hit_points == 0, "destroyed");
    }

    /// Locking sets the unit's flag and unlocking clears it; another player cannot.
    #[test]
    fn locking_sets_the_flag() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let gate = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.order_lock(2, gate, true);
        assert!(!world.unit(gate).unwrap().locked, "not the sender's");
        world.order_lock(1, gate, true);
        assert!(world.unit(gate).unwrap().locked, "locked");
        world.order_lock(1, gate, false);
        assert!(!world.unit(gate).unwrap().locked, "unlocked");
    }

    /// The flags the two orders pass to Kill (005ed43f): a self-destruct is animated, so the
    /// unit counts as lost and leaves its body; a disbanding is not, so it does neither and is
    /// deleted at the tick's end. Neither sets a silent flag, so both leave the class's
    /// explosion object (005ed631).
    #[test]
    fn disbanding_explodes_but_counts_no_loss_and_leaves_no_body() {
        use crate::command::{Action, Command};
        for disband in [false, true] {
            let mut fixture = Fixture::new();
            fixture.classes[1].explodes = true;
            (fixture.classes[1].disbandable, fixture.classes[1].explosion) = (true, 5);
            let bomb = Class { unit_class: 11, ..fixture.classes[1] };
            fixture.classes.push(Class { explodes: false, explosion: 0, ..bomb });
            let mut world = fixture.world(1);
            let unit = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
            let lost = |world: &World<'_>| {
                world.player(1).unwrap().statistics.last(crate::statistics::UNITS_LOST)
            };
            let before = lost(&world);
            let action =
                if disband { Action::Disband { unit } } else { Action::SelfDestruct { unit } };
            world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
            world.step();
            assert_eq!(world.shots().len(), 1, "it exploded, disband {disband}");
            assert_eq!(lost(&world), before + u32::from(!disband), "lost, disband {disband}");
            let body = world.unit(unit).is_some_and(|u| !u.deleted && u.corpse > 0);
            assert_eq!(body, !disband, "a body, disband {disband}");
        }
    }

    /// A simple resource whose amount runs out is queued for delete whatever its hit points
    /// (`TakeResourceAmount` 0061724d): a mine, which nobody strikes, goes as a tree does. A
    /// tree felled with wood left stays.
    #[test]
    fn a_used_up_mine_is_deleted_with_its_hit_points() {
        let mut fixture = Fixture::new();
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = 4;
        let mut world = fixture.world(1);
        let [mine, felled] = [3.5, 6.5].map(|x| world.spawn(0, 3, x, 3.5, None).unwrap());
        let (at, stands) = (world.index_of(mine).unwrap(), world.index_of(felled).unwrap());
        world.wound(stands, 10, 0);
        assert!(world.unit(mine).unwrap().hit_points > 0, "never struck");
        world.unit_mut(at).amount = 0;
        world.resource_used_up(at);
        world.step();
        assert!(world.unit(mine).is_none_or(|u| u.deleted), "gone");
        let found = *world.unit(felled).expect("it stands");
        assert!(!found.deleted && world.felled(&found) && found.amount > 0);
        assert!(world.active_units().all(|i| i != stands && i != at), "never active");
    }
}
