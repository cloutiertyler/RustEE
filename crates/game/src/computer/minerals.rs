//! The mineral site search (`FindMineralSite` 0048c204, `notes/computer_players.md` 3.2.1):
//! where a computer player sends a stone, gold or iron gatherer.
//!
//! The resource centers are walked newest first when asked so (the assignment always asks),
//! else oldest first. A center answers with its first site of the type with something left
//! (`FindResourceUnit` 004886f2) when it is enabled, the player has explored the site's tile
//! (`TileIsExploredByPlayer_00404a8a`), fewer of the player's citizens than `dbworld` row 22
//! (6) hold a place on it (`GetResourceWorkerCount_0052e5f7`), its tile is no deep water (tile
//! class 1, `+0x14 +4`), it is not threatened (`IsResourceSiteThreatened` 004660b9), and no
//! other player that is not hostile toward us (`+0x9e4` 0) has a town on the site's area
//! whose nearest point (slot 5) is the nearest to the site (`GetNearestTown` 005563f1, from the
//! back, the first of equals) and whose hull comes within 10 tiles of it by its nearest point
//! (slot 6, `GetClosestHullPoint` 004113e2: squared distance at most `DAT_00825238`, 100.0).
//! With a citizen given, the site must also lie in the citizen's land group
//! (`GetAreaBodyId_00425f9f` mode 2 on both tiles: the path area's `+0x86`, shallows included,
//! `World::body_at`). Only the first site of a center is looked at: a center whose first site of
//! the type fails is passed over whole.
//!
//! The threat test is `computer::keep_outs`'. The players asked about towns start at the world's
//! slot (`DAT_00918374`, slot 0) **[sure, read 2026-12-03]**: the world counts when its stance
//! toward us (`+0x9e4`) is 0, which the end of forming sets to war unless a file's teams keep it;
//! the world's town list is empty unless a building changes hands to it.

use super::centers::object_tile;
use super::{Computer, Computers};
use crate::world::World;

/// The squared distance in tiles within which another player's town keeps a site
/// (`DAT_00825238`).
const TOWN_KEEP_OUT: f32 = 100.0;
/// Deep water's tile class.
const DEEP_WATER: u8 = 1;

impl Computers<'_> {
    /// `FindMineralSite(kind, citizen, newest_first)` for `computer`: the site's id, if any.
    pub(super) fn mineral_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
        (kind, citizen): (i32, Option<u32>),
        newest_first: bool,
    ) -> Option<u32> {
        let player = computer.player;
        let centers = &world.centers[usize::from(player)];
        let count = usize::from(centers.count);
        let group = |tile: (i32, i32)| world.body_at(tile, false);
        let citizen_group = citizen.and_then(|id| world.unit(id)).map(|u| {
            let (x, y) = u.tile();
            group((i32::try_from(x).unwrap_or(-1), i32::try_from(y).unwrap_or(-1)))
        });
        for step in 0..count {
            let at = if newest_first { count - 1 - step } else { step };
            let center = &centers.centers[at];
            if !center.enabled {
                continue;
            }
            let Some(site) = center.resource(world, kind).and_then(|id| world.unit(id)) else {
                continue;
            };
            if !self.site_usable(world, player, site) {
                continue;
            }
            match citizen_group {
                Some(own) if group(object_tile(world, site)) != own => {}
                _ => return Some(site.id),
            }
        }
        assert!(count <= super::centers::CENTERS_MAX, "a bounded list");
        assert!(player != 0, "the world gathers nothing");
        None
    }

    /// The tests a center's site passes before the area's: explored, room for a gatherer,
    /// something left, not on deep water, not threatened, and no friendly town near.
    pub(super) fn site_usable(
        &self,
        world: &World<'_>,
        player: u8,
        site: &crate::units::Unit,
    ) -> bool {
        let tile = object_tile(world, site);
        let on = super::expansion::on_map(world, tile);
        let explored = on.is_some_and(|t| world.explored(player, t));
        let room = world.workers(site.id) < world.rules.combat.gatherers_per_site;
        let anchor = on.and_then(|(x, y)| world.map().tile(x, y));
        let deep = anchor.is_some_and(|t| t.class == DEEP_WATER);
        if !explored || !room || site.amount == 0 || deep {
            return false;
        }
        if super::keep_outs::threatened(world, player, tile, self.island_map()) {
            return false;
        }
        let friendly_town = (0..world.player_count()).any(|other| {
            other != player
                && world.player(other).is_some()
                && !world.at_war(other, player)
                && Self::town_near(world, other, tile)
        });
        assert!(site.owner == 0, "a world object");
        assert!(explored && room, "the first tests passed");
        !friendly_town
    }

    /// Whether `other`'s nearest town to `tile` on its area (`GetNearestTown(tile, 1)`,
    /// [`super::towns::nearest_town`]) comes within the keep-out by that town's point nearest
    /// it (slot 6, [`super::towns::closest_hull_point`]).
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn town_near(world: &World<'_>, other: u8, tile: (i32, i32)) -> bool {
        use super::towns::{POINTS_MAX, TOWNS_MAX, Town};
        // The world's slot has towns only in the kept list (`crate::town_list`); the port's
        // rebuilt towns are for players from 1, as a file's load joins them.
        if other == 0 && !world.towns_listed() {
            return false;
        }
        let mut towns = [Town::default(); TOWNS_MAX];
        let mut points = [(0i32, 0i32); POINTS_MAX];
        let count = super::towns::towns_with_points(world, other, &mut towns, &mut points);
        let on = super::expansion::on_map(world, tile);
        let area = on.map_or(0, |(x, y)| world.map().area(x, y));
        let Some(t) = super::towns::nearest_town(&towns[..count], &points, tile, Some(area)) else {
            return false;
        };
        let point = super::towns::closest_hull_point(&towns[t], &points, tile);
        let squared = rts_engine::points::squared(point, tile);
        #[allow(clippy::cast_precision_loss, reason = "the original's fild of the distance")]
        let near = squared as f32 <= TOWN_KEEP_OUT;
        assert!(count <= TOWNS_MAX, "a bounded list");
        assert!(t < count, "a listed town");
        near
    }
}
