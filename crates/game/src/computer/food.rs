//! The food passes of the citizens' assignment (`AssignGatherers` 0048a554 for resource 2,
//! `notes/computer_players.md` 3.2.2): bushes, Farms, hunts and fish, in the original's order.
//!
//! The distances are the drop-off distance `r` (`player+0xe10`, rooted): "near" is within
//! `4r²` (two drop-off distances) and "far" within `36r²` (six). A bush is a center's first
//! food site when it is a Forage Bush (`FindFoodGatherSite_0048bba8`); a hunt is one of the
//! world's harmless animals listed at the first update, carried to the player's nearest
//! Settlement, Town Center or Capitol (`FUN_0048ba3b`, `FUN_0048c4d0`).
//!
//! A bush or a hunt that is threatened (`IsResourceSiteThreatened` 004660b9 at its anchor tile,
//! `computer::keep_outs`) is passed over, after the tests before it in the original's order.

use super::assign::nearest_town;
use super::build::land_body;
use super::centers::{object_tile, squared};
use super::gatherers::base_point;
use super::{Computer, Computers};
use crate::world::World;

/// The Forage Bush (`class+0x4b8` 0x37).
const FORAGE_BUSH: u16 = 55;
/// Deep water's tile class (`+0x14 +4` 1).
const DEEP_WATER: u8 = 1;
/// The Farm and the Citizen, for the Farm build test (`FUN_00555710(0x2a, 0x20, 0)`).
const FARM: u16 = crate::units::FARM;
/// Hunts or Farms one pass lists at most: no more than the citizens it sends. Past it the game
/// stops.
const PICKED_MAX: usize = 4096;
const PICKED_LIMIT: u32 = 4096;
const _: () = assert!(PICKED_MAX == PICKED_LIMIT as usize, "one bound");

impl Computers<'_> {
    /// The food passes for the deficit `free.need`.
    pub(super) fn assign_food(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        free: &mut super::assign::Free,
        now: u32,
    ) {
        let view = *computer;
        let bushes = |drop: bool, near: bool| {
            let view = &view;
            move |world: &World<'_>, citizen: Option<u32>| {
                self.food_site(view, world, (drop, near), citizen)
            }
        };
        self.fill_sites(&view, world, free, &bushes(true, true));
        if free.need > 0 {
            self.work_farms(&view, world, free);
        }
        if free.need > 0 {
            self.send_hunters(&view, world, free, true);
        }
        if free.need > 0 {
            self.fill_sites(&view, world, free, &bushes(false, true));
        }
        if free.need > 0 {
            self.fill_sites(&view, world, free, &bushes(false, false));
        }
        if free.need > 0 {
            self.send_hunters(&view, world, free, false);
        }
        if free.need > 0 && !world.gatherers[usize::from(view.player)].fishing {
            self.build_farms(&view, world, free);
        }
        if free.need > 0 && world.gatherers[usize::from(view.player)].fishing {
            self.send_boats(computer, world, free, now);
        }
        assert!(free.need <= u32::try_from(super::gatherers::LISTED_MAX).expect("small"));
        assert!(view.player != 0, "the world gathers nothing");
    }

    /// `FindFoodGatherSite_0048bba8(drop, near, citizen)`: the centers oldest first; a center
    /// whose first food site is a Forage Bush on the citizen's area (the base's without one) is
    /// looked at, and the search ends with none at the first such bush the player has not
    /// explored. A bush is taken with room, food left, not on deep water, at a center with a
    /// drop site when `drop`, and within `4r²` of the base when `near`, `36r²` otherwise. Near,
    /// a player with no base finds none.
    pub(super) fn food_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
        (drop, near): (bool, bool),
        citizen: Option<u32>,
    ) -> Option<u32> {
        let player = computer.player;
        let centers = &world.centers[usize::from(player)];
        let r = i64::from(centers.distance);
        let limit = if near { r * r * 4 } else { r * r * 36 };
        let base = base_point(world, computer);
        let base_tile = super::expansion::on_map(world, base);
        if near && base_tile.is_none() {
            return None;
        }
        // With a citizen its land body and the bush's (`GetAreaBodyId_00425f9f`, kind 2); with
        // none, the base's continent and the bush's (`GetTileAreaId_00412f4c`).
        let body = |tile| super::expansion::on_map(world, tile).map(|t| land_body(world, t));
        let walker = citizen.and_then(|c| world.unit(c)).map(|c| body(object_tile(world, c)));
        let home = base_tile.map(|t| world.area_at(t));
        let joined = |site: &crate::units::Unit| match walker {
            Some(walker) => walker == body(object_tile(world, site)),
            None => home == Some(super::upgrades::anchor_area(world, site)),
        };
        for center in centers.list() {
            let Some(site) = center.resource(world, 2).and_then(|id| world.unit(id)) else {
                continue;
            };
            if site.class != FORAGE_BUSH || !joined(site) {
                continue;
            }
            let tile = object_tile(world, site);
            let on = super::expansion::on_map(world, tile);
            if !on.is_some_and(|t| world.explored(player, t)) {
                return None;
            }
            let deep =
                on.and_then(|(x, y)| world.map().tile(x, y)).is_some_and(|t| t.class == DEEP_WATER);
            let room = world.workers(site.id) < world.rules.combat.gatherers_per_site;
            let dropped = !drop || center.drop != 0;
            let open = || !super::keep_outs::threatened(world, player, tile, self.island_map());
            if room && site.amount > 0 && !deep && dropped && open() && squared(base, tile) < limit
            {
                return Some(site.id);
            }
        }
        assert!(r >= 0, "a distance");
        assert!(player != 0, "the world gathers nothing");
        None
    }

    /// `FUN_0048bfd0`: up to `min(deficit, free)` of the player's finished Farms nobody works,
    /// in the order of the unit manager's Farm record (nearest the base first), each given the
    /// next free citizen.
    pub(super) fn work_farms(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        free: &mut super::assign::Free,
    ) {
        let player = computer.player;
        let wanted = free.need.min(free.citizens.len());
        let mut farms = [0u32; PICKED_MAX];
        let mut count = 0usize;
        // The unit manager's record of the Farm (`FindClassEntry_0048f8af(0x2a)`), in its
        // order: nearest the base first (`computer::records`).
        for unit in world.record(player, FARM).filter_map(|id| world.unit(id)) {
            // Not asked to live: a Farm's body registered by a switch-on (`computer::records`)
            // is finished as `+0x340` says.
            let finished = unit.owner == player && unit.class == FARM && !unit.foundation;
            if finished && world.workers(unit.id) == 0 && count_u32(count) < wanted {
                crate::room::push("Farms to work", &mut farms, &mut count, unit.id);
            }
        }
        for farm in farms[..count].iter().copied() {
            let citizen = free.citizens.pop();
            self.order_gatherer(world, player, (citizen, farm));
            free.need -= 1;
        }
        assert!(count_u32(count) <= wanted, "within the free");
        assert!(player != 0, "the world farms nothing");
    }

    /// `FUN_0048ba3b(n, near)` and the assignment's loop over it: up to `min(deficit, free)`
    /// hunts from the list (on the base's area when the base stands, still in the world, food
    /// and hit points left, a town of the player's within `4r²`, or `36r²`, of it by squared
    /// distance between positions, 00406d5e on the x87); each goes to the first free citizen
    /// when it shares that citizen's land body (`GetAreaBodyId_00425f9f`, kind 2, of both tiles
    /// in `AssignGatherers` 0048a554), and is passed over otherwise.
    fn send_hunters(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        free: &mut super::assign::Free,
        near: bool,
    ) {
        let player = computer.player;
        let wanted = free.need.min(free.citizens.len());
        let r = f64::from(world.centers[usize::from(player)].distance);
        let limit = if near { r * r * 4.0 } else { r * r * 36.0 };
        let base =
            super::expansion::on_map(world, base_point(world, computer)).map(|t| world.area_at(t));
        let mut picked = [0u32; PICKED_MAX];
        let mut count = 0usize;
        for hunt in world.gatherers[usize::from(player)].hunts() {
            if count_u32(count) >= wanted {
                break;
            }
            let Some(animal) = world.unit(*hunt).filter(|a| a.alive && !a.held) else { continue };
            let same = base.is_none_or(|area| area == world.area_at(animal.tile()));
            if !same || animal.amount == 0 || animal.hit_points == 0 {
                continue;
            }
            let anchor = object_tile(world, animal);
            if super::keep_outs::threatened(world, player, anchor, self.island_map()) {
                continue;
            }
            let Some(town) = nearest_town(world, player, *hunt).and_then(|t| world.unit(t)) else {
                continue;
            };
            let dx = f64::from(town.x) - f64::from(animal.x);
            let dy = f64::from(town.y) - f64::from(animal.y);
            if dx * dx + dy * dy < limit {
                picked[count] = *hunt;
                count += 1;
            }
        }
        for hunt in picked[..count].iter().copied() {
            let Some(citizen) = free.citizens.first() else { break };
            let body = |id: u32| world.unit(id).map(|u| land_body(world, u.tile()));
            if body(citizen) == body(hunt) {
                free.citizens.pop();
                self.order_gatherer(world, player, (citizen, hunt));
                free.need -= 1;
            }
        }
        assert!(count_u32(count) <= wanted, "within the free");
        assert!(limit >= 0.0, "a distance");
    }

    /// Without fishing, when the player can build a Farm with a citizen (`FUN_00555710`), up to
    /// `min(deficit, free)` of its unfinished Farms (`FUN_0048bf4f`), each built by the next
    /// free citizen (`EEUGBuildRepair`, action 8017).
    fn build_farms(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        free: &mut super::assign::Free,
    ) {
        let player = computer.player;
        if !Self::can_build(world, player, FARM) {
            return;
        }
        let wanted = free.need.min(free.citizens.len());
        let mut farms = [0u32; PICKED_MAX];
        let mut count = 0usize;
        // The Farm's record in its order (`FUN_0048bf4f`, as `FUN_0048bfd0`).
        for unit in world.record(player, FARM).filter_map(|id| world.unit(id)) {
            // A site's body too, as above.
            let site = unit.owner == player && unit.class == FARM && unit.foundation;
            if site && count_u32(count) < wanted {
                farms[count] = unit.id;
                count += 1;
            }
        }
        for farm in farms[..count].iter().copied() {
            let citizen = free.citizens.pop();
            // Its gathering replaced, the goal a player's (`AssignGatherers_0048a554`).
            if let Some(index) = world.index_of(citizen) {
                world.give_build_goal(index, farm, (false, true));
            }
            free.need -= 1;
        }
        assert!(count_u32(count) <= wanted, "within the free");
        assert!(player != 0, "the world builds nothing");
    }

    /// With fishing: another boat asked for while the free boats are fewer than the food
    /// deficit and eight (the 30 s wait as before), then each free boat in turn fishes from its
    /// nearest Dock, until a boat finds no Dock or no fish.
    pub(super) fn send_boats(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        free: &mut super::assign::Free,
        now: u32,
    ) {
        let player = computer.player;
        let p = usize::from(player);
        let boats = free.boats.len();
        let short = computer.targets[2].saturating_sub(world.gatherers[p].len(2));
        if boats < short && boats < 8 && world.gatherers[p].boat_ms <= now {
            self.request_fishing_boat(computer, world);
            world.gatherers[p].boat_ms = now + 30_000;
        }
        free.need = 0;
        for _ in 0..boats {
            let Some(boat) = free.boats.first() else { break };
            // A sunk boat takes its turn and stays in list 0, its order refused (0048c81c). Of
            // one whose body is deleted the port no longer knows the tile, whose nearest Dock
            // would sort the fish once more **[port]**.
            if world.unit(boat).is_none() {
                free.boats.pop();
                continue;
            }
            let Some(dock) = super::assign::nearest_dock(world, player, boat) else { break };
            let Some(fish) = self.fish_for(world, player, dock) else { break };
            free.boats.pop();
            self.order_gatherer(world, player, (boat, fish));
        }
        assert!(free.need == 0, "the boats end the food pass");
        assert!(player != 0, "the world fishes nothing");
    }
}

/// A pass's count as the deficit's width.
fn count_u32(count: usize) -> u32 {
    let count = u32::try_from(count).expect("bounded");
    assert!(count <= PICKED_LIMIT, "within a pass");
    count
}
