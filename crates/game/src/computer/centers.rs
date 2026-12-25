//! A computer player's resource centers as the original keeps them (`player+0xb50`,
//! "EECPResourceCenter_Data", `notes/computer_players.md` 4.1.1 and 4.1.2): each a list of
//! sites, a drop site and an enabled flag.
//!
//! - **A center** (0x1c bytes, `EECPResourceCenter_0048737e`): `+0x08` its sites, world objects
//!   it holds counted references to, in the order they joined (`FUN_004873f0`); `+0x14` its
//!   drop site; `+0x18` enabled. A site stays listed when it runs out or dies: only the
//!   searches look at what is left (`FindResourceUnit` 004886f2: the first site of a type with
//!   something left, `+0x40 > 0`).
//! - **The centre** (`GetCentre` 0048844c) is a tile found afresh each time it is asked. With
//!   two sites or more: the middle of the box their tiles span (`RectangleCenter_0045f734`),
//!   then the tiles of the square around it whose half side is half the box's width (5 at
//!   least, `ListTilesInSquare_006355cc` with the upper ends, x outer), sorted by squared
//!   distance to the middle (`StdSort_Stride8_00488a8d`, the library sort, `crate::stl_sort`);
//!   with one site, or none and a drop site, the ring of tiles just outside its footprint
//!   (`EEGetSquareBlockRing` with the corners, unsorted). The centre is the first of those
//!   tiles on the map with no object listed on it (tile `+0x08`), else the first; (0, 0) for a
//!   center with neither.
//! - **Within the drop-off distance** (`IsWithinDropOffDistance` 00488949): an object's tile
//!   (`+0x1c`, its footprint's low corner) is within the distance of the centre, by squared
//!   distance, strictly.
//! - **The drop site** (`TryAttachDropSite` 0048746d): a center with none takes a building of
//!   its player that is a drop site (`IsDropSiteClass` 00404aee) and no Granary (0x34), when
//!   the squared distance from the building's position to one of its sites' is below the
//!   drop-off distance squared (`DistanceToUnit_00489d06` on the x87). Every center is offered
//!   each building its player gains (`EEComputerPlayer::OnUnitGained` 004306ed), and lets its
//!   drop site go when it dies (`OnUnitKilled`, `ForgetBuilding_00488a74`).
//!
//! The port keeps a site as the object's id with its resource type (`+0x38`) in the top byte,
//! as a world object's id has an empty owner byte. A site that ran out counts on as in the
//! original, whose center holds a reference to it: a unit's slot is never reused, so
//! `World::unit` still gives a deleted one where it stood. Only a game loaded from the
//! original's file can list a site the world never had, which is left out. The
//! drop-off distance is kept with the centers, as the world offers them buildings.

use crate::world::{PLAYER_COUNT_MAX, World};

/// Centers one player keeps (port-only bound: the original's list at `+0xb50` grows). Each but
/// the Capitol's has a site of its own, and one collection keeps as many sites as this. The
/// user's original saves hold 21 to 57 a computer player, an island map's every island's among
/// them; LAN game 491 reached 79. The game stops at one more (`computer::expansion`).
pub const CENTERS_MAX: usize = 1024;
/// Sites one center lists (port-only bound; a center gathers the sites within six tiles).
pub const SITES_MAX: usize = 32;
/// The smallest half side of the square the centre is looked for in (`GetCentre`).
const HALF_MIN: i32 = 5;
/// The largest half side the port lists (port-only bound: a center's sites lie within a few
/// drop-off distances).
const HALF_MAX: i32 = 32;
/// Tiles of the largest square.
const SQUARE_MAX: usize = 65 * 65;
/// Tiles of the largest footprint's ring with its corners.
const RING_MAX: usize = 4 * 16 + 4;
/// The Granary, never a center's drop site.
const GRANARY: u16 = 0x34;
const _: () = assert!(CENTERS_MAX < 1 << 16, "a count in the sixteen bits a save has for it");
const _: () = assert!(SITES_MAX < 256, "a site count fits a byte");
const _: () = assert!(HALF_MAX == 32 && SQUARE_MAX == 65 * 65, "the square of the largest half");

/// One resource center.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Center {
    /// Its sites in joining order: the id with the resource type in the top byte.
    pub sites: [u32; SITES_MAX],
    pub site_count: u8,
    /// Its drop site's id, 0 for none (`+0x14`).
    pub drop: u32,
    pub enabled: bool,
}

impl Default for Center {
    fn default() -> Center {
        let center = Center { sites: [0; SITES_MAX], site_count: 0, drop: 0, enabled: false };
        assert!(center.site_count == 0, "no sites");
        assert!(center.drop == 0, "no drop site");
        center
    }
}

impl Center {
    /// A center founded by `site`, of resource type `kind` (`EECPResourceCenter_0048737e`).
    pub(super) fn founded(site: u32, kind: i32) -> Center {
        let mut center = Center::default();
        let joined = center.push(site, kind);
        assert!(joined, "an empty center has room");
        assert!(center.site_count == 1, "one site");
        center
    }

    /// Site `at`: its id and resource type (0xff for one no resource type names).
    pub fn site(&self, at: usize) -> (u32, u8) {
        assert!(at < usize::from(self.site_count), "a listed site");
        let word = self.sites[at];
        let site = (word & 0x00ff_ffff, u8::try_from(word >> 24).expect("shifted"));
        assert!(site.0 >> 24 == 0, "a world object's id");
        site
    }

    /// The ids of its sites.
    pub fn site_ids(&self) -> impl Iterator<Item = u32> + '_ {
        assert!(usize::from(self.site_count) <= SITES_MAX, "a bounded list");
        self.sites[..usize::from(self.site_count)].iter().map(|word| word & 0x00ff_ffff)
    }

    /// Lists `site` (`FUN_004873f0`); false when the port's list is full.
    pub(super) fn push(&mut self, site: u32, kind: i32) -> bool {
        assert!(site >> 24 == 0, "a world object's id");
        let count = usize::from(self.site_count);
        if count == SITES_MAX {
            return false;
        }
        let kind = u32::from(u8::try_from(kind).unwrap_or(u8::MAX));
        self.sites[count] = site | kind << 24;
        self.site_count += 1;
        assert!(usize::from(self.site_count) <= SITES_MAX, "a bounded list");
        true
    }

    /// Whether `site` is listed (`EECPResourceCenter::Contains` 00487407).
    pub fn contains(&self, site: u32) -> bool {
        let listed = self.site_ids().any(|id| id == site);
        assert!(!listed || self.site_count > 0, "only a listed site");
        listed
    }

    /// The first site of resource type `kind` with something left (`FindResourceUnit`
    /// 004886f2).
    pub fn resource(&self, world: &World<'_>, kind: i32) -> Option<u32> {
        let found = self.site_ids().find(|id| {
            world
                .unit(*id)
                .is_some_and(|site| site.amount > 0 && world.resource_type_of(site) == kind)
        });
        assert!(found.is_none_or(|id| self.contains(id)), "one of its own");
        assert!(usize::from(self.site_count) <= SITES_MAX, "a bounded list");
        found
    }
}

/// One player's resource centers, the drop-off distance they were picked with, and its
/// expansion timer (`+0xee8`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Centers {
    pub count: u16,
    /// The drop-off distance in tiles (`player+0xe10` rooted).
    pub distance: u8,
    pub expansion_ms: u32,
    pub centers: [Center; CENTERS_MAX],
}

/// What it holds, without the room left.
impl core::fmt::Debug for Centers {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(usize::from(self.count) <= CENTERS_MAX, "a bounded list");
        assert!(self.list().len() == usize::from(self.count), "those picked");
        f.debug_struct("Centers")
            .field("distance", &self.distance)
            .field("expansion_ms", &self.expansion_ms)
            .field("centers", &self.list())
            .finish()
    }
}

impl Default for Centers {
    #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
    fn default() -> Centers {
        let centers = Centers {
            count: 0,
            distance: 0,
            expansion_ms: 0,
            centers: [Center::default(); CENTERS_MAX],
        };
        assert!(centers.count == 0, "none picked");
        assert!(centers.centers.iter().all(|c| !c.enabled), "none enabled");
        centers
    }
}

impl Centers {
    /// The picked centers.
    pub fn list(&self) -> &[Center] {
        assert!(usize::from(self.count) <= CENTERS_MAX, "a bounded list");
        &self.centers[..usize::from(self.count)]
    }

    pub fn is_enabled(&self, at: usize) -> bool {
        assert!(at < CENTERS_MAX, "a center slot");
        let enabled = self.centers[at].enabled;
        assert!(!enabled || at < usize::from(self.count), "only picked centers are enabled");
        enabled
    }

    /// Adds `center` at the back; false when the port's list is full.
    pub(super) fn push(&mut self, center: Center) -> bool {
        let count = usize::from(self.count);
        if count == CENTERS_MAX {
            return false;
        }
        self.centers[count] = center;
        self.count += 1;
        assert!(usize::from(self.count) <= CENTERS_MAX, "a bounded list");
        true
    }

    /// Puts `center` first, the others after it (`PointerVectorInsert_00510596` at the begin);
    /// with the port's list full, the last center is let go. Whether none was.
    pub(super) fn insert_first(&mut self, center: Center) -> bool {
        let count = usize::from(self.count);
        let kept = count.min(CENTERS_MAX - 1);
        self.centers.copy_within(0..kept, 1);
        self.centers[0] = center;
        self.count = u16::try_from(kept + 1).expect("bounded");
        assert!(usize::from(self.count) <= CENTERS_MAX, "a bounded list");
        assert!(self.centers[0] == center, "first");
        kept == count
    }

    /// Lets every center go, for a pick at `distance`; the timer stands.
    pub(super) fn clear(&mut self, distance: u8) {
        let count = usize::from(self.count);
        assert!(count <= CENTERS_MAX, "a bounded list");
        self.centers[..count].fill(Center::default());
        (self.count, self.distance) = (0, distance);
        assert!(self.list().is_empty(), "none picked");
    }

    /// Sorts the centers nearest `base` first (`StdSort_00440338` with the comparator
    /// `FUN_0042f4b0`): places are sorted by the library's sort, which moves as the centers
    /// would, and the centers then follow them, no more than one held beside the list.
    pub(super) fn sort_nearest(&mut self, world: &World<'_>, base: (i32, i32)) {
        let count = usize::from(self.count);
        let mut keys = [(0i64, 0u16); CENTERS_MAX];
        for ((key, center), place) in keys.iter_mut().zip(self.list()).zip(0u16..) {
            *key = (rts_engine::points::squared(centre(world, center), base), place);
        }
        crate::stl_sort::sort(&mut keys[..count], &|a, b| a.0 < b.0);
        // Each place takes the center whose key came there, round one ring of places at a time.
        for start in 0..count {
            let first = self.centers[start];
            let mut at = start;
            for _ in 0..count {
                let from = usize::from(core::mem::replace(
                    &mut keys[at].1,
                    u16::try_from(at).expect("bounded"),
                ));
                if from == start {
                    self.centers[at] = first;
                    break;
                }
                self.centers[at] = self.centers[from];
                at = from;
            }
        }
        assert!(keys[..count].iter().zip(0u16..).all(|(key, at)| key.1 == at), "each in place");
        assert!(keys[..count].windows(2).all(|w| w[0].0 <= w[1].0), "nearest first");
    }

    /// The sites of resource type `kind` all the centers list, whatever is left of them, as the
    /// gatherer targets count them (`ComputeGathererTargets_0048d0a2`, each site's `+0x38`).
    pub fn sites_of_kind(&self, kind: usize) -> u32 {
        let kind = u8::try_from(kind).unwrap_or(u8::MAX);
        let mut count = 0u32;
        for center in self.list() {
            for at in 0..usize::from(center.site_count) {
                count += u32::from(center.site(at).1 == kind);
            }
        }
        assert!(count <= u32::try_from(CENTERS_MAX * SITES_MAX).expect("small"), "bounded");
        assert!(kind != u8::MAX || count == 0, "no site of an unnamed type");
        count
    }

    /// Its fields as words, in the order the save and the checksum take them: the counts, the
    /// timer, then each center held, its count and flag, its drop site and its sites.
    pub(crate) fn visit(&self, visit: &mut dyn FnMut(u32)) {
        // The count's low byte, and its high one over the distance.
        let [low, high] = self.count.to_le_bytes();
        visit(u32::from_le_bytes([low, self.distance, high, 0]));
        visit(self.expansion_ms);
        for center in self.list() {
            visit(u32::from(center.site_count) | u32::from(center.enabled) << 8);
            visit(center.drop);
            center.sites[..usize::from(center.site_count)].iter().for_each(|site| visit(*site));
        }
        assert!(usize::from(self.count) <= CENTERS_MAX, "a bounded list");
        assert!(self.list().iter().all(|c| usize::from(c.site_count) <= SITES_MAX), "bounded");
    }

    /// The words [`Centers::visit`] gives.
    pub(crate) fn word_count(&self) -> usize {
        let sites: usize = self.list().iter().map(|c| usize::from(c.site_count)).sum();
        let count = 2 + 2 * usize::from(self.count) + sites;
        assert!(count >= 2, "the header");
        assert!(count <= 2 + CENTERS_MAX * (2 + SITES_MAX), "bounded");
        count
    }

    /// The centers from the words [`Centers::visit`] gives, read by `next`, into `kept` when
    /// there is one, else only checked; how many there are. `None` for a count or a flag no game
    /// makes, or words that run out, `kept` then holding some of them.
    pub(crate) fn read(
        next: &mut dyn FnMut() -> Option<u32>,
        mut kept: Option<&mut Centers>,
    ) -> Option<u16> {
        let [low, distance, high, rest] = next()?.to_le_bytes();
        let count = u16::from_le_bytes([low, high]);
        if rest != 0 || usize::from(count) > CENTERS_MAX {
            return None;
        }
        let expansion_ms = next()?;
        if let Some(centers) = &mut kept {
            centers.clear(distance);
            centers.expansion_ms = expansion_ms;
        }
        for _ in 0..count {
            let mut center = Center::default();
            let fields = next()?;
            let site_count = u8::try_from(fields & 0xff).expect("masked");
            if fields >> 9 != 0 || usize::from(site_count) > SITES_MAX {
                return None;
            }
            (center.site_count, center.enabled) = (site_count, fields >> 8 == 1);
            center.drop = next()?;
            for site in &mut center.sites[..usize::from(site_count)] {
                *site = next()?;
            }
            if let Some(centers) = &mut kept {
                assert!(centers.push(center), "room for as many as were counted");
            }
        }
        assert!(kept.as_ref().is_none_or(|centers| centers.count == count), "every center read");
        assert!(usize::from(count) <= CENTERS_MAX, "a bounded list");
        Some(count)
    }
}

/// An object's tile (`+0x1c`, `+0x20`), [`World::anchor`], signed.
pub(crate) fn object_tile(world: &World<'_>, unit: &crate::units::Unit) -> (i32, i32) {
    let corner = world.anchor(unit);
    let tile = (i32::try_from(corner.0).unwrap_or(0), i32::try_from(corner.1).unwrap_or(0));
    assert!(tile.0 >= 0 && tile.1 >= 0, "a corner on the map's side");
    assert!(tile.0 < 1024 && tile.1 < 1024, "a corner near the map");
    tile
}

/// The squared distance between two tiles (`IntPointSquaredDistance_00409914`).
pub(super) fn squared(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    let distance = dx * dx + dy * dy;
    assert!(distance >= dx * dx, "at least one axis");
    assert!(distance >= dy * dy, "at least the other axis");
    distance
}

/// Whether `tile` is on the map with no object listed on it (`MapGetTileAtPoint_0040dd00`, then
/// the tile's `+0x08` list empty): none replaced this tick either, dead but not yet deleted.
pub(super) fn tile_free(world: &World<'_>, (x, y): (i32, i32)) -> bool {
    let side = i64::from(world.map().side());
    if x < 0 || y < 0 || i64::from(x) >= side || i64::from(y) >= side {
        return false;
    }
    let tile = (u32::try_from(x).expect("checked"), u32::try_from(y).expect("checked"));
    let mut listed = crate::lookup::tile_units();
    let free = world.listed_on(tile, &mut listed) == 0
        && world.apart_on(tile) == 0
        && world.replaced_on(tile).next().is_none();
    assert!(tile.0 < 512 && tile.1 < 512, "a tile of the largest map");
    assert!(side <= 512, "the largest map");
    free
}

/// The first free tile of `tiles`, else the first; `None` for no tiles.
fn first_free(world: &World<'_>, tiles: &[(i32, i32)]) -> Option<(i32, i32)> {
    let found =
        tiles.iter().copied().find(|tile| tile_free(world, *tile)).or(tiles.first().copied());
    assert!(found.is_some() || tiles.is_empty(), "a tile when there are any");
    assert!(tiles.len() <= SQUARE_MAX, "a bounded list");
    found
}

/// The ring just outside a footprint of `size` at `corner`, with its corners
/// (`EEGetBlockRing` 00630c57 with its first flag set): the left and right columns row by row,
/// the bottom and top rows column by column, then the four corners.
fn block_ring((x, y): (i32, i32), size: i32, ring: &mut [(i32, i32); RING_MAX]) -> usize {
    assert!((1..=16).contains(&size), "a footprint");
    let mut count = 0usize;
    for row in y..y + size {
        ring[count] = (x - 1, row);
        ring[count + 1] = (x + size, row);
        count += 2;
    }
    for column in x..x + size {
        ring[count] = (column, y - 1);
        ring[count + 1] = (column, y + size);
        count += 2;
    }
    for corner in [(x - 1, y - 1), (x - 1, y + size), (x + size, y - 1), (x + size, y + size)] {
        ring[count] = corner;
        count += 1;
    }
    assert!(count == 4 * usize::try_from(size).expect("positive") + 4, "the whole ring");
    count
}

/// `center`'s centre (`GetCentre` 0048844c), found afresh.
pub fn centre(world: &World<'_>, center: &Center) -> (i32, i32) {
    let sites = usize::from(center.site_count);
    if sites >= 2 {
        return square_centre(world, center);
    }
    let anchor = if sites == 1 {
        world.unit(center.site(0).0)
    } else if center.drop != 0 {
        world.unit(center.drop)
    } else {
        None
    };
    let Some(anchor) = anchor else { return (0, 0) };
    let size = i32::try_from(world.class_of(anchor).tile_size.clamp(1, 16)).expect("small");
    let mut ring = [(0i32, 0i32); RING_MAX];
    let count = block_ring(object_tile(world, anchor), size, &mut ring);
    let found = first_free(world, &ring[..count]).expect("a ring has tiles");
    assert!(count >= 8, "a ring round a tile at least");
    assert!(sites <= 1, "one site or none");
    found
}

/// The centre of a center with two sites or more: the box's middle, then the nearest free tile
/// of the square around it, in the library sort's order.
fn square_centre(world: &World<'_>, center: &Center) -> (i32, i32) {
    // The box, as `FUN_004164ef` grows it: least and greatest x, least and greatest y.
    let mut bounds: Option<[i32; 4]> = None;
    for id in center.site_ids() {
        let Some(site) = world.unit(id) else { continue };
        let (x, y) = object_tile(world, site);
        bounds = Some(match bounds {
            None => [x, x, y, y],
            Some(b) => [b[0].min(x), b[1].max(x), b[2].min(y), b[3].max(y)],
        });
    }
    let Some([left, right, bottom, top]) = bounds else { return (0, 0) };
    let middle = ((right - left) / 2 + left, (top - bottom) / 2 + bottom);
    let half = ((right - left) / 2).clamp(HALF_MIN, HALF_MAX);
    #[allow(clippy::large_stack_arrays, reason = "the whole square, as the library sort needs")]
    let mut tiles = [(0i32, 0i32); SQUARE_MAX];
    let mut count = 0usize;
    for x in middle.0 - half..=middle.0 + half {
        for y in middle.1 - half..=middle.1 + half {
            tiles[count] = (x, y);
            count += 1;
        }
    }
    crate::stl_sort::sort(&mut tiles[..count], &|a, b| squared(*a, middle) < squared(*b, middle));
    let found = first_free(world, &tiles[..count]).expect("a square has tiles");
    assert!(left <= right && bottom <= top, "a box");
    assert!(squared(found, middle) <= 2 * i64::from(half) * i64::from(half), "inside the square");
    found
}

/// Whether `unit` lies within `distance` of `center`'s centre (`IsWithinDropOffDistance`
/// 00488949).
pub(super) fn within(
    world: &World<'_>,
    center: &Center,
    unit: &crate::units::Unit,
    distance: u32,
) -> bool {
    let reach = i64::from(distance) * i64::from(distance);
    let near = squared(centre(world, center), object_tile(world, unit)) < reach;
    assert!(reach >= 0, "a square");
    assert!(distance <= 64, "a drop-off distance");
    near
}

/// Whether `building` is a drop site a center takes (`IsDropSiteClass` 00404aee, not a
/// Granary).
fn drop_for_center(world: &World<'_>, building: &crate::units::Unit) -> bool {
    let drops = crate::computer::spots::drops_for_center(world, building);
    assert!(usize::from(building.class) < world.rules.classes.len(), "a class");
    assert!(!drops || building.class != GRANARY, "never a Granary");
    drops
}

/// `TryAttachDropSite` (0048746d): `center` of `player`, with no drop site, takes `building`
/// when it is one of the player's drop sites within `distance` of one of its sites. Returns
/// whether it took it.
pub(super) fn attach(
    world: &World<'_>,
    (player, distance): (u8, u32),
    center: &mut Center,
    building: &crate::units::Unit,
) -> bool {
    if center.drop != 0 || building.owner != player || !drop_for_center(world, building) {
        return false;
    }
    // `DistanceToUnit_00489d06`: a mine is measured at its tile's corner.
    let reach = f64::from(distance) * f64::from(distance);
    let near = center.site_ids().any(|id| {
        world.unit(id).is_some_and(|site| world.distance_to_unit(building, site).double() < reach)
    });
    if near {
        center.drop = building.id;
    }
    assert!(!near || center.drop == building.id, "taken");
    assert!(player != 0, "the world keeps no centers");
    near
}

impl World<'_> {
    /// A unit gained by `player` is offered to each of its centers (`EEComputerPlayer::
    /// OnUnitGained` 004306ed, `TryAttachDropSite` for a drop-site class).
    pub(crate) fn centers_gained(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let player = usize::from(unit.owner);
        if player == 0 || player >= PLAYER_COUNT_MAX {
            return;
        }
        self.offer_to_centers(index);
        // Then the unit manager shares a new building's siblings' training with it (0048ee84).
        self.distribute_training(index);
        assert!(usize::from(self.centers[player].count) <= CENTERS_MAX, "a bounded list");
        assert!(unit.owner != 0, "a player's unit");
    }

    /// [`World::centers_gained`] for a building made anew or made finished in a tick, whose gain
    /// (`SetConstructionFinished_005eff65(1, 0, 1)` from `ReplaceUnitForNewOwner_0062f2e5`) comes
    /// at once, before the tick's end registers it: so it is not in its class's record yet, and
    /// takes the waiting training of two others or more. Between ticks the unit was gained as it
    /// was set down (`World::join_placed`). Returns whether it was gained here.
    pub(crate) fn centers_gained_in_play(&mut self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let ticking = self.added.ticking;
        if ticking {
            self.centers_gained(index);
        }
        assert_eq!(self.added.ticking, ticking, "the same tick");
        ticking
    }

    /// Unit `index` offered to each of its player's centers (`TryAttachDropSite` 0048746d): one
    /// gained, or one that replaced another (`EEComputerPlayer::ReplaceUnitsInGroups` 0043d7cc).
    pub(crate) fn offer_to_centers(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let player = usize::from(unit.owner);
        assert!(player != 0 && player < PLAYER_COUNT_MAX, "a player's unit");
        if self.centers[player].count == 0 {
            return;
        }
        let mut centers = self.centers[player];
        let distance = u32::from(centers.distance);
        for center in &mut centers.centers[..usize::from(centers.count)] {
            attach(self, (unit.owner, distance), center, &unit);
        }
        self.centers[player] = centers;
        assert!(usize::from(self.centers[player].count) <= CENTERS_MAX, "a bounded list");
    }

    /// A unit of `player`'s killed lets go of every center it is the drop site of
    /// (`EEComputerPlayer::OnUnitKilled`, `ForgetBuilding_00488a74`).
    pub(crate) fn centers_lost(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        self.centers_forget(unit.owner, unit.id);
    }

    /// The same for unit `id`, which `owner` lost: as it died, or as it was made anew as another
    /// unit (a Settlement filled into a Town Center, or given away), whose old one is killed
    /// too. The new one is offered to the centers at the tick's end
    /// ([`World::offer_to_centers`]), which take a drop site only where they have none.
    pub(crate) fn centers_forget(&mut self, owner: u8, id: u32) {
        let player = usize::from(owner);
        if player == 0 || player >= PLAYER_COUNT_MAX {
            return;
        }
        let count = usize::from(self.centers[player].count);
        for center in &mut self.centers[player].centers[..count] {
            if center.drop == id {
                center.drop = 0;
            }
        }
        assert!(self.centers[player].list().iter().all(|c| c.drop != id), "let go");
        assert!(id != 0, "a unit has an id");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Center, Centers, block_ring};
    use std::vec::Vec;

    /// The centers survive their words, more of them than the port once held (the user's saves
    /// list up to 57), and words no game makes are refused: a count past the list, a flag
    /// beyond 1, a site count past a center's, and words that run out.
    #[test]
    fn centers_round_trip_their_words() {
        let mut centers = Centers { distance: 6, expansion_ms: 4000, ..Centers::default() };
        for id in 0..57 {
            assert!(centers.push(Center::founded(17 + 10 * id, 5)), "room for center {id}");
        }
        centers.centers[0].push(18, 4);
        centers.centers[0].enabled = true;
        centers.centers[1] = Center { drop: 1 << 24 | 3, ..Center::default() };
        let mut words = Vec::new();
        centers.visit(&mut |word| words.push(word));
        assert_eq!(words.len(), centers.word_count());
        let read = |words: &[u32]| {
            let (mut left, mut checked) = (words.iter().copied(), words.iter().copied());
            let mut kept = Centers { distance: 9, ..Centers::default() };
            assert!(kept.push(Center::founded(1, 5)), "what was there goes");
            let count = Centers::read(&mut || left.next(), Some(&mut kept));
            assert_eq!(Centers::read(&mut || checked.next(), None), count, "checked alike");
            count.map(|_| kept)
        };
        assert_eq!(read(&words), Some(centers));
        assert_eq!(centers.sites_of_kind(5), 56);
        assert_eq!(centers.centers[0].site(1), (18, 4));
        assert_eq!(read(&words[..words.len() - 1]), None, "words that run out");
        let mut full = centers;
        while full.push(Center::founded(9000, 5)) {}
        assert_eq!(usize::from(full.count), super::CENTERS_MAX, "past a byte's count");
        let mut many = Vec::new();
        full.visit(&mut |word| many.push(word));
        assert_eq!(read(&many), Some(full), "every one back");
        assert!(!full.insert_first(Center::default()), "the last let go, and told");
        for (at, word) in [(0, 1u32 << 16), (0, 1 << 24), (2, 2 << 8), (2, 33)] {
            let mut bad = words.clone();
            bad[at] = word;
            assert_eq!(read(&bad), None, "word {at}");
        }
    }

    /// The centers sort as the library's sort moves them, those as near as each other included,
    /// whether they are few or more than it sorts by insertion.
    #[test]
    fn centers_sort_as_the_library_moves_them() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.make_room(128);
        let mut world = fixture.world(1);
        for count in [0u32, 1, 9, 60] {
            let mut centers = Centers::default();
            for at in 0..count {
                let (x, y) = (at * 7 % 13, at * 5 % 11);
                let tile = [x, y].map(|v| f32::from(u8::try_from(v).unwrap()) + 40.5);
                let site = world.spawn(0, 1, tile[0], tile[1], None).unwrap();
                assert!(centers.push(Center::founded(site, 5)));
            }
            let near = |c: &Center| rts_engine::points::squared(super::centre(&world, c), (45, 45));
            let mut keyed: Vec<_> = centers.list().iter().map(|c| (near(c), *c)).collect();
            crate::stl_sort::sort(&mut keyed, &|a, b| a.0 < b.0);
            centers.sort_nearest(&world, (45, 45));
            let sorted: Vec<_> = centers.list().iter().map(|c| (near(c), *c)).collect();
            assert_eq!(sorted, keyed, "{count} centers");
        }
    }

    /// The ring round a footprint: the side columns row by row, the rows column by column, then
    /// the corners, as `EEGetBlockRing` lists them with its corner flag.
    #[test]
    fn the_ring_lists_sides_then_corners() {
        let mut ring = [(0, 0); super::RING_MAX];
        let count = block_ring((10, 20), 2, &mut ring);
        assert_eq!(
            ring[..count],
            [
                (9, 20),
                (12, 20),
                (9, 21),
                (12, 21),
                (10, 19),
                (10, 22),
                (11, 19),
                (11, 22),
                (9, 19),
                (9, 22),
                (12, 19),
                (12, 22)
            ]
        );
    }
}
