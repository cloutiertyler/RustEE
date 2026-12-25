//! Resource centers and expansion (`notes/computer_players.md` 4.1 and 4.1.1), read in the
//! decompilation.
//!
//! A computer player's resource centers (`player+0xb50`, `computer::centers`) are its town
//! sites: lists of stone, gold and iron sites. On the first think (`PickResourceCenters`
//! 004307a7, `CollectResourceCenterSites` 004312e3) every mineral site with something left in
//! the base's region (and on an island map every one off the base's area), in the world's object order, joins the first center whose centre lies
//! within the drop-off distance (attribute 14 square-rooted, 6 tiles) of it, or founds a new
//! one. The centers are sorted nearest the base first; the Capitol becomes the first center's
//! drop site when it lies near one of its sites, else gets a center of its own, put first. The
//! centers within six drop-off distances (36 tiles) of the base are enabled, the rest not.
//!
//! Expansion (`PlanExpansionTownSite` 00430b98): when the expansion timer (attribute 97 by
//! difficulty, in seconds: 600, 400, 200; `SetNextExpansionTime` 0043de7c) comes, the first
//! center that is not enabled is enabled (on an island map, passing over one whose centre
//! shares its area with the Capitol of a player at war with us), and the timer re-armed. No
//! random draws.
//!
//! An enabled center is somewhere to mine (`FindMineralSite` 0048c204, `computer::minerals`),
//! and a citizen that looks for somewhere to unload too far from any drop site plants a
//! Settlement there (`PlantSettlementForCitizen` 0048b367, `computer::planting`).
//!
//! A site's region is its object's (`World::object_region`, `GetObjectRegion` 00430ed6), the
//! base's its tile's path area (00425f16, `+0x7a`).

use super::centers::{Center, squared};
use super::{Computer, Computers};
use crate::world::World;

pub use super::centers::{CENTERS_MAX, Centers};

/// The resource types of mineral sites: stone, gold, iron (`FUN_004312e3`).
const MINERALS: core::ops::RangeInclusive<i32> = 4..=6;
/// The class every site of which joins the centers too, whatever it holds (`+0x4b8` 0x37).
const SITE_CLASS: u16 = 0x37;
/// The Fish (object 0x13b), and how many an island map needs for a computer player to fish.
const FISH: u16 = 0x13b;
const FISH_TO_FISH: usize = 10;
/// Centers within this many drop-off distances of the base start enabled (`d² × 0x24`).
const ENABLED_REACH: i64 = 6;
/// The longest drop-off distance the square root is taken for, in tiles.
const DROP_DISTANCE_MAX: u32 = 64;
const _: () = assert!(DROP_DISTANCE_MAX <= u8::MAX as u32, "kept in a byte");

/// Sites one collection keeps (port-only bound).
const COLLECTED_MAX: usize = 1024;

/// The sites `CollectResourceCenterSites` (004312e3) gives, each its id and resource type.
struct Collected {
    sites: [(u32, i32); COLLECTED_MAX],
    count: usize,
    /// Sites there was no room for.
    left_out: u32,
}

impl Default for Collected {
    fn default() -> Collected {
        Collected { sites: [(0, 0); COLLECTED_MAX], count: 0, left_out: 0 }
    }
}

impl Collected {
    fn list(&self) -> &[(u32, i32)] {
        assert!(self.count <= COLLECTED_MAX, "bounded");
        &self.sites[..self.count]
    }

    /// Erases the site at `at`, the rest kept in order (`vector::erase`, `FUN_005a5486`).
    fn erase(&mut self, at: usize) {
        assert!(at < self.count, "a collected site");
        self.sites.copy_within(at + 1..self.count, at);
        self.count -= 1;
    }
}

/// The base as a tile, when it is set (not -10000, 0043fb96) and on the map.
fn base_tile(world: &World<'_>, computer: &Computer) -> Option<(u32, u32)> {
    let side = world.map().side();
    let base = computer.base;
    let on = base.0 < side && base.1 < side && world.base_set(computer.player);
    assert!(side <= 512, "the largest map");
    assert!(!on || base.0 < 512, "a tile of the map");
    on.then_some(base)
}

impl Computers<'_> {
    /// The drop-off distance in tiles: attribute 14 square-rooted (`+0xe10`, 36 to 6). The
    /// setup (`Initialize` 00431697, disassembled at 004320db) takes the integer's `sqrt` in
    /// double precision, stores it as `f32` and rounds that to nearest (`fistp`), so 35 gives
    /// 6, not 5. A load roots it again only above 25 (0043da18), which a rooted value under
    /// 626 never is: the port keeps the attribute and roots it here.
    pub(super) fn drop_distance(&self) -> u32 {
        let squared = self.attributes[14].first.max(0);
        #[allow(clippy::cast_possible_truncation, reason = "the original's fstp to f32")]
        let root = crate::scalar::sqrt_double(f64::from(squared)) as f32;
        let rounded = u32::try_from(crate::scalar::round_ties_even(root)).unwrap_or(0);
        // Set AI Variable writes the field unrooted (case 14), and the field is the distance.
        let written = self.direct.drop_distance.map(|d| u32::try_from(d.max(0)).unwrap_or(0));
        let rounded = written.unwrap_or(rounded);
        let root = rounded.min(DROP_DISTANCE_MAX);
        assert!(squared >= 0, "a non-negative attribute");
        assert!(root <= DROP_DISTANCE_MAX, "bounded");
        assert!(root == DROP_DISTANCE_MAX || root == rounded, "the rounded root");
        root
    }

    /// The expansion delay by difficulty, in milliseconds (attribute 97, seconds): the loader
    /// keeps the whole seconds, hard's float `_ftol`'d (00431a2b), and `SetNextExpansionTime`
    /// (0043de7c) multiplies them by 1000. Set AI Variable writes hard's rounded (case 97), an
    /// integer the truncation keeps.
    fn expansion_delay(&self) -> u32 {
        let seconds = self.whole_by_difficulty(97).max(0);
        let delay = u32::try_from(seconds).unwrap_or(0).saturating_mul(1000);
        assert!(delay % 1000 == 0 || delay == u32::MAX, "whole seconds");
        assert!(self.attributes.len() > 97, "attribute 97 is read");
        delay
    }

    /// The first think: arm the expansion timer (`SetNextExpansionTime`) and, with no centers
    /// yet, pick them (`PickResourceCenters`), pairing the base's Capitol, if any, for walls.
    pub(super) fn first_expansion(&self, computer: &Computer, world: &mut World<'_>, now: u32) {
        let player = usize::from(computer.player);
        world.centers[player].expansion_ms = now.saturating_add(self.expansion_delay());
        if world.centers[player].count == 0 {
            self.pick_centers(computer, world);
            self.pair_base(computer, world, now);
        }
        assert!(world.centers[player].expansion_ms >= now, "the timer ahead");
        assert!(usize::from(world.centers[player].count) <= CENTERS_MAX, "a bounded list");
        assert!(computer.player != 0, "the world has no centers");
    }

    /// Clusters the mineral sites in the base's region into centers (`CollectResourceCenterSites`
    /// 004312e3, `PickResourceCenters` 004307a7), sorts them nearest the base first
    /// (`StdSort_00440338` with the base, an insertion sort for sixteen centers or fewer; its
    /// comparator `FUN_0042f4b0` takes each center's `GetCentre` (0048844c) and compares the
    /// squared distances from the base, `setl` **[sure, disassembled]**), gives the Capitol its center and
    /// enables those near the base.
    pub(super) fn pick_centers(&self, computer: &Computer, world: &mut World<'_>) {
        let player = computer.player;
        let distance = self.drop_distance();
        // The setup sets the distance (004320db), base or no base (fleet game 403: a player
        // whose citizens found no room at the start hunts by it later).
        let kept = u8::try_from(distance).expect("bounded");
        world.centers[usize::from(player)].distance = kept;
        let Some(base) = base_tile(world, computer) else { return };
        let home = world.area_at(base);
        let island = self.island_map();
        let sites = self.collect_sites(world, base);
        // The players' lists are too large to copy: taken out while this one is made, for the
        // world is read meanwhile, and none of what is read is in them.
        let lent = core::mem::take(&mut world.centers);
        let centers = &mut lent[usize::from(player)];
        centers.clear(kept);
        let mut left_out = sites.left_out;
        for &(id, kind) in sites.list() {
            let Some(site) = world.unit(id) else { continue };
            let count = usize::from(centers.count);
            let joined = (0..count)
                .find(|at| super::centers::within(world, &centers.centers[*at], site, distance));
            match joined {
                Some(at) => left_out += u32::from(!centers.centers[at].push(id, kind)),
                None => left_out += u32::from(!centers.push(Center::founded(id, kind))),
            }
        }
        let base_point = (i32::try_from(base.0).expect("on"), i32::try_from(base.1).expect("on"));
        centers.sort_nearest(world, base_point);
        left_out += u32::from(!Self::capitol_center(world, (player, distance), centers));
        assert!(left_out == 0, "{left_out} resource sites or centers past the port's room");
        let enabled_reach = i64::from(distance) * i64::from(distance) * ENABLED_REACH.pow(2);
        for center in &mut centers.centers[..usize::from(centers.count)] {
            let centre = super::centers::centre(world, center);
            let near = squared(centre, base_point) < enabled_reach;
            let same_area =
                !island || on_map(world, centre).is_some_and(|c| world.area_at(c) == home);
            center.enabled = near && same_area;
        }
        assert!(usize::from(centers.count) <= CENTERS_MAX, "a bounded list");
        assert!(centers.list().iter().all(|c| c.site_count > 0 || c.drop != 0), "never empty");
        world.centers = lent;
        // The player fishes on an island map with ten fish or more on the whole map
        // (`+0xefa`: `CollectResourceCenterSites` counts object 315 with food left wherever it
        // swims, `PickResourceCenters` tests the count).
        let fish = world.owned_living(0).filter(|u| u.amount > 0 && u.class == FISH).count();
        world.gatherers[usize::from(player)].fishing = island && fish >= FISH_TO_FISH;
    }

    /// `RebuildResourceCenters` (0043fb96, read in the disassembly 0043fb96..0043fee0): the sites
    /// collected again (`CollectResourceCenterSites` 004312e3) that no center lists yet join the
    /// first center within the drop-off distance of them, in order; the rest, from the last,
    /// each found a new center, not enabled, which takes every later-collected site within the
    /// distance of it as it goes, and is put at the back. Only when a center was founded are
    /// the centers sorted nearest the base first again, those before the first enabled one
    /// enabled, and each disabled one between two enabled ones enabled, front to back.
    ///
    /// The founding pass asks the new center once for each center the list held, so with an
    /// empty list the first founded takes nothing more (the loop at 0043fd8e runs zero times)
    /// **[sure, disassembled]**. Returns how many centers were founded.
    pub(super) fn rebuild_centers(&self, computer: &Computer, world: &mut World<'_>) -> u32 {
        let player = usize::from(computer.player);
        let Some(base) = base_tile(world, computer) else { return 0 };
        let distance = self.drop_distance();
        let mut sites = self.collect_sites(world, base);
        // Taken out while they are rebuilt, as in [`Self::pick_centers`].
        let lent = core::mem::take(&mut world.centers);
        let centers = &mut lent[player];
        let mut left_out = sites.left_out;
        // Sites a center already lists (`EECPResourceCenter::Contains` 00487407) are dropped.
        let mut at = 0;
        while at < sites.count {
            if centers.list().iter().any(|c| c.contains(sites.sites[at].0)) {
                sites.erase(at);
            } else {
                at += 1;
            }
        }
        // The rest join the first center within the distance (00488949, `FUN_004873f0`).
        let mut at = 0;
        while at < sites.count {
            let (id, kind) = sites.sites[at];
            let Some(site) = world.unit(id) else {
                at += 1;
                continue;
            };
            let count = usize::from(centers.count);
            let near = |c: &Center| super::centers::within(world, c, site, distance);
            match (0..count).find(|c| near(&centers.centers[*c])) {
                Some(c) => {
                    left_out += u32::from(!centers.centers[c].push(id, kind));
                    sites.erase(at);
                }
                None => at += 1,
            }
        }
        let (founded, lost) = Self::found_centers(world, &mut sites, centers, distance);
        left_out += lost;
        // One left out would be gathered at in the original's game and not here.
        assert!(left_out == 0, "{left_out} resource sites or centers past the port's room");
        if founded > 0 {
            Self::sort_and_bridge(world, base, centers);
        }
        assert!(sites.count == 0, "every site placed");
        assert!(usize::from(centers.count) <= CENTERS_MAX, "a bounded list");
        world.centers = lent;
        founded
    }

    /// The founding pass of `RebuildResourceCenters` (0043fd2f..0043fe04): while sites are left,
    /// the last founds a center (`EECPResourceCenter_0048737e`), which takes each other site
    /// within `distance` of it, from the first, when the list held a center before it; it is put
    /// at the back disabled (`FUN_00488a50(0)`, `FUN_0043ffc9`). Returns how many were founded, and
    /// how many sites and centers found no place.
    fn found_centers(
        world: &World<'_>,
        sites: &mut Collected,
        centers: &mut Centers,
        distance: u32,
    ) -> (u32, u32) {
        let (mut founded, mut left_out) = (0u32, 0u32);
        for _ in 0..COLLECTED_MAX {
            if sites.count == 0 {
                break;
            }
            let (id, kind) = sites.sites[sites.count - 1];
            sites.count -= 1;
            let mut center = Center::founded(id, kind);
            let asked = centers.count > 0;
            let mut at = 0;
            while at < sites.count {
                let (other, other_kind) = sites.sites[at];
                let near = asked
                    && world
                        .unit(other)
                        .is_some_and(|u| super::centers::within(world, &center, u, distance));
                if near {
                    left_out += u32::from(!center.push(other, other_kind));
                    sites.erase(at);
                } else {
                    at += 1;
                }
            }
            center.enabled = false;
            left_out += u32::from(!centers.push(center));
            founded += 1;
        }
        assert!(sites.count == 0, "every site founded or taken");
        assert!(founded as usize <= COLLECTED_MAX, "bounded");
        (founded, left_out)
    }

    /// The end of `RebuildResourceCenters` (0043fe12..0043fed4): the centers sorted nearest the
    /// base first as the first pick sorts them; every center before the first enabled one
    /// enabled (none when no center is or the first is); then, from the second to the one
    /// before the last, each disabled one whose neighbours are both enabled enabled, so one
    /// enabled in the walk counts for the next.
    fn sort_and_bridge(world: &World<'_>, base: (u32, u32), centers: &mut Centers) {
        let base_point = (i32::try_from(base.0).expect("on"), i32::try_from(base.1).expect("on"));
        let count = usize::from(centers.count);
        centers.sort_nearest(world, base_point);
        let list = &mut centers.centers[..count];
        if let Some(first) = list.iter().position(|c| c.enabled) {
            list[..first].iter_mut().for_each(|c| c.enabled = true);
        }
        for at in 1..count.saturating_sub(1) {
            if !list[at].enabled && list[at - 1].enabled && list[at + 1].enabled {
                list[at].enabled = true;
            }
        }
        assert!(count <= CENTERS_MAX, "a bounded list");
        assert!(count < 2 || !list.iter().any(|c| c.enabled) || list[0].enabled, "from the front");
    }

    /// The mineral sites in the base's region with something left, in the world player's list
    /// order from its head (`CollectResourceCenterSites` 004312e3): stone, gold and iron, and every site of object
    /// 0x37; on an island map a site off the base's area whatever its region (00431394..004313dd,
    /// disassembled), so the other islands' too. Past [`COLLECTED_MAX`] sites the rest are left
    /// out **[port]**.
    fn collect_sites(&self, world: &World<'_>, base: (u32, u32)) -> Collected {
        let home = world.area_at(base);
        let region = world.path_area_at(base);
        let island = self.island_map();
        let mut sites = Collected::default();
        // The world player's list from its head (`DAT_00918374 → +0x450`, each node's `+0xc`).
        for at in world.owner_list(0) {
            let site = &world.units()[crate::map::index(at)];
            let kind = world.resource_type_of(site);
            let mineral = MINERALS.contains(&kind) || site.class == SITE_CLASS;
            if !site.alive || site.owner != 0 || site.amount == 0 || !mineral {
                continue;
            }
            let tile = world.anchor(site);
            let elsewhere = island && world.area_at(tile) != home;
            if !elsewhere && world.object_region(tile) != region {
                continue;
            }
            if sites.count == COLLECTED_MAX {
                sites.left_out += 1;
                continue;
            }
            sites.sites[sites.count] = (site.id, kind);
            sites.count += 1;
        }
        assert!(sites.count <= COLLECTED_MAX, "bounded");
        assert!(sites.list().iter().all(|s| s.0 >> 24 == 0), "world objects");
        sites
    }

    /// The Capitol's center (`PickResourceCenters` 004307a7, after the sort): the player's first
    /// Capitol (`FindClassEntry_0048f8af(0x29)`) is offered to the first center; when that
    /// center does not take it, or there is none, a center with no sites and the Capitol for
    /// its drop site is put first. False when that let another center go.
    fn capitol_center(
        world: &World<'_>,
        (player, distance): (u8, u32),
        centers: &mut Centers,
    ) -> bool {
        use crate::garrison::CAPITOL;
        // The unit manager's Capitol record, its first entry (`PickResourceCenters` 004307a7):
        // buildings stand nearest the base first (`computer::records`).
        let capitol = world.record(player, CAPITOL).next().and_then(|id| world.unit(id)).copied();
        let Some(capitol) = capitol else { return true };
        if centers.count > 0 {
            super::centers::attach(world, (player, distance), &mut centers.centers[0], &capitol);
            if centers.centers[0].drop == capitol.id {
                return true;
            }
        }
        let kept = centers.insert_first(Center { drop: capitol.id, ..Center::default() });
        assert!(centers.centers[0].drop == capitol.id, "the Capitol's own center first");
        assert!(centers.count >= 1, "a center at least");
        kept
    }

    /// Expansion, each think (`FUN_0043f91a` step 5): when the timer has come, enable the first
    /// center that is not, and re-arm. Returns the center enabled, if any.
    pub(super) fn expand(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        now: u32,
    ) -> Option<usize> {
        let player = usize::from(computer.player);
        if now < world.centers[player].expansion_ms {
            return None;
        }
        let centers = &world.centers[player];
        let island = self.island_map();
        let next = (0..usize::from(centers.count)).find(|at| {
            !centers.is_enabled(*at)
                && (!island || !Self::enemy_capitol_shares(world, computer.player, centers, *at))
        });
        if let Some(at) = next {
            world.centers[player].centers[at].enabled = true;
        }
        world.centers[player].expansion_ms = now.saturating_add(self.expansion_delay());
        assert!(next.is_none_or(|at| world.centers[player].is_enabled(at)), "enabled");
        assert!(world.centers[player].expansion_ms >= now, "re-armed ahead");
        assert!(next.is_none_or(|at| at < CENTERS_MAX), "a center slot");
        next
    }

    /// Whether center `at`'s centre shares its area with the Capitol of a player at war with
    /// `player` (`PlanExpansionTownSite` 00430b98's island test: each other player whose
    /// stance toward us is hostile, `+0x9e4`, and each of its Capitols,
    /// `CountPlayerObjectsOfClass_006363cd(0x29)`).
    fn enemy_capitol_shares(world: &World<'_>, player: u8, centers: &Centers, at: usize) -> bool {
        use crate::garrison::CAPITOL;
        let centre = super::centers::centre(world, &centers.centers[at]);
        let area = on_map(world, centre).map_or(0, |c| world.area_at(c));
        let hostile =
            (0..world.player_count()).filter(|o| *o != player && world.at_war(*o, player));
        let shares = hostile
            .flat_map(|other| world.listed_classes(other))
            .any(|(class, u)| class == CAPITOL && world.area_at(world.anchor(u)) == area);
        assert!(at < usize::from(centers.count), "a picked center");
        assert!(player != 0, "the world keeps no centers");
        shares
    }
}

/// `tile` as a tile of the map, if it is one.
pub(super) fn on_map(world: &World<'_>, (x, y): (i32, i32)) -> Option<(u32, u32)> {
    let side = world.map().side();
    let tile = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    let on = tile.0 < side && tile.1 < side;
    assert!(side <= 512, "the largest map");
    assert!(!on || tile.0 < 512, "a tile of the map");
    on.then_some(tile)
}

#[cfg(test)]
mod tests {
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// The drop-off distance is attribute 14's root rounded to nearest, as the setup's `fsqrt`,
    /// `fstp` and `fistp` give it (004320db): 36 and 35 give 6, 30 gives 5, 43 gives 7, and 0
    /// gives 0.
    #[test]
    fn the_drop_distance_is_the_rounded_root() {
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        for (attribute, tiles) in [(36, 6), (35, 6), (30, 5), (42, 6), (43, 7), (0, 0)] {
            let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            attributes[14].first = attribute;
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            assert_eq!(computers.drop_distance(), tiles, "attribute 14 of {attribute}");
        }
    }

    /// A player that starts with its Capitol alone has no base at its first think, so no centers
    /// are picked and its Capitol is not paired for walls (`PickResourceCenters` 004307a7 ends
    /// at 0043083e), but its drop-off distance stands from the setup (004320db), 6 for 36. Its
    /// first citizen then sets the base, and the hunts measure with the 6.
    #[test]
    fn no_base_at_the_first_think_keeps_the_drop_distance() {
        let mut fixture = Fixture::sized(32);
        fixture.classes.resize(56, crate::classes::Class::default());
        fixture.classes[usize::from(crate::garrison::CAPITOL)] = fixture.classes[4];
        let mut world = fixture.world(3);
        world.analyze_map();
        world.spawn(1, crate::garrison::CAPITOL, 30.5, 30.5, None).unwrap();
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[14].first = 36;
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        assert!(!world.base_set(1), "a building sets none");
        let computer = computers.computer(&world, 1);
        computers.first_expansion(&computer, &mut world, 0);
        assert_eq!((world.centers[1].count, world.centers[1].distance), (0, 6), "no centers");
        assert_eq!(world.walls[1].count, 0, "nothing paired");
        world.spawn(1, 2, 27.5, 30.5, None).unwrap();
        assert!(world.base_set(1), "the citizen sets it");
        assert_eq!(world.centers[1].distance, 6, "kept");
    }
}
