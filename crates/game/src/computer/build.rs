//! The build manager (`EECPBuildManager`) and the civilization manager's decisions about
//! buildings and epochs (`EECPCivilizationManager`), read in the decompilation
//! (`notes/computer_players.md` 3.3, 3.3.2 and 3.6).
//!
//! The build manager keeps one queue of buildings per epoch, each entry the `dbobjects` type to
//! build. The port keeps them in the computer player's request list, in order: the front of an
//! epoch's queue is its first building request, a rotation moves an entry to the back of the
//! list, and a building's epoch comes from its tech's id as the original files it.
//!
//! - `QueueBuilding` (0046802d): an entry goes to its epoch's queue unless, when not forced, the
//!   same type already waits there or one of that type stands unfinished (Farms excepted).
//! - `Update` (00468540), every 3 s with the Build toggle: for each epoch up to the current one,
//!   the front entry is placed when the player can build and pay for it (and then nothing else
//!   this time, placed or not: a failure goes to the back), or else goes to the back itself.
//! - `PlaceBuilding` (0046580a): a site by type (`FindBuildingSite` 00467b1e), the free citizen
//!   the search for its class finds (`FindNearestCitizen` 0048f41c, `FUN_0048f463`: the site's
//!   area, or for a Dock, a Navy Yard or the epoch's tower land holding a footprint tile), the
//!   foundation and the build order.
//!   Without a site or a builder a Temple, University, Hospital, House, Farm or Granary (and a
//!   second Dock or Navy Yard) is dropped; anything else waits at the back.
//! - `RequestUnits` (0048fb70): a unit request joins an outstanding one of its type, or, when
//!   the player has none of the unit's producers, queues the producers it can build first; with
//!   none it can, the request is dropped.
//! - `CheckBuildingCounts` (0046cd18), about every 30 s with activity 4: for each type the
//!   manager counts, the units waiting on it over its desired number (attributes 30..42, 95,
//!   108, 109) say how many it wants; military buildings keep a minimum by difficulty.
//! - `EveryTwoMinutes` (00465a8e), every 120 s with the build tick: each site not begun with
//!   nobody sent to it is taken up by the citizen holding it in its build queue, or else given
//!   the free citizen nearest it.
//! - The epoch (`Update` 0046e2c7, `AttemptEpochAdvance` 0046c966): only while something waits
//!   for a later epoch or another player is ahead; the epoch is queued as research once its time
//!   has come and its buildings stand, or put off a minute while the player leads.
//!
//! An entry keeps a tile when `QueueBuildingAt` (00468189) gave it one (a House's spot, a lost
//! wall piece's tile), and is placed there without a site search.
//!
//! Stand-ins, each marked in the notes: the anti-aircraft search's third pass takes the ring
//! search, and the counts count the living units afresh. The civic, House and Granary searches
//! are `computer::civic_spots`. The shore search is `computer::shore`, the Airport and
//! anti-aircraft searches `computer::air_sites`; the military search and the
//! towers' centers and gates passes are `computer::spots`, their island pass
//! `computer::tower_sites`.

use super::{Computer, Computers, REQUESTS_MAX, Request};
use crate::techs::{EPOCH_COUNT, Tech};
use crate::world::World;

/// The `dbobjects` types the build manager names.
const BARRACKS: u16 = 0x22;
const TOWN_CENTER: u16 = 0x23;
pub(super) const DOCK: u16 = 0x24;
pub(super) const HOUSE: u16 = 0x25;
const TEMPLE: u16 = 0x27;
const CAPITOL: u16 = 0x29;
pub(super) const FARM: u16 = crate::units::FARM;
const CIVIC: u16 = 0x2b;
pub(super) const TOWER: u16 = 0x2f;
const GRANARY: u16 = 0x34;
const ARCHERY_RANGE: u16 = 0x36;
const UNIVERSITY: u16 = 0x3c;
const HOSPITAL: u16 = 0x3e;
pub(super) const NAVY_YARD: u16 = 0x41;
const AIRPORT: u16 = 0x42;
const AA_GUN: u16 = 0x91;
const AA_MISSILE: u16 = 0x93;
const CYBER_LAB: u16 = 0x24a;
/// The tech the first update asks for (`Update` 0046e2c7): the Time Machine, a wonder of the
/// last epoch, which so waits in the last queue and keeps the player wanting the next epoch.
const FIRST_TECH: i32 = 0x36c4;
/// Wonders (a tech's kind 4) take the search around the base.
const WONDER_KIND: i32 = 4;
/// Spacings the wonder search tries, widest first (`FindBuildingSite` 00467b1e).
const WONDER_SPACINGS: [u32; 5] = [10, 8, 6, 4, 2];
/// The farthest ring the base search walks (`FindSiteAroundBase` 004679b2: 1 to 199).
const BASE_RINGS_MAX: u32 = 200;
/// The types the civilization manager counts, ascending as its map walks them, each with the
/// attribute holding its desired number (the constructor 0046bffc and the setup 00431697).
const COUNTED: [(u16, usize); super::records::COUNTED_KINDS] = [
    (BARRACKS, 30),
    (DOCK, 33),
    (TEMPLE, 39),
    (FARM, 41),
    (TOWER, 95),
    (ARCHERY_RANGE, 31),
    (UNIVERSITY, 38),
    (HOSPITAL, 40),
    (0x3f, 34),
    (0x40, 32),
    (NAVY_YARD, 35),
    (AIRPORT, 36),
    (0x44, 108),
    (0x45, 37),
    (AA_GUN, 109),
    (CYBER_LAB, 42),
];
/// The building types [`COUNTED`] lists.
pub fn counted_kinds() -> impl Iterator<Item = u16> {
    const { assert!(COUNTED.len() == super::records::COUNTED_KINDS, "a count each") };
    COUNTED.iter().map(|(kind, _)| *kind)
}

/// The military types: kept at a minimum by difficulty (`CheckBuildingCounts`).
const MILITARY: [u16; 10] =
    [BARRACKS, DOCK, ARCHERY_RANGE, 0x3f, 0x40, NAVY_YARD, AIRPORT, 0x44, 0x45, CYBER_LAB];
/// The types the military search places (`FindBuildingSite` 00467b1e).
const MILITARY_SITES: [u16; 8] = [BARRACKS, ARCHERY_RANGE, 0x3f, 0x40, 0x43, 0x44, 0x45, CYBER_LAB];
const _: () = assert!(COUNTED[0].0 < COUNTED[15].0, "ascending");
/// Unfinished sites the two-minute pass tends at once (port-only bound; the original's vector
/// grows); past it the rest wait for the next pass. The user's saved games reach more than 64,
/// under 256.
const SITES_MAX: usize = 1024;

/// The queue an entry of tech `id` goes to: an epoch's own id is its index, any other id its
/// thousands less one (`QueueBuilding` 0046802d, `RequestUnits` 0048fb70).
pub(super) fn queue_epoch(id: i32) -> Option<u8> {
    let epoch = if (0..i32::from(EPOCH_COUNT)).contains(&id) { id } else { id / 1000 - 1 };
    let epoch = u8::try_from(epoch).ok().filter(|e| *e < EPOCH_COUNT);
    assert!(epoch.is_none_or(|e| e < EPOCH_COUNT), "one of the fourteen queues");
    assert!(id >= 0 || epoch.is_none() || id > -1000, "a negative id has no queue");
    epoch
}

/// The tech that makes `class`, if any.
pub(super) fn tech_of<'w>(world: &'w World<'_>, class: u16) -> Option<&'w Tech> {
    let kind = world.rules.classes.get(usize::from(class)).filter(|c| c.present)?;
    let tech = crate::techs::find(world.rules.techs, kind.tech_id);
    assert!(tech.is_none_or(|t| t.id == kind.tech_id), "the class's own tech");
    assert!(usize::from(class) < world.rules.classes.len(), "a class");
    tech
}

/// The queue `class` goes to.
pub(super) fn class_epoch(world: &World<'_>, class: u16) -> Option<u8> {
    let epoch = tech_of(world, class).and_then(|t| queue_epoch(t.id));
    assert!(epoch.is_none_or(|e| e < EPOCH_COUNT), "a queue");
    assert!(usize::from(class) < world.rules.classes.len() || epoch.is_none(), "a class");
    epoch
}

/// The square ring of Chebyshev radius `ring` around the origin, `step` of `8·ring`, in the
/// original's order (`ListSquareRingTiles` 00633338): the top row left to right, then the side
/// pairs downward, then the bottom row.
pub(crate) fn square_ring(ring: u32, step: u32) -> (i64, i64) {
    assert!(ring > 0 && step < 8 * ring, "a tile of the ring");
    let (r, s) = (i64::from(ring), i64::from(step));
    let row = 2 * r + 1;
    let offset = if s < row {
        (s - r, r)
    } else if s < row + 2 * (2 * r - 1) {
        let pair = s - row;
        (if pair % 2 == 0 { -r } else { r }, r - 1 - pair / 2)
    } else {
        (s - row - 2 * (2 * r - 1) - r, -r)
    };
    assert!(offset.0.abs() == r || offset.1.abs() == r, "on the ring");
    offset
}

/// `builder` is cleared of goals and given a build goal on `site`, as `PlaceBuilding` and
/// `EveryTwoMinutes` end (00465a1b, 00465bd4; [`World::give_build_goal`]).
pub(crate) fn send_to_site(world: &mut World<'_>, builder: u32, site: u32) {
    let index = world.index_of(builder).expect("a free citizen stands");
    assert!(builder != site, "a citizen and its site");
    if world.scripted(index) {
        world.clear_goals(index);
        let given = world.give_build_goal(index, site, (false, false));
        assert!(given, "a scripted citizen");
    }
}

/// A tile as the world's orders take it.
fn as_tile((x, y): (i64, i64)) -> Option<(u16, u16)> {
    let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    assert!(i64::from(tile.0) == x, "the same column");
    assert!(i64::from(tile.1) == y, "the same row");
    Some(tile)
}

/// The free citizens of `player` (`FUN_0048f3a6`): Citizens and Female Citizens with hit points
/// (`+0x3c` 1 or more, the first test of 0048f7cb), not
/// inside anything, frozen (`+0x33b`) or held by a manager (`+0x341`), idle or gathering, with
/// nothing in its build queue (`FUN_0048f7cb`: the deque's size `u+0x68`).
pub(super) fn free_citizen(player: u8, (unit, citizen): (&crate::units::Unit, bool)) -> bool {
    let idle = matches!(
        unit.order_goal().target,
        crate::behavior::Target::None | crate::behavior::Target::Gather { .. }
    ) && unit.order == crate::units::Order::Idle;
    let queued = unit.build_count > 0 || unit.frozen || unit.computer_hold;
    let stands = unit.alive && unit.hit_points > 0;
    let free = stands && unit.owner == player && citizen && !unit.held && idle && !queued;
    assert!(!free || unit.hit_points >= 1, "a living citizen");
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    free
}

/// Whether `citizen`'s land may build a `class` at `site` (`FUN_0048f463`'s area test): it
/// stands on the site's path area (the records `FUN_00425f16` gives for the site and, through
/// `GetAIAreaAtObjectTile_00492948`, for the citizen's tile, compared as pointers), or, for a Dock, a Navy Yard or the epoch's tower
/// (`FUN_0046d2b1`), a tile of the footprint from `site` is on the tile list of the citizen's
/// continent (`+0x68`, searched by `FindPair_005b41d8`). That list is not the land itself but
/// its shore, and the sea's tiles beside dry land are on it ([`World::on_area_list`]:
/// `FUN_00422fa3` files both the land tile and the water tile it is beside), so a Dock wholly
/// on deep water has its builders ashore. A Farm is not given to a citizen working a Farm (its
/// gather goal's `+0x38`).
fn builds_from(
    world: &World<'_>,
    (unit, class): (&crate::units::Unit, u16),
    site: (u32, u32),
    epoch: u8,
) -> bool {
    let own = world.area_at(unit.tile());
    if world.path_area_at(unit.tile()) == world.path_area_at(site) {
        let farming = matches!(
            unit.order_goal().target,
            crate::behavior::Target::Gather { resource: Some(r), .. }
                if world.unit(r).is_some_and(|r| r.class == FARM)
        );
        return class != FARM || !farming;
    }
    let shore = class == DOCK || class == NAVY_YARD || counted_type(TOWER, epoch) == Some(class);
    let size = world.rules.classes.get(usize::from(class)).map_or(1, |c| c.tile_size.clamp(1, 16));
    assert!(size >= 1, "a footprint");
    assert!(epoch < EPOCH_COUNT, "an epoch");
    let listed = |x: u32, y: u32| match (i32::try_from(x), i32::try_from(y)) {
        (Ok(x), Ok(y)) => world.on_area_list(own, (x, y)),
        _ => false,
    };
    shore
        && own != 0
        && (site.0..site.0 + size).any(|x| (site.1..site.1 + size).any(|y| listed(x, y)))
}

/// The land body a building search keeps to (`GetAreaBodyId_00425f9f` with kind 2, the path
/// area's `+0x86`, as `PlacementTest` 004686e0 and every search that calls it ask): the ground
/// joined without leaving the land's path areas, 0 off every one. Not the continent: a forest
/// can part one continent into two bodies.
pub(super) fn land_body(world: &World<'_>, (x, y): (u32, u32)) -> u16 {
    let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else { return 0 };
    let body = world.body_at((x, y), false);
    assert!(body == 0 || world.path_area_at((x.unsigned_abs(), y.unsigned_abs())) != 0, "a body");
    assert!(x >= 0 && y >= 0, "a tile");
    body
}

/// The free citizens a builder search sorts (port-only bound, above any population).
const BUILDERS_MAX: usize = 2048;

/// A town's id as a request keeps it: 0, no town, past `u16` **[port]**.
pub(super) fn town_word(id: u32) -> u16 {
    let word = u16::try_from(id).unwrap_or(0);
    assert!(word == 0 || u32::from(word) == id, "the id itself");
    assert!(id != 0 || word == 0, "no town");
    word
}

/// Gives the request for `class` made since the list held `before` its `place`. A request made
/// joins the list's end; the producers queued before it are buildings.
pub(super) fn keep_place(
    computer: &mut Computer,
    (before, class): (usize, u16),
    place: (u16, u16),
) {
    let after = usize::from(computer.request_count);
    assert!(after >= before, "nothing taken back");
    assert!(after <= REQUESTS_MAX, "a bounded list");
    let made = computer.requests[before..after].last_mut();
    if let Some(made) = made.filter(|r| !r.building && r.class == class) {
        made.spot = place;
    }
}

impl Computers<'_> {
    /// `FUN_0048f463` (through `FindNearestCitizen` 0048f41c for a site found, `FUN_0048f43f`
    /// for a site standing): the unit manager's free citizens (`FUN_0048f3a6`, in
    /// `CollectCitizens`' order) sorted by the library's sort (`FUN_00491382` with
    /// `FUN_0048e894`: `IntPointSquaredDistance` from each citizen's tile, `+0x1c`, `+0x20`, to
    /// the site's tile, the point floored, `setl`) **[sure, disassembled]**, then walked: on one
    /// of the map's diamond edge lines the first of them, else the first that [`builds_from`]
    /// the site.
    pub(super) fn nearest_builder(
        &self,
        world: &World<'_>,
        player: u8,
        (site, class): ((u16, u16), u16),
    ) -> Option<u32> {
        self.nearest_builder_but(world, player, (site, class), &[])
    }

    /// [`Computers::nearest_builder`] passing over the units in `taken`, which a manager holds
    /// for itself (`u+0x341`, which `FUN_0048f3a6`'s filter `FUN_0048f7cb` refuses).
    pub(super) fn nearest_builder_but(
        &self,
        world: &World<'_>,
        player: u8,
        (site, class): ((u16, u16), u16),
        taken: &[u32],
    ) -> Option<u32> {
        let tile = (u32::from(site.0), u32::from(site.1));
        let edge =
            world.map().tile(tile.0, tile.1).is_some() && world.map().edge_line(tile.0, tile.1);
        let epoch = world.player(player).map_or(0, |p| p.epoch).min(EPOCH_COUNT - 1);
        let point = (i32::from(site.0), i32::from(site.1));
        let mut listed = [(0u32, 0i32); BUILDERS_MAX];
        let mut count = 0usize;
        let filed = self.filed_citizens(world, player);
        for unit in filed {
            // One a load stranded, whose turn to die comes later, stands in the original yet.
            let free = if world.strands_later(unit.id) {
                let standing = crate::units::Unit { alive: true, hit_points: 1, ..*unit };
                free_citizen(player, (&standing, self.citizen(unit)))
            } else {
                free_citizen(player, (unit, self.citizen(unit)))
            };
            if !free || taken.contains(&unit.id) {
                continue;
            }
            let at = super::centers::object_tile(world, unit);
            // `IntPointSquaredDistance` (00409914) answers an `int`.
            let squared = super::centers::squared(at, point);
            let entry = (unit.id, i32::try_from(squared).unwrap_or(i32::MAX));
            crate::room::push("free citizens", &mut listed, &mut count, entry);
        }
        crate::stl_sort::sort(&mut listed[..count], &|a, b| a.1 < b.1);
        let found = listed[..count].iter().find(|(id, _)| {
            edge || world
                .unit(*id)
                .is_some_and(|unit| builds_from(world, (unit, class), tile, epoch))
        });
        let best = found.map(|(id, _)| *id);
        assert!(best.is_none_or(|id| world.unit(id).is_some_and(|u| u.owner == player)));
        assert!(best.is_none_or(|id| !taken.contains(&id)), "never a unit held");
        best
    }

    /// Whether a building of `class` waits in any queue (`FUN_00465640`).
    pub(super) fn building_queued(computer: &Computer, class: u16) -> bool {
        let requests = &computer.requests[..usize::from(computer.request_count)];
        let queued = requests.iter().any(|r| r.building && r.class == class);
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(!queued || requests.iter().any(|r| r.class == class), "found where it waits");
        queued
    }

    /// Whether a unit in the unit manager's record of `class` is unfinished (`FUN_0048eb1f`).
    fn unfinished(world: &World<'_>, player: u8, class: u16) -> bool {
        let unfinished =
            world.record(player, class).any(|id| world.unit(id).is_some_and(|u| u.foundation));
        assert!(player != 0, "the world builds nothing");
        assert!(usize::from(class) < world.rules.classes.len(), "a class");
        unfinished
    }

    /// `QueueBuilding` (0046802d): files a building of `class` in its epoch's queue, at the
    /// front when asked. Not forced, a type already waiting there, or one standing unfinished
    /// (but a Farm), is not filed again. Returns whether it was filed.
    pub(super) fn queue_building(
        computer: &mut Computer,
        world: &World<'_>,
        class: u16,
        (force, front): (bool, bool),
    ) -> bool {
        super::site_handoff::catch_up(computer, world);
        let filed = Self::file_building(computer, world, class, (force, front));
        assert!(!filed || Self::building_queued(computer, class), "filed where it waits");
        assert!(computer.player != 0, "the world queues nothing");
        filed
    }

    /// [`Computers::queue_building`] on the queue as it stands, for a site filed again.
    pub(super) fn file_building(
        computer: &mut Computer,
        world: &World<'_>,
        class: u16,
        (force, front): (bool, bool),
    ) -> bool {
        let Some(queue) = class_epoch(world, class) else { return false };
        // Only the type's own queue is searched (0046802d): one a file left in another does not
        // count.
        let waits = |r: &Request| r.building && r.class == class && r.queue(world) == Some(queue);
        let repeated = computer.requests[..usize::from(computer.request_count)].iter().any(waits)
            || (class != FARM && Self::unfinished(world, computer.player, class));
        let count = usize::from(computer.request_count);
        if !force && repeated {
            return false;
        }
        let request = Request { class, count: 1, building: true, spot: (0, 0), list: 0 };
        let at = if front { 0 } else { count };
        computer.file(at, request);
        super::demand::add_class(computer, world, class, 1);
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert_eq!(computer.requests[at], request, "filed");
        true
    }

    /// `QueueBuildingAt` (00468189): files a building of `class` at the back of its epoch's
    /// queue with the tile it is to go on, whatever already waits or stands (no test at all),
    /// its cost joining the demand. `QueueHouses` (0046d06b) gives it the House's spot and the
    /// wall manager's loss hook (`FUN_00499c79`) a lost piece's tile. Returns whether it was
    /// filed: a class with no queue files nothing.
    pub(super) fn queue_building_at(
        computer: &mut Computer,
        world: &World<'_>,
        class: u16,
        spot: (u16, u16),
    ) -> bool {
        super::site_handoff::catch_up(computer, world);
        let filed = Self::file_building_at(computer, world, class, spot);
        assert!(!filed || Self::building_queued(computer, class), "filed where it waits");
        assert!(computer.player != 0, "the world queues nothing");
        filed
    }

    /// [`Computers::queue_building_at`] on the queue as it stands, for a wall piece lost.
    pub(super) fn file_building_at(
        computer: &mut Computer,
        world: &World<'_>,
        class: u16,
        spot: (u16, u16),
    ) -> bool {
        let count = usize::from(computer.request_count);
        if class_epoch(world, class).is_none() {
            return false;
        }
        let request = Request { class, count: 1, building: true, spot, list: 0 };
        computer.file(count, request);
        super::demand::add_class(computer, world, class, 1);
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert_eq!(computer.requests[count], request, "filed at the back");
        true
    }

    /// `RequestUnits` (0048fb70): asks for `count` units of `class`. An outstanding request of
    /// the type takes the count. Otherwise, with no unit in the unit manager's records of the
    /// unit's producers (`FUN_0048f885`), those it can build (not a Town Center or Capitol) are
    /// queued first, the cheapest first, and with none, nothing is asked. Returns whether the units
    /// were asked for.
    pub(super) fn request_units(
        &self,
        computer: &mut Computer,
        world: &World<'_>,
        (class, count): (u16, u8),
    ) -> bool {
        Self::request_units_of(computer, world, (class, count), Some(self))
    }

    /// [`Computers::request_units`] for producers in `town`, a town's id ([`town_word`]), or in
    /// `region`, an area (0048fb70's third and fourth arguments), 0 for none, which a new request
    /// keeps and one joined does not take. Their askers: a group's requests
    /// (`computer::attack_group`), the filling of a held Town Center (`computer::upgrades`), a
    /// sea explorer's and a lost producer's.
    pub(super) fn request_units_at(
        &self,
        computer: &mut Computer,
        world: &World<'_>,
        (class, count): (u16, u8),
        place: (u16, u16),
    ) -> bool {
        let before = usize::from(computer.request_count);
        let asked = self.request_units(computer, world, (class, count));
        keep_place(computer, (before, class), place);
        let after = usize::from(computer.request_count);
        assert!(after >= before, "asking takes nothing back");
        assert!(asked || count > 0, "a count");
        asked
    }

    /// [`Computers::request_units`], also where no `Computers` is at hand (`computers` none: a
    /// producer's death, `RequeueDeadUnit` 00490866, reached from the world). On an island map
    /// each producer queued first asks for the preferred transport (`FUN_0046d0ef`), to queue
    /// the producer at the front when it is that type, which a building never is; the ask still
    /// runs the Airport search on its timer. `computers` is none only before the computer
    /// players' first step, with no kit lent.
    pub(super) fn request_units_of(
        computer: &mut Computer,
        world: &World<'_>,
        (class, count): (u16, u8),
        computers: Option<&Computers<'_>>,
    ) -> bool {
        assert!(count > 0, "a request asks for something");
        let live = usize::from(computer.request_count);
        if let Some(r) =
            computer.requests[..live].iter_mut().find(|r| !r.building && r.class == class)
        {
            r.count = r.count.saturating_add(u16::from(count)).min(super::ASKED_COUNT_MAX);
            super::demand::add_class(computer, world, class, i32::from(count));
            return true;
        }
        let Some(tech) = tech_of(world, class).copied() else { return false };
        let producers = &tech.producers[..usize::from(tech.producer_count)];
        let mut classes = producers.iter().filter_map(|p| u16::try_from(*p).ok());
        let player = computer.player;
        let mut asked = classes.any(|p| world.record_size(player, p) > 0);
        if !asked {
            let (producers, length) = cheapest_first(world, &tech);
            for producer in producers[..length].iter().copied() {
                let buildable = tech_of(world, producer)
                    .is_some_and(|t| super::research::can_build_tech(world, computer.player, t));
                if buildable {
                    let island = computers.filter(|c| c.island_map());
                    let front = island
                        .is_some_and(|c| c.preferred_transport(computer, world) == Some(producer));
                    Self::queue_building(computer, world, producer, (false, front));
                    asked = true;
                }
            }
        }
        if asked {
            super::demand::add(computer, world, &tech, i32::from(count));
        }
        if asked {
            super::economy::push(
                computer,
                Request { class, count: u16::from(count), building: false, spot: (0, 0), list: 0 },
            );
        }
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
        asked
    }

    /// The civilization manager's first update (`Update` 0046e2c7, `+0x75`): asks for the
    /// Time Machine, as a building when its class is one, else as a unit; then the citizens
    /// wanted join the demand (`computer::demand`).
    pub(super) fn first_update(&self, computer: &mut Computer, world: &World<'_>) {
        computer.updated = true;
        self.ask_for_time_machine(computer, world);
        self.first_demand(computer, world);
        assert!(computer.updated, "once");
        assert!(computer.player != 0, "the world has no civilization manager");
    }

    /// The Time Machine asked for (`Update` 0046e2c7's first part).
    fn ask_for_time_machine(&self, computer: &mut Computer, world: &World<'_>) {
        let Some(tech) = crate::techs::find(world.rules.techs, FIRST_TECH).copied() else {
            return;
        };
        let Ok(object) = u16::try_from(tech.object) else { return };
        let Some(class) = world.rules.classes.get(usize::from(object)).filter(|c| c.present) else {
            return;
        };
        if crate::units::is_building(class) {
            Self::queue_building(computer, world, object, (false, false));
        } else {
            self.request_units(computer, world, (object, 1));
        }
        assert!(tech.id == FIRST_TECH, "the Time Machine's tech");
    }

    /// Whether `player` can build and pay for a `class` now: the computer player's
    /// `CanBuildTech` (slot 21, 004302e9, through `FUN_00555710` with the Citizen as producer, a
    /// count of 1, the price and the limited units' mode 3): no power, and the player's own test
    /// (0055574d, [`World::can_build_tech`]), whose price is the one it pays.
    pub(super) fn can_build(world: &World<'_>, player: u8, class: u16) -> bool {
        let Some(tech) = tech_of(world, class) else { return false };
        let citizen = Some(crate::units::CITIZEN);
        let can = tech.kind != crate::techs::POWER_KIND
            && world
                .can_build_tech(player, (tech, citizen), 1, true, crate::can_build::Limited::Both)
                .is_ok();
        assert!(!can || world.available(player, tech), "only what is open to it");
        assert!(player != 0, "the world builds nothing");
        can
    }

    /// `FindBuilderWithBlockedSite` (0048f09f): the first of the unit manager's citizens
    /// (`FUN_0048f725`, Female Citizens and then Citizens in their records' order)
    /// whose goal is a build goal, waiting for its site to clear (action 4012) or frozen
    /// (`+0x33b`), on a site not finished (`+0x340`) that something else stands on
    /// ([`World::build_site_blocked`], `FUN_0060cdcf`, for the class the goal keeps), with that
    /// class. One a manager holds (`+0x341`, a citizen
    /// of the island expansion) is passed over.
    fn blocked_builder(&self, world: &World<'_>, player: u8) -> Option<(u32, u32, u16)> {
        let waiting = |u: &crate::units::Unit| {
            u.action == crate::behavior::citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR || u.frozen
        };
        let found = self.filed_citizens(world, player).find_map(|u| {
            let crate::behavior::Target::Build { site, class, .. } = u.order_goal().target else {
                return None;
            };
            let site_unit = world.unit(site)?;
            let blocked = !u.computer_hold
                && waiting(u)
                && site_unit.foundation
                && world.build_site_blocked(u.owner, &crate::units::Unit { class, ..*site_unit });
            blocked.then_some((u.id, site, class))
        });
        assert!(found.is_none_or(|(c, s, _)| c != s), "a citizen and its site");
        assert!(player != 0, "the world builds nothing");
        found
    }

    /// `RecoverFailedBuilds` (00465c9f), at each build update: while a citizen waits on a site
    /// something else stands on ([`Computers::blocked_builder`]), the site's entry goes back to
    /// the front of its epoch's queue with its tile (`FUN_00468ba7`), the footprint's low
    /// corner (`+0x1c`, `+0x20`) as a spot found is, the site is killed (slot
    /// 24 with 0, 0, 0), its price through the cost hook is given back for resources 2 to 6
    /// (slots 0x6c and 0x48), and the citizen goes to the base, its goals cleared, with a
    /// location goal at the base's tile as floats, height 0, and PrepareToMove (8000); with no
    /// base it only enters Idle (5000).
    /// A second citizen waiting on the same site finds it dead: the kill does nothing (005ed43f
    /// asks for hit points first), but the entry and the price are given again.
    ///
    /// The class filed and priced is the one the citizen's goal keeps (`+0x4c`, and its node
    /// `+0x44`), not the site's: an epoch that made the site anew as a later class leaves the
    /// goal's, whose entry the player can no longer build, so it goes to the back of its queue
    /// and nothing is laid (sea game 851: tower 463 was asked for as 462).
    fn recover_failed_builds(&self, computer: &mut Computer, world: &mut World<'_>) {
        let player = computer.player;
        for _ in 0..crate::units::UNIT_COUNT_MAX {
            let Some((citizen, site, class)) = self.blocked_builder(world, player) else { break };
            let site_unit = *world.unit(site).expect("a standing site");
            let tile = super::centers::object_tile(world, &site_unit);
            let spot = (u16::try_from(tile.0).unwrap_or(0), u16::try_from(tile.1).unwrap_or(0));
            file_first(computer, Request { class, count: 1, building: true, spot, list: 0 });
            let site_index = world.index_of(site).expect("a standing site");
            // One its builders left at exactly 0 (`Unit::spent`) is as dead to the kill, though it
            // stands on, paid back.
            if site_unit.alive && site_unit.signed_hit_points() != 0 {
                world.unit_mut(site_index).hit_points = 0;
                world.kill_as(site_index, crate::units::Killed::Gone);
                // A wall piece is asked for once more by its loss, now at the back (00499c79).
                super::site_handoff::take_refiled(computer, world);
            }
            world.refund_site(player, class);
            let Some(index) = world.index_of(citizen) else { continue };
            let base = super::gatherers::base_point(world, computer);
            if base.0 == -10_000 || base.1 == -10_000 {
                world.enter(index, crate::behavior::action::IDLE);
                continue;
            }
            world.clear_goals(index);
            #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 512")]
            let point = crate::behavior::Point::exact(base.0 as f32, base.1 as f32, 0.0);
            let high = world.map().side() - 1;
            let held = |v: i32| u16::try_from(v.unsigned_abs().min(high)).unwrap_or(0);
            let target = crate::behavior::Target::Location {
                x: held(base.0),
                y: held(base.1),
                point,
                facing: crate::behavior::Facing::NONE,
            };
            let goal = crate::behavior::Goal { target, player: false, attempts: 0 };
            world.push_goal(index, goal, false);
            world.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
        }
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(self.blocked_builder(world, player).is_none(), "every failed build recovered");
    }

    /// The build manager's update (`Update` 00468540), every 3 s with the Build toggle: the
    /// failed builds recovered (`RecoverFailedBuilds` 00465c9f), then at most one placement,
    /// walking the epochs' queues from the first.
    pub(super) fn build(&self, computer: &mut Computer, world: &mut World<'_>) {
        self.recover_failed_builds(computer, world);
        super::site_handoff::catch_up(computer, world);
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        for current in 0..=epoch.min(EPOCH_COUNT - 1) {
            let count = usize::from(computer.request_count);
            let front = (0..count).find(|at| {
                let r = computer.requests[*at];
                r.building && r.queue(world) == Some(current)
            });
            let Some(at) = front else { continue };
            let request = computer.requests[at];
            remove(computer, at);
            // A failure, or an entry it cannot build yet, goes to the back as it was, its tile
            // kept (`FUN_00468c37` of the entry's three words).
            if Self::can_build(world, player, request.class) {
                if self.place(computer, world, request) {
                    // A building placed takes its cost off the demand (`Update` 00468540).
                    super::demand::remove_class(computer, world, request.class, 1);
                } else {
                    super::economy::push(computer, request);
                }
                break;
            }
            super::economy::push(computer, request);
        }
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        // A unit request may stand at 0 until the unit manager's next pass erases it.
        assert!(
            computer.requests[..usize::from(computer.request_count)]
                .iter()
                .all(|r| r.count > 0 || !r.building),
            "a building is asked for once"
        );
    }

    /// `EveryTwoMinutes` (00465a8e, disassembled): the player's buildings that are foundations
    /// not yet begun (unit slot 22), in the player's list order, each tended in
    /// turn against the unit manager's Citizens and Female Citizens (`FUN_0048f725`). One whose
    /// build goal is on the site (`FUN_004692b1`) leaves it be. Else the first that holds the
    /// site in its build queue (`FUN_00469312`) is, unless its goal is a build goal already,
    /// cleared of goals and set Idle (5000), whose BuildingInBuildQueue takes the queue up.
    /// Else the free citizen the search finds for the site's class (`FUN_0048f43f` →
    /// `FUN_0048f463`, [`Computers::nearest_builder`]) is
    /// given a build goal on it (`EEUGBuildRepair(player, site, 0)`).
    ///
    /// The walk's other test never passes: it asks a building with `+0x340` clear (0x465b16)
    /// whether it is hurt, and `IsHurt` (005edc82) answers no unless `+0x340` is set
    /// (0x5edc97). So a site begun and then left is the repair pass's alone
    /// (`computer::repairs`). Nothing asks whether the site stands: one destroyed before it
    /// was begun is on the list until its body is deleted.
    pub(super) fn tend_sites(&self, computer: &Computer, world: &mut World<'_>) {
        let player = computer.player;
        let mut sites = [0u32; SITES_MAX];
        let mut count = 0usize;
        // The player's list from its head (`+0x450`, each node's `+0xc`), 00465ab5..00465b2a.
        for at in world.owner_list(player) {
            let unit = &world.units()[crate::map::index(at)];
            if !crate::sight::waiting_to_begin(unit) {
                continue;
            }
            if crate::units::is_building(world.class_of(unit)) {
                crate::room::push("sites to tend", &mut sites, &mut count, unit.id);
            }
        }
        for site in sites[..count].iter().copied() {
            self.tend_site(world, player, site);
        }
        assert!(count <= SITES_MAX, "bounded");
        assert!(player != 0, "the world builds nothing");
    }

    /// One site of `tend_sites`.
    fn tend_site(&self, world: &mut World<'_>, player: u8, site: u32) {
        let on_site = |u: &crate::units::Unit| {
            let order = u.order_goal().target;
            matches!(order, crate::behavior::Target::Build { site: s, .. } if s == site)
        };
        if self.filed_citizens(world, player).any(on_site) {
            return;
        }
        let holder = self
            .filed_citizens(world, player)
            // The whole queue, the sites past the unit's own too (`crate::build_spill`).
            .find(|u| world.index_of(u.id).is_some_and(|at| world.queues_site(at, site)));
        if let Some(holder) = holder.copied() {
            if !matches!(holder.order_goal().target, crate::behavior::Target::Build { .. }) {
                let index = world.index_of(holder.id).expect("a living unit is listed");
                world.clear_goals(index);
                world.enter(index, crate::behavior::action::IDLE);
            }
            return;
        }
        let Some(found) = world.unit(site).copied() else { return };
        // The site's own tile, its low corner (`FUN_0048f43f`).
        let (x, y) = world.anchor(&found);
        let Some(tile) = as_tile((x.into(), y.into())) else { return };
        let class = found.class;
        if let Some(builder) = self.nearest_builder(world, player, (tile, class)) {
            send_to_site(world, builder, site);
        }
        assert!(world.unit(site).is_some_and(|s| s.owner == player), "its own site");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// `PlaceBuilding` (0046580a): returns whether the entry is done with (placed or dropped).
    ///
    /// A wall piece (`class+0x612`, not a guard tower `+0x61e`) with a tile is laid there alone,
    /// a line from the tile to itself (`BuildWallLine` 00497c3f); without one it is done with.
    /// Anything else first needs a free citizen at all (`FUN_0048f3a6`: with none the entry
    /// fails and waits, whatever its class), then the entry's tile, or else a site by type
    /// (`FindBuildingSite` 00467b1e), and the free citizen nearest it.
    fn place(&self, computer: &mut Computer, world: &mut World<'_>, request: Request) -> bool {
        let (player, class) = (computer.player, request.class);
        let spot = (request.spot.0 != 0 && request.spot.1 != 0).then_some(request.spot);
        if super::walls::is_line_piece(world, class) {
            if let Some(spot) = spot {
                self.lay_line(computer, world, [spot, spot], (class, false));
            }
            return true;
        }
        let free = self.filed_citizens(world, player).any(|u| free_citizen(player, (u, true)));
        if !free {
            return false;
        }
        let site = spot.or_else(|| self.find_site(computer, world, class));
        let shore = class == DOCK || class == NAVY_YARD;
        let builder = site.and_then(|s| self.nearest_builder(world, player, (s, class)));
        let (Some(site), Some(builder)) = (site, builder) else {
            let dropped = matches!(class, TEMPLE | UNIVERSITY | HOSPITAL | HOUSE | FARM | GRANARY)
                || ((class == DOCK || class == NAVY_YARD) && world.record_size(player, class) > 0);
            return dropped;
        };
        if shore {
            super::shore::lay_shore_foundation(world, (player, builder), class, site);
        } else if class == FARM {
            if let Some(plot) = farm_on(world, site) {
                send_to_site(world, builder, plot);
            } else {
                // No Farm lies there any more (a site filed again with its tile, by a builder's
                // death or a blocked plot, and taken away since): the class goes back to the front
                // without one (`FUN_00468ba7`). The original then makes the goal all the same,
                // with no site, and crashes reading it (0060bb19; `notes/original_bugs.md` 8,
                // seen in NeoEE, game 1120, tick 21,151) **[port: the citizen is left idle]**.
                file_first(
                    computer,
                    Request { class, count: 1, building: true, spot: (0, 0), list: 0 },
                );
                let index = world.index_of(builder).expect("a living citizen is listed");
                world.clear_goals(index);
                world.enter(index, crate::behavior::action::IDLE);
            }
        } else {
            world.place_building(player, builder, class, site);
        }
        assert!(world.unit(builder).is_some_and(|u| u.owner == player), "its own citizen");
        assert!(usize::from(class) < world.rules.classes.len(), "a class");
        true
    }

    /// `FindBuildingSite` (00467b1e): where a `class` goes, by type.
    fn find_site(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        let tech = *tech_of(world, class)?;
        let base = (i64::from(computer.base.0), i64::from(computer.base.1));
        // `FindSiteAroundBase` (004679b2) finds nothing round an unset base.
        if tech.kind == WONDER_KIND {
            if !world.base_set(computer.player) {
                return None;
            }
            let player = (computer.player, self.island_map());
            return WONDER_SPACINGS
                .iter()
                .find_map(|s| around_base(world, player, base, (class, *s)));
        }
        let site = match class {
            _ if MILITARY_SITES.contains(&class) => self.military_site(computer, world, class),
            FARM => farm_plot(world, computer.player),
            GRANARY => self.granary_building_site(computer, world),
            TOWER | 0x148 | 0x1cd..=0x1d2 => self.tower_site(computer, world, class),
            TEMPLE | UNIVERSITY | HOSPITAL | CIVIC => {
                self.civic_building_site(computer, world, class)
            }
            DOCK | NAVY_YARD => self.shore_site(computer, world, class),
            // The anti-aircraft search (`computer::air_sites`), for the epoch's class.
            AA_GUN | AA_MISSILE => {
                let epoch = world.player(computer.player).map_or(0, |p| p.epoch);
                let aa = super::air_sites::anti_aircraft_class(epoch).unwrap_or(class);
                self.anti_aircraft_site(computer, world, aa)
            }
            AIRPORT => self.airport_site(computer, world),
            _ => None,
        };
        assert!(site.is_none_or(|(x, _)| u32::from(x) < world.map().side()), "on the map");
        assert!(tech.object < 0 || tech.object == i32::from(class) || tech.object != 0, "a tech");
        site
    }

    /// `FindTowerSite` (00466ed4), with the base known: on an island map the towns'
    /// continents (`computer::tower_sites`); then, for the epoch's tower, every center's tower
    /// spot (`computer::spots`); then the squares around the player's gates; last, the base
    /// continent's choke points near a town with no such tower in reach
    /// (`computer::choke_towers`).
    fn tower_site(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        // An unset base finds no site at all (00466fb5).
        if !world.base_set(player) {
            return None;
        }
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        let tower = counted_type(TOWER, epoch).unwrap_or(TOWER);
        if let Some(site) = self.island_tower_site(computer, world, (class, tower)) {
            return Some(site);
        }
        if class == tower
            && let Some(site) = self.centers_tower_site(computer, world, class)
        {
            return Some(site);
        }
        let range = world.kind(player, class).range;
        let keep = super::tower_sites::island_keep_out(range);
        let site = Self::gates_tower_site(computer, world, (class, keep))
            .or_else(|| Self::choke_tower_site(computer, world, class));
        assert!(site.is_none_or(|(x, _)| u32::from(x) < world.map().side()), "on the map");
        assert!(epoch < EPOCH_COUNT, "an epoch");
        site
    }
}

/// `request` at the front of its epoch's queue (`FUN_00468ba7`).
fn file_first(computer: &mut Computer, request: Request) {
    let before = computer.request_count;
    computer.file(0, request);
    assert_eq!(computer.request_count, before + 1, "one more");
}

/// `FindSiteAroundBase` (004679b2): square rings from 1 to 199 around the base, each in
/// `ListSquareRingTiles` order (`FUN_00633338`, off-grid tiles left out; an empty ring ends the
/// search), the first tile where `PlacementTest` (004686e0) passes on the base's land with the
/// footprint widened by `spacing`, strict and without the spacing border; the site is half the
/// spacing in. Nothing is searched until the wall manager has laid a gate: the guard reads the
/// civilization manager's `+0x48`, the wall manager, at `+0x44` and `+0x48`, its last gate's
/// tile, which its constructor (00497804) sets to 0 and only the gate step writes, and asks both
/// to be other than 0 (disassembled; `computer::walls`'s `gate`). So a computer player sites no
/// wonder before its first gate.
fn around_base(
    world: &World<'_>,
    (player, island): (u8, bool),
    (bx, by): (i64, i64),
    (class, spacing): (u16, u32),
) -> Option<(u16, u16)> {
    let gate = world.walls[usize::from(player)].gate;
    if gate.0 == 0 || gate.1 == 0 {
        return None;
    }
    let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
    let side = world.map().side();
    let base = (u32::try_from(bx).ok()?, u32::try_from(by).ok()?);
    if base.0 >= side || base.1 >= side {
        return None;
    }
    let body = land_body(world, base);
    let half = spacing / 2;
    let mut tiles = [(0u32, 0u32); 8 * BASE_RINGS_MAX as usize];
    for ring in 1..BASE_RINGS_MAX {
        let count = super::spots::ring_tiles(world, base, ring, &mut tiles);
        if count == 0 {
            break;
        }
        for tile in tiles[..count].iter().copied() {
            let flags = (false, true, island);
            let shape = (tile, size + spacing);
            if super::spots::placement_test(world, (player, body, class), shape, flags) {
                let site = (tile.0 + half, tile.1 + half);
                return Some((u16::try_from(site.0).ok()?, u16::try_from(site.1).ok()?));
            }
        }
    }
    assert!(spacing % 2 == 0, "even spacings");
    assert!(size >= 1, "a footprint");
    None
}

/// The Farm that a Farm order at `site` works on (`PlaceBuilding` 0046580a, from the tile's
/// record, 0040dd00): the last Farm on the tile's list, which has the newest first, whoever's it
/// is, finished or not, and one that fell until it is deleted.
fn farm_on(world: &World<'_>, site: (u16, u16)) -> Option<u32> {
    let tile = (u32::from(site.0), u32::from(site.1));
    assert!(tile.0 < world.map().side() && tile.1 < world.map().side(), "a tile of the map");
    let mut listed = crate::lookup::tile_units();
    let count = world.listed_on(tile, &mut listed);
    let mut units = listed[..count].iter().map(|at| &world.units()[crate::map::index(*at)]);
    let farm = units.rfind(|unit| unit.class == FARM).map(|unit| unit.id);
    assert!(farm.is_none() || count > 0, "one of the tile's");
    farm
}

/// A Farm plot of the player's to finish (`FindBuildingSite` 00467b1e for type 0x2a): its
/// first unfinished Farm at one hit point, in its unit list's order (`+0x450`).
fn farm_plot(world: &World<'_>, player: u8) -> Option<(u16, u16)> {
    let plot = world
        .owner_list(player)
        .map(|at| &world.units()[crate::map::index(at)])
        .find(|u| u.alive && u.class == FARM && u.foundation && u.hit_points == 1)?;
    let (x, y) = world.anchor(plot);
    assert!(plot.owner == player, "its own plot");
    assert!(plot.foundation, "unfinished");
    as_tile((i64::from(x), i64::from(y)))
}

/// The type the manager counts in place of `kind` for the player's epoch: the tower and the
/// anti-aircraft gun of the age (`FUN_0046d2b1`, `FUN_0046d1dd`); none before the guns.
pub(super) fn counted_type(kind: u16, epoch: u8) -> Option<u16> {
    let counted = match (kind, epoch) {
        (TOWER, 0..=1) => Some(TOWER),
        (TOWER, 2) => Some(0x1cd),
        (TOWER, 3..=4) => Some(0x1ce),
        (TOWER, 5..=6) => Some(0x1cf),
        (TOWER, 7..=8) => Some(0x1d0),
        (TOWER, 9..=11) => Some(0x1d1),
        (TOWER, _) => Some(0x1d2),
        (AA_GUN, 9..=11) => Some(AA_GUN),
        (AA_GUN, 12..=13) => Some(AA_MISSILE),
        (AA_GUN, _) => None,
        _ => Some(kind),
    };
    assert!(counted.is_none() || kind == AA_GUN || counted.is_some_and(|c| c >= kind));
    assert!(epoch < EPOCH_COUNT || kind != TOWER, "an epoch");
    counted
}

/// A number for each type counted ([`COUNTED`]), and for each player.
type KindCount = [i32; super::records::COUNTED_KINDS];
pub(super) type KindCounts = [KindCount; crate::world::PLAYER_COUNT_MAX];

impl Computers<'_> {
    /// The civilization manager's count for the counted type `kind` (the map at `+8`, kept by
    /// `FUN_0046c777`: one more for each unit the player gains, from the load's walk 0046db0e
    /// and the creation hook `ChooseRally` 0046e0b9, one less for each it loses,
    /// `CivManagerOnUnitAttacked` 0046e246; objects 0x104 and 0xdf never counted,
    /// `FUN_0046efcf`). Each unit that is not a building counts for the Farm, University,
    /// Temple, Hospital and Tower; one that is neither a building nor a Citizen or Female
    /// Citizen also for each counted type that produces it; a building other than a Farm or an
    /// anti-aircraft gun counts for the AA Gun. Read again 2026-11-27: the port took it for the
    /// outstanding requests.
    /// The port counts them afresh, the units told of and not lost ([`World::gained_units`]): one
    /// made in the running tick is not counted until its end.
    fn waiting_on(world: &World<'_>, player: u8, kind: u16) -> i32 {
        assert!(player != 0, "the world counts nothing");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Self::waiting_among(world, world.gained_units(player), kind)
    }

    /// What `units` alone add to the units waiting on `kind` (`FUN_0046c777`).
    fn waiting_among<'u>(
        world: &World<'_>,
        units: impl Iterator<Item = &'u crate::units::Unit>,
        kind: u16,
    ) -> i32 {
        let civil = matches!(kind, FARM | UNIVERSITY | TEMPLE | HOSPITAL | TOWER);
        let mut count = 0i32;
        for unit in units {
            // An object no tech makes counts for nothing (`FUN_0046c777` asks its node first).
            let Some(tech) = tech_of(world, unit.class) else { continue };
            if matches!(unit.class, 0x104 | 0xdf) {
                continue;
            }
            let building = crate::units::is_building(world.class_of(unit));
            let citizen =
                unit.class == crate::units::CITIZEN || unit.class == crate::units::FEMALE_CITIZEN;
            // A unit can count twice: a Temple's priest for the Temple and as its product.
            let produced = !building && !citizen && tech.produced_by(kind);
            let guarded =
                building && kind == AA_GUN && !matches!(unit.class, FARM | AA_GUN | AA_MISSILE);
            count += i32::from(civil && !building) + i32::from(produced) + i32::from(guarded);
        }
        assert!(count >= 0, "a count");
        count
    }

    /// Counts a second time the units each player of `loaded` (a bit each) has as its saved game
    /// loads, as the original does ([`World::count_loaded_twice`]): once as `RTSPlayer::Load`
    /// (0055fc01) adds the units it has read (`AddPendingUnits` 00554584, slot 48 0043f702 to
    /// `ChooseRally` 0046e0b9), and once in the load's walk (0046db0e). Slot 48 asks the Active
    /// toggle, but the player's own fields are read after its units (004321de, `+0xef9` at
    /// 004323a5), so the toggle is still its constructor's, on (00431733), whatever the file has.
    /// Both count every body the save holds too, one about to be deleted (Dead) among them, which
    /// died before it, so that no loss takes them off: a dead ship asks for its Dock twice for
    /// good. So are the units the load strands ([`Computers::stranded_counts`], `stranded`),
    /// which die at the end of the set-up, once both have counted them: their loss takes one off
    /// for a player that is active by then (0043f74c), and each of its own goes on counting once
    /// (deathmatch 166's save at 24,000: NeoEE counts one more for player 5 and two more for
    /// player 7, who lose one unit and two); an inactive one's go on counting twice.
    pub(super) fn count_loaded(world: &mut World<'_>, loaded: u32, stranded: &KindCounts) {
        for player in (1u8..).take(crate::world::PLAYER_COUNT_MAX - 1) {
            if loaded >> player & 1 == 0 {
                continue;
            }
            let active = world.ai_toggle(player, crate::world::AI_ACTIVE);
            // The stranded lie among them still.
            let bodies = |u: &&crate::units::Unit| u.owner == player && !u.alive && !u.deleted;
            let mut counts = COUNTED.map(|(kind, _)| {
                let dead = world.units().iter().filter(bodies);
                Self::waiting_on(world, player, kind) + 2 * Self::waiting_among(world, dead, kind)
            });
            for (count, lost) in counts.iter_mut().zip(stranded[usize::from(player)]) {
                assert!(*count >= 2 * lost, "the stranded are among the dead, counted twice");
                *count -= i32::from(active) * lost;
            }
            world.count_loaded_twice(player, counts);
            if !active {
                world.count_stands(player, true);
            }
        }
        assert!(loaded & 1 == 0, "the world is no computer player");
        assert_eq!(COUNTED[0].0, BARRACKS, "the first type counted");
    }

    /// What `player`'s own units add to each counted type.
    pub(super) fn units_count(world: &World<'_>, player: u8) -> KindCount {
        assert!(player != 0, "the world counts nothing");
        let counts = COUNTED.map(|(kind, _)| Self::waiting_on(world, player, kind));
        assert!(counts.iter().all(|count| *count >= 0), "each unit adds or does nothing");
        counts
    }

    /// What the units a load stranded add once to each player's counts, asked before the records
    /// are built, which takes them out ([`World::stranded_waiting`]).
    pub(super) fn stranded_counts(world: &World<'_>) -> KindCounts {
        let mut counts = [[0; super::records::COUNTED_KINDS]; crate::world::PLAYER_COUNT_MAX];
        for (player, row) in (0u8..).zip(&mut counts) {
            for (count, (kind, _)) in row.iter_mut().zip(COUNTED) {
                let lost = world.stranded_waiting().filter(|u| u.owner == player);
                *count = Self::waiting_among(world, lost, kind);
            }
        }
        let any = world.stranded_waiting().next().is_some();
        assert!(any || counts.iter().flatten().all(|c| *c == 0), "none stranded, none counted");
        assert!(world.stranded_waiting().all(|u| !u.alive), "dead already");
        counts
    }

    /// The fewest military buildings of a kind (`+0xdd8..+0xdec`): attribute 103 on easy, 106
    /// on medium and 104 on hard, the first value, or the second in a deathmatch.
    pub(super) fn military_minimum(&self) -> i32 {
        let id = match self.difficulty {
            super::Difficulty::Easy => 103,
            super::Difficulty::Medium | super::Difficulty::Other => 106,
            super::Difficulty::Hard => 104,
        };
        let a = self.attributes[id];
        let minimum = if self.deathmatch { a.second } else { a.first };
        assert!((103..=106).contains(&id), "the minimum's attributes");
        assert!(self.attributes.len() > id, "read by id");
        minimum
    }

    /// `CheckBuildingCounts` (0046cd18), with the Build toggle and activity 4: for each type
    /// counted, of the player's epoch or earlier, the number wanted is the units waiting on it
    /// over its desired number, rounded up and held to the cap. A military type with none
    /// standing takes its minimum, else one more (the shortfall in a deathmatch) while short; a
    /// civil type one more while short. Farms count only when finished, and with no plot left
    /// unfinished a Granary is queued instead. Returns whether it looked.
    pub(super) fn check_building_counts(&self, computer: &mut Computer, world: &World<'_>) -> bool {
        let player = computer.player;
        if !world.ai_toggle(player, crate::world::AI_BUILD) || !Self::on(computer, 4) {
            return false;
        }
        super::site_handoff::catch_up(computer, world);
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        // What stood of the type last counted (`[ebp-0xc]`): the Farm reads the one before it
        // when it has no record of its own.
        let mut standing = 0i32;
        for (place, (kind, attribute)) in COUNTED.into_iter().enumerate() {
            let Some(class) = counted_type(kind, epoch) else { continue };
            // The type's tech node: not obsolete (node slot 2) and of the player's epoch or
            // before (`+0x14`).
            let Some(tech) = tech_of(world, class) else { continue };
            if tech.epoch > epoch || world.tech_obsolete(player, tech.id) {
                continue;
            }
            let desired = self.attributes[attribute].first.max(1);
            let cap = if kind == TOWER {
                self.attributes[attribute].second
            } else {
                // `_ftol` truncates the float (the setup 00431697).
                #[allow(clippy::cast_possible_truncation, reason = "a small count")]
                let cap = self.attributes[attribute].third as i32;
                cap
            };
            let waiting =
                Self::waiting_on(world, player, kind) + world.counted_twice(player, place);
            // One more for any rest (0046ce46 to 0046ce57), one below none too: units an inactive
            // player gained and lost once active again leave the count there.
            let mut want = waiting / desired + i32::from(waiting % desired != 0);
            if cap > 0 && cap < want {
                want = cap;
            }
            let (queue, granary) =
                self.shortfall(computer, world, (kind, class), (want, &mut standing));
            if queue == 0 || Self::building_queued(computer, class) {
                continue;
            }
            if granary {
                if !Self::building_queued(computer, GRANARY) {
                    Self::queue_building(computer, world, GRANARY, (true, false));
                }
                continue;
            }
            for _ in 0..queue {
                Self::queue_building(computer, world, class, (true, false));
            }
        }
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(epoch < EPOCH_COUNT, "an epoch");
        true
    }

    /// How many of `class` to queue against `want`, and whether a Granary goes instead
    /// (`CheckBuildingCounts` 0046cd18). What stands is the unit manager's record of the type
    /// (`FUN_0048f885`, foundations counted), left in `standing`. Farms: with fishing (`+0xefa`)
    /// what stands is what is wanted, so none are; with a record of Farms only finished ones
    /// stand; with no record nothing is counted, and what stood of the type counted before (the
    /// Temple, or an earlier one while the Temple is of a later epoch) is read again
    /// (0046ce8d jumps past the count to 0046cee3). With no Farm unfinished a Granary is wanted
    /// in its place. A
    /// military type with none standing takes its minimum, else one more (the shortfall in a
    /// deathmatch) while short; none on a map whose characteristics have bit 2 for a Dock or a
    /// Navy Yard, and no Airport before the first attack (`+0xf05`). A civil type one more while
    /// short.
    fn shortfall(
        &self,
        computer: &Computer,
        world: &World<'_>,
        (kind, class): (u16, u16),
        (want, standing): (i32, &mut i32),
    ) -> (i32, bool) {
        let player = computer.player;
        if class == FARM {
            if world.gatherers[usize::from(player)].fishing {
                *standing = want;
                return (0, false);
            }
            if !world.record_made(player, FARM) {
                let short = want >= 1 && want > *standing;
                return (i32::from(short), short);
            }
            let mut finished = 0i32;
            let mut unfinished = 0i32;
            for unit in world.record(player, FARM).filter_map(|id| world.unit(id)) {
                if unit.foundation {
                    unfinished += 1;
                } else {
                    finished += 1;
                }
            }
            *standing = finished;
            let short = want >= 1 && want > finished;
            assert!(finished >= 0 && unfinished >= 0, "counts");
            return (i32::from(short), short && unfinished == 0);
        }
        let have = i32::try_from(world.record_size(player, class)).unwrap_or(i32::MAX);
        *standing = have;
        if !MILITARY.contains(&class) {
            return (i32::from(want >= 1 && want > have), false);
        }
        let mut queue = match have {
            0 => self.military_minimum(),
            _ if have < want && self.deathmatch => want - have,
            _ => i32::from(have < want),
        };
        // No Dock or Navy Yard on a map whose characteristics have bit 2.
        if self.map_characteristics & 2 == 2 && (class == DOCK || class == NAVY_YARD) {
            queue = 0;
        }
        // The Airport waits for the first attack: `+0xf05` is set when the attack timer is
        // re-armed after it (`SetNextAttackTime` 0043dd2f).
        if kind == AIRPORT && !computer.attacked_once {
            queue = 0;
        }
        assert!(queue >= 0 || self.military_minimum() < 0, "a count");
        assert!(have >= 0, "a count");
        (queue.max(0), false)
    }

    /// The highest epoch of the human players (`HighestEpochOfLivingPlayers` 0046d436), which
    /// the epoch's tests compare with; the computer players are never counted.
    fn highest_other_epoch(world: &World<'_>, player: u8) -> u8 {
        let highest = Self::highest_human_epoch(world);
        assert!(highest < EPOCH_COUNT, "an epoch");
        assert!(player != 0, "a player asks");
        highest
    }

    /// Whether anything waits for an epoch past the player's (`HasBuildingQueuedForLaterEpoch`
    /// 00467ff5, `HasResearchQueuedForLaterEpoch` 00485ef7, `HasUnitRequestedForLaterEpoch`
    /// 0048fa7d), or a human player is ahead (`IsBehindInEpoch` 0046d485).
    pub(super) fn wants_next_epoch(computer: &Computer, world: &World<'_>) -> bool {
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        let later = |class: u16| class_epoch(world, class).is_some_and(|e| e > epoch);
        let requests = &computer.requests[..usize::from(computer.request_count)];
        let buildings =
            requests.iter().any(|r| r.building && r.queue(world).is_some_and(|e| e > epoch));
        let research = &world.research[usize::from(player)];
        let researching = research.queue[..usize::from(research.queued)].iter().any(|p| {
            super::research::queue_of(&world.rules.techs[usize::from(*p)])
                .is_some_and(|e| e > epoch)
        });
        let units = requests.iter().any(|r| !r.building && later(r.class));
        let behind = epoch < Self::highest_other_epoch(world, player);
        assert!(epoch < EPOCH_COUNT, "an epoch");
        assert!(usize::from(research.queued) <= super::research::QUEUED_MAX, "bounded");
        buildings || researching || units || behind
    }

    /// `AttemptEpochAdvance` (0046c966): once the epoch's time has come, with the next epoch's
    /// buildings standing, the epoch goes to the research queue, unless the Ignore toggle is
    /// off and every human is behind (then it waits a minute: a computer player never leads the
    /// humans by more than an epoch, and with none goes no further than epoch 1);
    /// without them, they are queued (with activity 0).
    pub(super) fn attempt_epoch_advance(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        now: u32,
    ) {
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        if epoch >= world.highest_epoch(player) || now < computer.epoch_ms {
            return;
        }
        let next = epoch + 1;
        let Some(position) = world.epoch_tech(next) else { return };
        let required = i32::from(world.rules.techs[usize::from(position)].advance_required);
        let counted = world.player(player).map_or(0, |p| p.epoch_progress[usize::from(next)]);
        let need = required - i32::from(counted);
        if need >= 1 {
            if !computer.waiting && Self::on(computer, 0) {
                self.queue_epoch_buildings(computer, world, need);
                computer.waiting = true;
            }
            return;
        }
        computer.waiting = false;
        Self::drop_obsolete_requests(computer, world, next);
        let ignoring = world.ai_toggle(player, crate::world::AI_IGNORE);
        if !ignoring && Self::highest_other_epoch(world, player) < epoch {
            computer.epoch_ms = now.saturating_add(60_000);
            return;
        }
        // `QueueResearch` (00485f57) makes its tests first: the candidate test, which an epoch
        // from 1 passes, and a record of a producer, the Town Center or the Capitol, neither of
        // which it asks for when there is none, so with neither the epoch is not filed. The
        // advance is marked (`+0x78`) whatever came of it, so with neither it never ends.
        let tech = world.rules.techs[usize::from(position)];
        let filed =
            super::research::candidate(world, &tech) && self.producer_asked(computer, world, &tech);
        if filed {
            super::research::queue_epoch(world, player, position);
        }
        computer.advancing = true;
        assert!(next < EPOCH_COUNT, "an epoch");
        assert!(world.rules.techs[usize::from(position)].is_epoch(), "the epoch's own tech");
    }

    /// The clean-ups once the next epoch's requirement is met (`AttemptEpochAdvance` 0046c966):
    /// in the queues of the epochs before `next`, every unit request (`FUN_0048feb9`) and every
    /// building entry (`FUN_00468386`) whose class's tech ends before `next` (the node's
    /// `+0x18`, [`Tech::end_epoch`]) is erased. The unit manager also takes the erased count
    /// off its personnel requests' empty slots of the class (`FUN_004825c6`,
    /// `personnel::remove_empty_slots`).
    ///
    /// A building entry no tech makes, as the old walls of the campaigns' files, stays **[port]**:
    /// the original reads `+0x18` of the node it has not (`GetTechTreeNode` 004019a1 gives none),
    /// which would stop the game.
    fn drop_obsolete_requests(computer: &mut Computer, world: &mut World<'_>, next: u8) {
        let before = computer.request_count;
        let mut at = 0usize;
        for _ in 0..REQUESTS_MAX {
            if at >= usize::from(computer.request_count) {
                break;
            }
            let request = computer.requests[at];
            let Request { class, count, building, .. } = request;
            let early = request.queue(world).is_some_and(|q| q < next);
            let ended = tech_of(world, class).is_some_and(|t| t.end_epoch < next);
            if early && ended {
                remove(computer, at);
                if !building {
                    let player = computer.player;
                    super::personnel::remove_empty_slots(world, player, class, u32::from(count));
                }
            } else {
                at += 1;
            }
        }
        assert!(computer.request_count <= before, "only erased");
        assert!(next < EPOCH_COUNT, "an epoch");
    }

    /// What an epoch still needs (`FUN_004860d6`). The candidates are the techs of the player's
    /// epochs, newest first, that make an object (not a Town Center, Capitol, Farm, Settlement
    /// or Granary), count toward the next epoch and are of neither kind 4 (wonders) nor 6, each
    /// ranked by its price to the player (resources 2 to 6) and kept when the player could build
    /// it with that price added to its stock ([`epoch_price`]). With none kept,
    /// they are taken without that test, priced 0; with none at all, the epoch is simply
    /// counted toward `need` times (`CountTowardAdvance` 005bd9b8). The list is sorted by price
    /// (the library sort on the price alone, `StdSort_Stride8_00486c7f`, disassembled
    /// **[sure]**: ties keep their order in sixteen or fewer). The cheapest not
    /// yet researched are chosen, `need` of them; short of that, the list is taken again from
    /// its cheapest, repeating, and everything is then queued forced. Each chosen building is
    /// queued (`QueueBuilding(object, force, 0)`), anything else asked for as a unit.
    fn queue_epoch_buildings(&self, computer: &mut Computer, world: &mut World<'_>, need: i32) {
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        let (ranked, count) = epoch_candidates(world, player, epoch);
        if count == 0 {
            let next = usize::from(epoch) + 1;
            if epoch < world.highest_epoch(player) && next < usize::from(EPOCH_COUNT) {
                let progress = &mut world.player_state_mut(player).epoch_progress[next];
                *progress = progress.saturating_add(u8::try_from(need.clamp(0, 255)).unwrap_or(0));
            }
            return;
        }
        let mut chosen = [0u16; 16];
        let mut chose = 0usize;
        let wanted = usize::try_from(need.clamp(0, 16)).unwrap_or(0);
        for (_, position) in ranked[..count].iter().copied() {
            let tech = &world.rules.techs[usize::from(position)];
            let class = u16::try_from(tech.object)
                .ok()
                .and_then(|o| world.rules.classes.get(usize::from(o)));
            if chose < wanted
                && !world.researched(player, position)
                && class.is_some_and(|c| c.present)
            {
                chosen[chose] = position;
                chose += 1;
            }
        }
        let force = chose < wanted;
        for at in 0..wanted.saturating_sub(chose) {
            chosen[chose] = ranked[at % count].1;
            chose += 1;
        }
        for position in chosen[..chose].iter().copied() {
            let tech = world.rules.techs[usize::from(position)];
            let Ok(object) = u16::try_from(tech.object) else { continue };
            let building =
                world.rules.classes.get(usize::from(object)).is_some_and(crate::units::is_building);
            if building {
                Self::queue_building(computer, world, object, (force, false));
            } else {
                self.request_units(computer, world, (object, 1));
            }
        }
        assert!(chose <= wanted.max(1), "no more than needed");
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
    }
}

/// The producers of `tech` that `RequestUnits` (0048fb70) may queue, not a Town Center or
/// Capitol and each with a tech, sorted as it sorts them (`StdSort_00491493` by
/// `CompareUnitTypesByTotalCost` 00491e5a): by the raw costs of resources 2 to 6 summed, ties
/// as listed.
fn cheapest_first(world: &World<'_>, tech: &Tech) -> ([u16; crate::techs::PRODUCERS_MAX], usize) {
    let mut listed = [0u16; crate::techs::PRODUCERS_MAX];
    let mut count = 0usize;
    for producer in &tech.producers[..usize::from(tech.producer_count)] {
        let class = u16::try_from(*producer).ok().filter(|p| *p != TOWN_CENTER && *p != CAPITOL);
        if let Some(class) = class.filter(|p| tech_of(world, *p).is_some()) {
            listed[count] = class;
            count += 1;
        }
    }
    let total = |class: u16| {
        tech_of(world, class).map_or(0i64, |t| t.costs[2..].iter().map(|c| i64::from(*c)).sum())
    };
    crate::stl_sort::sort(&mut listed[..count], &|a, b| total(*a) < total(*b));
    assert!(count <= usize::from(tech.producer_count), "only filtered");
    assert!(listed[..count].is_sorted_by_key(|c| total(*c)), "the cheapest first");
    (listed, count)
}

/// Techs [`epoch_candidates`] ranks at most (the shipped tree has twenty).
const RANKED_MAX: usize = 128;

/// The techs that may count toward `player`'s next epoch (`FUN_004860d6`), each with its price,
/// in the epochs' order from `epoch` down, sorted by price: the library sort
/// (`StdSort_Stride8_00486c7f`) on the price alone (`jl` at 00486e9f, the partition 00486f8a
/// comparing the first word only), so ties keep their order in sixteen or fewer. Those the
/// player could build at that price ([`epoch_price`]), else all of them priced 0.
fn epoch_candidates(world: &World<'_>, player: u8, epoch: u8) -> ([(i32, u16); RANKED_MAX], usize) {
    let mut ranked = [(0i32, 0u16); RANKED_MAX];
    let mut count = 0usize;
    for priced in [true, false] {
        for current in (0..=epoch).rev() {
            for (position, tech) in world.rules.techs.iter().enumerate() {
                if tech.epoch != current || !epoch_candidate(tech) {
                    continue;
                }
                let price = if priced { epoch_price(world, player, tech) } else { Some(0) };
                let Some(price) = price else { continue };
                let entry = (price, u16::try_from(position).expect("a tech position"));
                crate::room::push("techs of an epoch", &mut ranked, &mut count, entry);
            }
        }
        if count > 0 {
            break;
        }
    }
    crate::stl_sort::sort(&mut ranked[..count], &|a, b| a.0 < b.0);
    assert!(count <= ranked.len(), "bounded");
    assert!(ranked[..count].windows(2).all(|w| w[0].0 <= w[1].0), "sorted by price");
    (ranked, count)
}

/// What `tech` costs `player` at a Citizen (`GetCost(slot, 0x20, 1.0)` summed over resources 2 to
/// 6, the class's cuts in and the cost hook out), when the player could build it with that price,
/// through the hook, added to its stock (`FUN_00485c8f`: `CanBuildTech` at the tech's first
/// producer, one of it, with the price and both counts of limited units); `None` when it could
/// not.
fn epoch_price(world: &World<'_>, player: u8, tech: &Tech) -> Option<i32> {
    let limited = crate::can_build::Limited::Both;
    let first = tech.producers[..usize::from(tech.producer_count)].first();
    let first = first.and_then(|p| u16::try_from(*p).ok());
    // A computer player's slot 21 turns powers away (004302e9).
    let open = tech.kind != crate::techs::POWER_KIND
        && world.can_build_tech(player, (tech, first), 1, false, limited).is_ok();
    let class =
        u16::try_from(tech.object).ok().filter(|c| usize::from(*c) < world.rules.classes.len())?;
    let price = world.price_at(player, class, tech, Some(crate::units::CITIZEN));
    let lent = world.adjusted(player, &price);
    let asked = world.adjusted(player, &world.price_at(player, class, tech, first));
    let stock = world.player(player)?.stockpile;
    let paid = (2..asked.len())
        .all(|slot| i64::from(asked[slot]) <= i64::from(stock[slot]) + i64::from(lent[slot]));
    let total: i32 = price[2..].iter().sum();
    assert!(player != 0, "the world advances nowhere");
    assert!(total >= 0, "a price is not negative");
    (open && paid).then_some(total)
}

/// Whether `tech` is one `FUN_004860d6` may choose for the next epoch: it makes an object that
/// is not a Town Center, Capitol, Farm, Settlement or Granary (0x23, 0x29 to 0x2b, 0x34),
/// counts toward the next epoch (`+0x7d`), and is of neither kind 4 nor 6.
fn epoch_candidate(tech: &Tech) -> bool {
    let excluded = matches!(tech.object, -1 | 0x23 | 0x29..=0x2b | 0x34);
    let candidate = tech.object >= 0
        && !excluded
        && tech.counts_toward_next_epoch
        && tech.kind != WONDER_KIND
        && tech.kind != 6;
    assert!(!candidate || tech.object != i32::from(TOWN_CENTER), "never a town center");
    assert!(!candidate || tech.counts_toward_next_epoch, "only what counts");
    candidate
}

/// A town's density (`GetDensity` 004882ec, disassembled): over the town's morale-from-buildings
/// area (kind 5, `EEAEMoraleFromBuildings`), the player's unfinished Houses standing in the
/// square of its radius around the town's middle (`FUN_00488eb3` with `FUN_00489051`: object
/// 0x25, `+0x340` clear, hit points above 0, their footprints' low corners `+0x1c`, `+0x20`
/// from the middle less the rounded reach to one short of it above), plus the area's own count
/// (slot 19, 00664202, right after slot 17 counts again what is marked dirty:
/// [`World::ask_houses`], its finished Houses in reach by the same corners, held to
/// the template's most plus the variant's bonus), over the template's most (template `+0x3c`,
/// an integer `fidiv`), stored as `f32`. A town without such an area, or whose most is 0, is
/// full (1). So a town wants as many Houses as its most: 2 for "TC Morale Bonus Rng 10".
/// The effect keeps the count, one asked before its first beat too ([`World::ask_houses`]).
pub(super) fn density(world: &mut World<'_>, town: &crate::units::Unit) -> f32 {
    let class = world.class_of(town);
    let area = (0u8..).zip(class.area_effects).find_map(|(slot, id)| {
        let area = usize::try_from(id).ok().and_then(|i| world.rules.catalog.areas.get(i))?;
        (area.kind == 5).then_some((slot, *area))
    });
    let Some((slot, area)) = area else { return 1.0 };
    let most = area.range;
    if most == 0 {
        return 1.0;
    }
    let radius = world.effect_radius(area, Some(town)).store();
    let half = i64::from(class.tile_size / 2);
    let corner = world.anchor(town);
    let (cx, cy) = (i64::from(corner.0) + half, i64::from(corner.1) + half);
    let reach = i64::from(crate::scalar::round_ties_even(radius).max(0));
    let mut unfinished = 0i64;
    // Wide enough for a House whose corner the square holds.
    let around = crate::lookup::around((town.x, town.y), radius.max(0.0) + 18.0);
    world.each_near(around, &mut |_, u| {
        let house = u.alive && u.owner == town.owner && u.class == HOUSE && u.foundation;
        if house && u.hit_points > 0 {
            let at = world.anchor(u);
            let (x, y) = (i64::from(at.0), i64::from(at.1));
            let inside = x >= cx - reach && x < cx + reach && y >= cy - reach && y < cy + reach;
            unfinished += i64::from(inside);
        }
    });
    let index = world.index_of(town.id).expect("a unit of the world");
    let counted = i64::from(world.ask_houses(index, slot, area));
    #[allow(clippy::cast_possible_truncation, reason = "stored as the original's f32")]
    let density = ((unfinished + counted) as f64 / f64::from(most)) as f32;
    assert!(unfinished >= 0 && counted >= 0, "counts");
    assert!(most != 0, "a most to divide by");
    density
}

/// Removes request `at`, keeping the others in order.
pub(super) fn remove(computer: &mut Computer, at: usize) {
    let count = usize::from(computer.request_count);
    assert!(at < count, "a live request");
    computer.requests.copy_within(at + 1..count, at);
    computer.requests[count - 1] = Request::default();
    computer.request_count -= 1;
    assert!(usize::from(computer.request_count) < count, "one fewer");
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{queue_epoch, square_ring};

    /// Queue indexes follow the tech ids: an epoch's id is its own, a building's thousands less
    /// one, and an id past the last queue has none.
    #[test]
    fn queues_follow_tech_ids() {
        assert_eq!(queue_epoch(0), Some(0));
        assert_eq!(queue_epoch(13), Some(13));
        assert_eq!(queue_epoch(1034), Some(0));
        assert_eq!(queue_epoch(14020), Some(13));
        assert_eq!(queue_epoch(100_000), None);
        assert_eq!(queue_epoch(-1), None);
    }

    /// A ring lists each of its `8r` tiles once, top row first and bottom row last.
    #[test]
    fn rings_list_each_tile_once() {
        for ring in 1..6u32 {
            let mut seen = std::collections::BTreeSet::new();
            for step in 0..8 * ring {
                assert!(seen.insert(square_ring(ring, step)), "ring {ring} step {step}");
            }
            let r = i64::from(ring);
            assert_eq!(square_ring(ring, 0), (-r, r), "the top row's left end first");
            assert_eq!(square_ring(ring, 8 * ring - 1), (r, -r), "the bottom row's right end last");
        }
    }

    use super::super::{
        ATTRIBUTE_COUNT, Attribute, Computer, Computers, Difficulty, Request, Roster,
    };
    use crate::behavior::Target;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// The Barracks (34), a building of queue 0 that citizens (2) build, and a soldier (1) it
    /// trains; with `buildable` false the Barracks has no tech, so nothing can make it.
    fn barracks_fixture(buildable: bool) -> Fixture {
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(40, crate::classes::Class::default());
        let town_center = fixture.classes[4];
        fixture.classes[34] = crate::classes::Class {
            tech_id: if buildable { 1034 } else { 0 },
            tile_size: 2,
            unit_class: 2,
            hit_points: 100,
            resource_type: 0,
            ..town_center
        };
        fixture.classes[1].tech_id = 1001;
        let tech = |id, object, producer| crate::techs::Tech {
            id,
            costs: [0, 0, 0, 5, 0, 0, 0],
            build_milliseconds: 1000,
            object,
            producers: [producer, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.insert(0, tech(1001, 1, 34));
        fixture.techs.insert(1, tech(1034, 34, 2));
        assert!(fixture.techs.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
        fixture
    }

    fn attributes() -> [Attribute; ATTRIBUTE_COUNT] {
        let mut a = [Attribute::default(); ATTRIBUTE_COUNT];
        a[30] = Attribute { first: 7, second: 0, third: 0.0 };
        a[106] = Attribute { first: 1, second: 3, third: 0.0 };
        a[14] = Attribute { first: 36, second: 0, third: 0.0 };
        a[67] = Attribute { first: -1, second: -1, third: 100.0 };
        a[96] = Attribute { first: 100, second: 100, third: 0.0 };
        a
    }

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A request for soldiers with no Barracks standing queues a Barracks first and then the
    /// soldiers; a second request joins the first. With no tech to make a Barracks, nothing is
    /// asked at all (`RequestUnits` 0048fb70).
    #[test]
    fn a_missing_producer_is_queued_first() {
        let attributes = attributes();
        for buildable in [true, false] {
            let mut fixture = barracks_fixture(buildable);
            let mut world = fixture.world(3);
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            let asked = computers.request_units(&mut computer, &world, (1, 2));
            assert_eq!(asked, buildable, "asked only when a producer can be built");
            if !buildable {
                assert_eq!(computer.request_count, 0, "nothing asked");
                continue;
            }
            assert!(Computers::building_queued(&computer, 34), "the Barracks first");
            computers.request_units(&mut computer, &world, (1, 3));
            let live = &computer.requests[..usize::from(computer.request_count)];
            assert_eq!(live.len(), 2, "one Barracks and one request for soldiers");
            assert_eq!((live[1].class, live[1].count), (1, 5), "the second joins the first");
        }
    }

    /// With two producers missing, the cheaper is queued first though listed second
    /// (`RequestUnits`' sort by total cost, 00491e5a), and the units after both.
    #[test]
    fn the_cheaper_producer_is_queued_first() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.classes[36] = crate::classes::Class { tech_id: 1036, ..fixture.classes[34] };
        fixture.techs[0].producers = [34, 36, 0, 0];
        fixture.techs[0].producer_count = 2;
        let mut cheaper = fixture.techs[1];
        (cheaper.id, cheaper.object, cheaper.costs[3]) = (1036, 36, 4);
        fixture.techs.insert(2, cheaper);
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        assert!(computers.request_units(&mut computer, &world, (1, 2)), "asked");
        let live = &computer.requests[..usize::from(computer.request_count)];
        let classes: Vec<u16> = live.iter().map(|r| r.class).collect();
        assert_eq!(classes, [36, 34, 1], "four wood before five, then the soldiers");
    }

    /// Unforced, a type already waiting is not queued again; forced, it is; at the front, it
    /// goes before the rest (`QueueBuilding` 0046802d).
    #[test]
    fn queued_buildings_are_not_doubled() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        assert!(Computers::queue_building(&mut computer, &world, 34, (false, false)));
        assert!(!Computers::queue_building(&mut computer, &world, 34, (false, false)));
        assert!(Computers::queue_building(&mut computer, &world, 34, (true, false)));
        assert!(Computers::queue_building(&mut computer, &world, 4, (false, true)));
        assert_eq!(computer.request_count, 3, "two Barracks and a town center");
        assert_eq!(computer.requests[0].class, 4, "at the front");
        assert!(!Computers::queue_building(&mut computer, &world, 0, (false, false)), "no tech");
    }

    /// A wall piece (class 35, unit set 9) of a computer player's lost off any line is filed
    /// again at the back of its epoch's queue with its own tile (`FUN_00499c79` →
    /// `QueueBuildingAt` 00468189), even with one already waiting: no test at all. A unit of no
    /// wall and no building files nothing.
    #[test]
    fn a_lost_wall_piece_is_queued_on_its_tile() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        let piece = crate::classes::Class { tech_id: 1035, tile_size: 1, ..fixture.classes[34] };
        fixture.classes[35] = piece;
        let tech = crate::techs::Tech { id: 1035, object: 35, ..fixture.techs[1] };
        fixture.techs.insert(2, tech);
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[9][0] |= 1 << 35;
        fixture.sets = sets;
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let wall = world.spawn(1, 35, 22.5, 26.5, None).unwrap();
        let soldier = world.spawn(1, 1, 26.5, 26.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        assert!(Computers::queue_building(&mut computer, &world, 35, (false, false)));
        computers.put(&mut world, computer);
        world.wall_unit_lost(world.index_of(soldier).unwrap());
        assert_eq!(computers.computer(&world, 1).request_count, 1, "a soldier files nothing");
        world.wall_unit_lost(world.index_of(wall).unwrap());
        let computer = computers.computer(&world, 1);
        assert_eq!(computer.request_count, 2, "filed again beside the one waiting");
        let filed = computer.requests[1];
        assert_eq!((filed.class, filed.building, filed.spot), (35, true, (22, 26)), "its tile");
        assert_eq!(computer.requests[0].spot, (0, 0), "a plain entry keeps no tile");
    }

    /// A wall piece a load strands (`KillStrandedUnits` 00557585, flags 0, 0, 0) dies before its
    /// player's state is there to file it (`Computers::start`), and is asked for again as the
    /// records are built: once, on its tile, and not while its player is inactive (0043f736).
    #[test]
    fn a_stranded_wall_piece_is_queued_on_its_tile() {
        for active in [true, false] {
            let attributes = attributes();
            let mut fixture = barracks_fixture(true);
            let piece =
                crate::classes::Class { tech_id: 1035, tile_size: 1, ..fixture.classes[34] };
            fixture.classes[35] = piece;
            let tech = crate::techs::Tech { id: 1035, object: 35, ..fixture.techs[1] };
            fixture.techs.insert(2, tech);
            let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
            sets[9][0] |= 1 << 35;
            fixture.sets = sets;
            let mut world = fixture.world(3);
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let wall = world.spawn(1, 35, 22.5, 26.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            assert!(world.computer_state.players[1].is_none(), "not started");
            assert!(world.strand(wall), "it dies");
            world.set_ai_toggle(1, crate::world::AI_ACTIVE, active);
            computers.start(&mut world);
            computers.start(&mut world);
            let computer = computers.computer(&world, 1);
            let requests = &computer.requests[..usize::from(computer.request_count)];
            let filed = requests.iter().filter(|r| (r.class, r.spot) == (35, (22, 26))).count();
            assert_eq!(filed, usize::from(active), "active: {active}");
        }
    }

    /// With the next epoch's requirement met, the entries of the queues before it whose tech
    /// ends before it leave (`FUN_0048feb9`, `FUN_00468386`): the Barracks (tech 1034, offered
    /// to epoch 1) for epoch 2, both of them, while the soldier request (tech 1001, never
    /// ending) stays; for epoch 1 the Barracks is still offered, so nothing leaves.
    #[test]
    fn an_epoch_drops_the_requests_it_makes_obsolete() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.techs.iter_mut().filter(|t| t.id == 1034).for_each(|t| t.end_epoch = 1);
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        assert!(Computers::queue_building(&mut computer, &world, 34, (false, false)));
        super::super::economy::push(
            &mut computer,
            Request { class: 1, count: 2, ..Request::default() },
        );
        assert!(Computers::queue_building(&mut computer, &world, 34, (true, false)));
        Computers::drop_obsolete_requests(&mut computer, &mut world, 1);
        assert_eq!(computer.request_count, 3, "still offered in epoch 1");
        Computers::drop_obsolete_requests(&mut computer, &mut world, 2);
        assert_eq!(computer.request_count, 1, "the two Barracks gone");
        assert_eq!((computer.requests[0].class, computer.requests[0].building), (1, false));
    }

    /// An entry a file left in another epoch's queue goes by that queue: it does not keep its type
    /// from being filed in its own (0046802d), and leaves with the queues below the next epoch
    /// (00468386). One of a type nothing makes stays.
    #[test]
    fn a_file_s_entry_counts_in_the_queue_it_stands_in() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.techs.iter_mut().filter(|t| t.id == 1034).for_each(|t| t.end_epoch = 1);
        fixture.classes.resize(43, crate::classes::Class::default());
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let own = super::class_epoch(&world, 34).expect("the Barracks'");
        let later = Request { class: 34, count: 1, building: true, spot: (0, 0), list: own + 4 };
        let wall = Request { class: 42, list: 1, ..later };
        (computer.requests[0], computer.requests[1], computer.request_count) = (later, wall, 2);
        assert!(Computers::queue_building(&mut computer, &world, 34, (false, false)), "filed");
        assert!(!Computers::queue_building(&mut computer, &world, 34, (false, false)), "once");
        Computers::drop_obsolete_requests(&mut computer, &mut world, own + 2);
        assert_eq!(computer.requests[..2], [later, wall], "the Barracks of its own queue gone");
        assert_eq!(computer.request_count, 2);
        Computers::drop_obsolete_requests(&mut computer, &mut world, own + 4);
        assert_eq!((computer.requests[0], computer.request_count), (wall, 1), "and the other");
    }

    /// A citizen waiting for its Barracks site (two tiles from (20, 20)) to clear while a tree
    /// stands on the site's last tile, (21, 21): the recovery (`RecoverFailedBuilds` 00465c9f)
    /// files the Barracks at the front with the site's tile, kills the site, gives its 5 wood
    /// back and sends the citizen to the base (24, 24) with PrepareToMove. With the tree on the
    /// first tile instead, the last tile is clear and nothing is recovered (`FUN_0060cdcf`
    /// answers for the last tile alone). With a second citizen waiting on the same site, its turn
    /// finds the site dead, and files and refunds it once more, as the original does.
    #[test]
    fn a_blocked_site_is_filed_again_and_refunded() {
        use crate::behavior::{Goal, Target, action, citizen};
        let attributes = attributes();
        for (tree, recovered, second) in
            [((21.5, 21.5), true, false), ((20.5, 20.5), false, false), ((21.5, 21.5), true, true)]
        {
            let mut fixture = barracks_fixture(true);
            fixture.classes[3].unit_class = 1;
            fixture.classes[3].blocks = true;
            let mut world = fixture.world(3);
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let site = world.spawn_foundation(1, 34, (21.0, 21.0)).unwrap();
            world.spawn(0, 3, tree.0, tree.1, None).unwrap();
            let builder = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
            let index = world.index_of(builder).unwrap();
            let goal = Goal { target: world.build_target(site), player: false, attempts: 0 };
            world.unit_mut(index).goal = goal;
            world.unit_mut(index).action = citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR;
            // Its order is what is asked (`+0x1ec`), not an auto waypoint before it.
            crate::routes::put_behind_waypoint(world.unit_mut(index), (18, 18));
            if second {
                let other = world.spawn(1, 2, 19.5, 20.5, None).unwrap();
                let index = world.index_of(other).unwrap();
                world.unit_mut(index).goal = goal;
                world.unit_mut(index).action = citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR;
            }
            let wood = world.player(1).unwrap().stockpile[3];
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            if recovered && !second {
                world.unit_mut(index).computer_hold = true;
                assert_eq!(computers.blocked_builder(&world, 1), None, "held (`+0x341`)");
                world.unit_mut(index).computer_hold = false;
            }
            let mut computer = computers.computer(&world, 1);
            computers.recover_failed_builds(&mut computer, &mut world);
            let standing = world.unit(site).is_some_and(|u| u.alive);
            assert_eq!(standing, !recovered, "the site killed only when blocked at its end");
            if !recovered {
                assert_eq!(computer.request_count, 0, "nothing filed");
                continue;
            }
            let times = if second { 2 } else { 1 };
            let filed = computer.requests[0];
            assert_eq!((filed.class, filed.building, filed.spot), (34, true, (20, 20)));
            assert_eq!(computer.request_count, times, "once a citizen");
            assert_eq!(
                world.player(1).unwrap().stockpile[3],
                wood + 5 * i32::from(times),
                "its wood back"
            );
            let unit = *world.unit(builder).unwrap();
            // The base is its first unit that is no building: the builder's own tile.
            assert!(matches!(unit.goal.target, Target::Location { x: 19, y: 19, .. }), "home");
            assert_eq!(unit.action, action::PREPARE_TO_MOVE, "on its way");
        }
    }

    /// A blocked site made anew as another class while its builder waited: the recovery files
    /// and prices the class the builder's goal was made with (`+0x4c`, `+0x44`; 0060d759 leaves
    /// both), here the Barracks (34) of a site now a class without a tech (sea game 851, tick
    /// 28,729).
    #[test]
    fn a_blocked_site_made_anew_is_filed_as_its_goals_class() {
        use crate::behavior::{Goal, Target, citizen};
        let mut fixture = barracks_fixture(true);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].blocks = true;
        fixture.classes.push(fixture.classes[34]);
        let later = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[usize::from(later)].tech_id = -1;
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let site = world.spawn_foundation(1, 34, (21.0, 21.0)).unwrap();
        world.spawn(0, 3, 21.5, 21.5, None).unwrap();
        let builder = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
        let index = world.index_of(builder).unwrap();
        world.unit_mut(index).goal =
            Goal { target: world.build_target(site), player: false, attempts: 0 };
        world.unit_mut(index).action = citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR;
        world.unit_mut(world.index_of(site).unwrap()).class = later;
        let wood = world.player(1).unwrap().stockpile[3];
        let attributes = attributes();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world); // the unit manager's records
        let mut computer = computers.computer(&world, 1);
        computers.recover_failed_builds(&mut computer, &mut world);
        assert!(world.unit(site).is_none_or(|u| !u.alive), "the site is taken away");
        assert_eq!((computer.request_count, computer.requests[0].class), (1, 34), "as it was");
        assert_eq!(world.player(1).unwrap().stockpile[3], wood + 5, "at that class's price");
        let goal = world.unit(builder).unwrap().goal.target;
        assert!(matches!(goal, Target::Location { .. }), "sent home");
    }

    /// A wall piece recovered from (`RecoverFailedBuilds` 00465c9f) is asked for twice: at the
    /// front of its queue by the recovery (00468ba7), then at the back by the wall manager's hook
    /// on its kill (slot 24 with 0, 0, 0: `QueueRebuildOfLostBuilding_00499c79`,
    /// `QueueBuildingAt` 00468189), whose player is thinking. NeoEE so rebuilt mixed game 5020's
    /// piece at (57, 76) at tick 4,446, recovered at 4,126.
    #[test]
    fn a_blocked_wall_piece_is_asked_for_twice() {
        use crate::behavior::{Goal, citizen};
        let mut fixture = barracks_fixture(true);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].blocks = true;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[9][0] |= 1 << 34;
        fixture.sets = sets;
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let piece = world.spawn_foundation(1, 34, (20.5, 20.5)).unwrap();
        world.spawn(0, 3, 21.5, 21.5, None).unwrap();
        let builder = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
        let index = world.index_of(builder).unwrap();
        world.unit_mut(index).goal =
            Goal { target: world.build_target(piece), player: false, attempts: 0 };
        world.unit_mut(index).action = citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR;
        let attributes = attributes();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let waiting = Request { class: 34, count: 1, building: true, spot: (30, 30), list: 0 };
        (computer.requests[0], computer.request_count) = (waiting, 1);
        world.computer_state.players[1] = Some(computer);
        (world.computer_state.cursor, world.thinking) = (1, true);
        computers.recover_failed_builds(&mut computer, &mut world);
        let spots: Vec<_> = computer.requests[..usize::from(computer.request_count)]
            .iter()
            .map(|r| r.spot)
            .collect();
        let tile = world.unit(piece).unwrap().tile();
        let lost = (u16::try_from(tile.0).unwrap(), u16::try_from(tile.1).unwrap());
        assert_eq!(spots, [(20, 20), (30, 30), lost], "first, the waiting one, and last");
    }

    /// An entry of a type nothing makes takes its queue's turn and goes to the back (`Update`
    /// 00468540, 00555710 no for no class), and what waits behind it is placed at a later update.
    #[test]
    fn a_type_nothing_makes_takes_its_queue_s_turn() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(43, crate::classes::Class::default());
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        world.spawn(1, 2, 19.5, 19.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 100, 100, 100, 100, 100]);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let queue = super::class_epoch(&world, 34).expect("the Barracks'");
        let wall = Request { class: 42, count: 1, building: true, spot: (20, 20), list: queue + 1 };
        let barracks = Request { class: 34, list: 0, ..wall };
        (computer.requests[0], computer.requests[1], computer.request_count) = (wall, barracks, 2);
        let waiting = |computer: &Computer| -> Vec<u16> {
            computer.requests[..usize::from(computer.request_count)]
                .iter()
                .map(|r| r.class)
                .collect()
        };
        computers.build(&mut computer, &mut world);
        assert_eq!(waiting(&computer), [34, 42], "the wall's turn, and to the back");
        computers.build(&mut computer, &mut world);
        assert_eq!(waiting(&computer), [42], "the Barracks placed");
    }

    /// A Farm filed with a tile where none stands any more (`PlaceBuilding` 0046580a): the entry
    /// is done with, the class goes back to the front of the queue with no tile, and the
    /// citizen picked is left Idle with no goal.
    #[test]
    fn a_farm_whose_plot_is_gone_is_filed_again() {
        use crate::behavior::{Goal, Target, action};
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(43, crate::classes::Class::default());
        fixture.classes[42] = fixture.classes[34];
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let citizen = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world); // the unit manager's records
        let mut computer = computers.computer(&world, 1);
        let request = Request { class: 42, count: 1, building: true, spot: (20, 20), list: 0 };
        assert!(computers.place(&mut computer, &mut world, request), "done with");
        assert_eq!(computer.request_count, 1, "filed again");
        assert_eq!((computer.requests[0].class, computer.requests[0].spot), (42, (0, 0)));
        let unit = *world.unit(citizen).unwrap();
        assert_eq!(unit.action, action::IDLE);
        assert_eq!(unit.goal, Goal::default());
        assert!(!matches!(unit.goal.target, Target::Build { .. }), "no site to build");
    }

    /// A Farm filed with the tile of one finished since (0046580a looks on the tile for the object
    /// alone, 0x2a): the citizen gets a build goal on it, and nothing is filed again.
    #[test]
    fn a_farm_finished_since_still_takes_its_builder() {
        use crate::behavior::Target;
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(43, crate::classes::Class::default());
        fixture.classes[42] = fixture.classes[34];
        crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let citizen = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
            let farm = world.spawn(1, 42, 28.5, 20.5, None).unwrap();
            assert!(!world.unit(farm).unwrap().foundation, "finished");
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(world); // the unit manager's records
            let mut computer = computers.computer(world, 1);
            let (x, y) = world.anchor(world.unit(farm).unwrap());
            let spot = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
            let request = Request { class: 42, count: 1, building: true, spot, list: 0 };
            assert!(computers.place(&mut computer, world, request), "done with");
            assert_eq!(computer.request_count, 0, "nothing filed again");
            let goal = world.unit(citizen).unwrap().order_goal().target;
            assert!(matches!(goal, Target::Build { site, .. } if site == farm), "{goal:?}");
        });
    }

    /// The Farm on the tile of a filed one serves whosever it is, and dead until it is deleted:
    /// `PlaceBuilding` (0046580a) walks the tile's list and asks only the type. A site another
    /// player owns is filed so when the builder a computer player had on it dies (seen in
    /// NeoEE, game 1120, tick 21,061), where the port once looked among the player's own.
    #[test]
    fn another_players_farm_on_the_tile_takes_the_builder() {
        use crate::behavior::Target;
        let attributes = attributes();
        for dead in [false, true] {
            let mut fixture = barracks_fixture(true);
            fixture.players = 3;
            fixture.classes.resize(43, crate::classes::Class::default());
            fixture.classes[42] = fixture.classes[34];
            crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
                world.spawn(1, 4, 24.5, 24.5, None).unwrap();
                let citizen = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
                let farm = world.spawn(2, 42, 28.5, 20.5, None).unwrap();
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.start(world); // the unit manager's records
                let mut computer = computers.computer(world, 1);
                let (x, y) = world.anchor(world.unit(farm).unwrap());
                let spot = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
                if dead {
                    let index = world.index_of(farm).unwrap();
                    let farm = world.unit_mut(index);
                    (farm.alive, farm.hit_points) = (false, 0);
                }
                assert_eq!(super::farm_on(world, spot), Some(farm), "listed on its tile");
                let request = Request { class: 42, count: 1, building: true, spot, list: 0 };
                assert!(computers.place(&mut computer, world, request), "done with");
                assert_eq!(computer.request_count, 0, "nothing filed again");
                if !dead {
                    let goal = world.unit(citizen).unwrap().order_goal().target;
                    assert!(matches!(goal, Target::Build { site, .. } if site == farm), "{goal:?}");
                }
            });
        }
    }

    /// One build tick places the waiting Barracks around the Capitol, with the citizen nearest it,
    /// and the entry leaves the queue; the same twice. Then, kept below the military minimum
    /// with activity 4 on, the counts queue none while one stands (`CheckBuildingCounts`).
    #[test]
    fn the_build_manager_places_one_building() {
        let attributes = attributes();
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = barracks_fixture(true);
            // A Capitol (41), whose own center the military search rings (`computer::spots`).
            fixture.classes.resize(42, crate::classes::Class::default());
            fixture.classes[41] =
                crate::classes::Class { unit_class: 2, tech_id: 0, ..fixture.classes[4] };
            fixture.classes[34].passes = [true; crate::map::TILE_CLASS_COUNT];
            crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
                // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
                (1..4).for_each(|p| world.set_sees_all(p, true));
                world.spawn(1, 41, 24.5, 24.5, None).unwrap();
                let citizen = world.spawn(1, 2, 22.5, 24.5, None).unwrap();
                world.set_stockpile(1, [0, 0, 100, 100, 100, 100, 100]);
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.start(world); // the unit manager's records
                let mut computer = computers.computer(world, 1);
                computer.activities = 1 << 4;
                // The first think's pick gives the Capitol its own center.
                // The unit manager's records, whose Capitol record the centers read.
                computers.start(world);
                computers.first_expansion(&computer, world, 0);
                assert!(computers.check_building_counts(&mut computer, world), "it looked");
                assert!(Computers::building_queued(&computer, 34), "the minimum of one");
                computers.build(&mut computer, world);
                let site = world.units().iter().find(|u| u.class == 34).copied();
                assert!(site.is_some_and(|s| s.foundation && s.owner == 1), "a Barracks laid");
                assert!(!Computers::building_queued(&computer, 34), "placed, it leaves the queue");
                // The goal itself, at once (0046580a): no build queue, and no Idle, whose
                // animation draws.
                let builder = *world.unit(citizen).unwrap();
                let goal = builder.goal.target;
                assert!(
                    matches!(goal, Target::Build { site: s, .. } if Some(s) == site.map(|s| s.id))
                );
                assert!(!builder.goal.player && builder.queued.is_empty(), "the computer's, alone");
                assert_eq!((builder.build_count, builder.action), (0, 8017), "on its way");
                computers.check_building_counts(&mut computer, world);
                assert!(!Computers::building_queued(&computer, 34), "one stands");
                runs.push(world.checksum());
            });
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// `PlaceBuilding` (0046580a) asks nothing of the citizen chosen: one whose class is no
    /// producer of the building (a Female Citizen, were a tech to list only the Citizen) lays
    /// it all the same.
    #[test]
    fn any_citizen_chosen_lays_the_building() {
        let mut fixture = barracks_fixture(true);
        fixture.classes[34].passes = [true; crate::map::TILE_CLASS_COUNT];
        let at = fixture.techs.iter().position(|t| t.id == 1034).unwrap();
        fixture.techs[at].producers = [3, 0, 0, 0];
        crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
            let citizen = world.spawn(1, 2, 22.5, 24.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 100, 100, 100, 100, 100]);
            let site = world.place_building(1, citizen, 34, (16, 24)).expect("laid");
            assert!(world.unit(site).is_some_and(|s| s.foundation && s.owner == 1), "a Barracks");
            let goal = world.unit(citizen).unwrap().goal.target;
            assert!(matches!(goal, Target::Build { site: s, .. } if s == site), "sent to it");
        });
    }

    /// A Farm order works on the last Farm of its tile's list (0046580a), whoever's it is and
    /// standing or not: one that fell is found until it is deleted, and no other building is.
    #[test]
    fn a_farm_order_finds_the_farm_on_its_tile() {
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(usize::from(super::FARM) + 1, crate::classes::Class::default());
        let plot = crate::classes::Class { resource_type: 2, ..fixture.classes[34] };
        fixture.classes[usize::from(super::FARM)] = plot;
        let mut world = fixture.world(3);
        let farm = world.spawn(1, super::FARM, 22.5, 24.5, None).unwrap();
        world.spawn(1, 34, 14.5, 24.5, None).unwrap();
        let tile = |world: &crate::world::World<'_>, id: u32| {
            let (x, y) = world.anchor(world.unit(id).unwrap());
            (u16::try_from(x).unwrap(), u16::try_from(y).unwrap())
        };
        let site = tile(&world, farm);
        assert_eq!(super::farm_on(&world, site), Some(farm), "it stands");
        assert_eq!(super::farm_on(&world, (14, 24)), None, "no Farm");
        let index = world.index_of(farm).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let body = world.unit(farm).is_some_and(|u| !u.deleted && u.listed != 0);
        assert_eq!(super::farm_on(&world, site), body.then_some(farm), "while it is listed");
        world.unit_mut(index).corpse = 0;
        world.delete_queued();
        assert_eq!(super::farm_on(&world, site), None, "deleted");
    }

    /// `CheckBuildingCounts`' shortfall (0046cd18) reads the unit manager's records. Farms with
    /// no record are held against what stands of the type counted before them; with a record,
    /// finished plots stand, and with none unfinished (the record emptied by their loss included) a
    /// Granary goes instead; with fishing (`+0xefa`) none are wanted. A Barracks' record of one,
    /// lost, wants the minimum again; a Dock on a map whose characteristics have bit 2 is never
    /// wanted.
    #[test]
    fn the_counts_read_the_records() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(usize::from(super::FARM) + 1, crate::classes::Class::default());
        let plot = crate::classes::Class {
            tech_id: 0,
            resource_type: 2,
            resource_amount: 1000,
            passes: [true; crate::map::TILE_CLASS_COUNT],
            ..fixture.classes[34]
        };
        fixture.classes[usize::from(super::FARM)] = plot;
        let mut world = fixture.world(3);
        let mut computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let computer = computers.computer(&world, 1);
        let farm = (super::FARM, super::FARM);
        // What stands of the type before the Farm, for the Farm with no record.
        let mut before = 0i32;
        let short = computers.shortfall(&computer, &world, farm, (2, &mut before));
        assert_eq!((short, before), ((1, true), 0), "no record, nothing before: a Granary");
        before = 2;
        let short = computers.shortfall(&computer, &world, farm, (2, &mut before));
        assert_eq!((short, before), ((0, false), 2), "two of the type before are enough");
        let first = world.spawn(1, super::FARM, 22.5, 24.5, None).unwrap();
        assert_eq!(
            computers.shortfall(&computer, &world, farm, (2, &mut 9)),
            (1, true),
            "a Granary"
        );
        assert_eq!(computers.shortfall(&computer, &world, farm, (1, &mut 9)), (0, false), "enough");
        let index = world.index_of(first).unwrap();
        world.units[crate::map::index(index)].foundation = true;
        assert_eq!(
            computers.shortfall(&computer, &world, farm, (1, &mut 9)),
            (1, false),
            "a plot left"
        );
        world.remove(index);
        assert_eq!(
            computers.shortfall(&computer, &world, farm, (1, &mut 9)),
            (1, true),
            "lost: empty"
        );
        world.gatherers[1].fishing = true;
        assert_eq!(
            computers.shortfall(&computer, &world, farm, (3, &mut 9)),
            (0, false),
            "fishing"
        );
        let barracks = (super::BARRACKS, 34);
        let minimum = computers.military_minimum();
        assert_eq!(computers.shortfall(&computer, &world, barracks, (3, &mut 9)), (minimum, false));
        let standing = world.spawn(1, 34, 26.5, 24.5, None).unwrap();
        assert_eq!(
            computers.shortfall(&computer, &world, barracks, (3, &mut 9)),
            (1, false),
            "one more"
        );
        world.remove(world.index_of(standing).unwrap());
        assert_eq!(computers.shortfall(&computer, &world, barracks, (3, &mut 9)), (minimum, false));
        let dock = (super::DOCK, super::DOCK);
        assert_eq!(computers.shortfall(&computer, &world, dock, (3, &mut 9)).0, minimum, "a Dock");
        computers.set_map_characteristics(2);
        assert_eq!(computers.shortfall(&computer, &world, dock, (3, &mut 9)), (0, false), "bit 2");
    }

    /// `FindSiteAroundBase` (004679b2): nothing before the wall manager's first gate (a tile
    /// with both coordinates other than 0); then the rings round the base in
    /// `ListSquareRingTiles` order, the first tile where the strict placement test passes for the
    /// footprint widened by the spacing, the site half the spacing in. On an open map the first
    /// ring's first tile answers; a building on it moves the site on along the rings. The same
    /// twice.
    #[test]
    fn the_wonder_search_rings_the_base() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = barracks_fixture(true);
            fixture.classes[34].passes = [true; crate::map::TILE_CLASS_COUNT];
            let mut world = fixture.world(3);
            // The first think explores the whole map (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let (dx, dy) = square_ring(1, 0);
            let first = (24 + dx, 24 + dy);
            let ungated = super::around_base(&world, (1, false), (24, 24), (34, 2));
            assert_eq!(ungated, None, "no gate laid yet");
            world.walls[1].gate = (0, 7);
            let half = super::around_base(&world, (1, false), (24, 24), (34, 2));
            assert_eq!(half, None, "a gate tile with a 0 counts as none");
            world.walls[1].gate = (5, 7);
            let site = super::around_base(&world, (1, false), (24, 24), (34, 2));
            let expected =
                (u16::try_from(first.0 + 1).unwrap(), u16::try_from(first.1 + 1).unwrap());
            assert_eq!(site, Some(expected), "the first ring's first tile, one in");
            #[allow(clippy::cast_precision_loss, reason = "small tiles")]
            let (x, y) = (first.0 as f32 + 1.0, first.1 as f32 + 1.0);
            world.spawn(1, 34, x, y, None).unwrap();
            let moved = super::around_base(&world, (1, false), (24, 24), (34, 2));
            assert!(moved.is_some() && moved != site, "moved on: {moved:?}");
            runs.push(moved);
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// The units a player has as its saved game loads are counted twice for good, as NeoEE
    /// counts them: each lost afterwards takes one off, not two. So are an inactive player's,
    /// whose toggle is read after its units, but its count stands from then on, whatever it loses
    /// or gains. Those of a player no saved game gave its state are counted once. A body counts
    /// twice too, one about to be deleted as any.
    #[test]
    fn a_loaded_player_s_units_are_counted_twice() {
        let mut fixture = barracks_fixture(true);
        fixture.players = 3;
        let mut world = fixture.world(3);
        for at in 0..3 {
            world.spawn(1, 1, 20.5 + at as f32, 26.5, None).unwrap();
        }
        let fallen = world.spawn(1, 1, 18.5, 18.5, None).unwrap();
        world.build_records(false, 0);
        let barracks = |world: &crate::world::World<'_>| {
            assert_eq!(super::COUNTED[0].0, super::BARRACKS, "the first type");
            Computers::waiting_on(world, 1, super::BARRACKS) + world.counted_twice(1, 0)
        };
        let none = Computers::stranded_counts(&world);
        Computers::count_loaded(&mut world, 0, &none);
        assert_eq!(barracks(&world), 4, "a game never loaded");
        world.set_ai_toggle(1, crate::world::AI_ACTIVE, false);
        Computers::count_loaded(&mut world, 1 << 1, &none);
        assert_eq!(world.counted_twice(1, 0), 8, "an inactive player's all the same");
        world.set_ai_toggle(1, crate::world::AI_ACTIVE, true);
        Computers::count_loaded(&mut world, 1 << 1, &none);
        assert_eq!(barracks(&world), 8, "each soldier twice");
        let index = world.index_of(fallen).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        assert_eq!(barracks(&world), 7, "one lost takes one off");
        Computers::count_loaded(&mut world, 1 << 1, &none);
        assert_eq!(barracks(&world), 8, "three living and a body, all counted twice");
        world.unit_mut(index).corpse = 0;
        Computers::count_loaded(&mut world, 1 << 1, &none);
        assert_eq!(barracks(&world), 8, "a body in Dead, to be deleted next");
        // The port's own save keeps them; one of an older version has no bit of them.
        let mut words = Vec::new();
        world.records.visit(&mut |word| words.push(word));
        let kept = world.counted_twice(1, 0);
        world.count_loaded_twice(1, [0; super::super::records::COUNTED_KINDS]);
        let mut read = words.iter().copied();
        world.records.restore(&mut || read.next(), true).expect("its own words");
        assert_eq!((world.counted_twice(1, 0), read.next()), (kept, None), "read back");
        assert_eq!(kept, 5, "three living once more and the body twice");
    }

    /// While a player is not active its managers hear of no unit gained or lost (0043f702,
    /// 0043f736), so its counts stand as they were and go on from there once it is active again.
    #[test]
    fn an_inactive_player_s_counts_stand() {
        let mut fixture = barracks_fixture(true);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let first = world.spawn(1, 1, 20.5, 26.5, None).unwrap();
        world.spawn(1, 1, 22.5, 26.5, None).unwrap();
        computers.start(&mut world);
        let barracks = |world: &crate::world::World<'_>| {
            Computers::waiting_on(world, 1, super::BARRACKS) + world.counted_twice(1, 0)
        };
        assert_eq!(barracks(&world), 2, "both");
        world.set_computer_active(1, false);
        let index = world.index_of(first).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        for at in 0..3 {
            world.spawn(1, 1, 24.5 + at as f32, 26.5, None).unwrap();
        }
        assert_eq!(world.counted_twice(1, 0), 2, "a loss and gains unheard");
        world.set_computer_active(1, true);
        assert_eq!(barracks(&world), 2, "as it stood, of four living");
        for last in [1, 0, -1, -2] {
            let living = |at: &u32| world.units()[crate::map::index(*at)].alive;
            let index = world.owner_list(1).find(living).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            assert_eq!(barracks(&world), last, "each loss heard again");
        }
    }

    /// A save from before version 347 keeps no count that stood: an inactive player's is taken
    /// from the units it has, once, and an active player's is left alone.
    #[test]
    fn an_older_save_s_inactive_player_counts_its_units() {
        for active in [false, true] {
            let mut fixture = barracks_fixture(true);
            fixture.players = 3;
            let mut world = fixture.world(3);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            world.spawn(1, 1, 20.5, 26.5, None).unwrap();
            world.spawn(1, 1, 22.5, 26.5, None).unwrap();
            computers.start(&mut world);
            world.set_ai_toggle(1, crate::world::AI_ACTIVE, active);
            world.count_older_stands();
            assert_eq!(world.counted_twice(1, 0), if active { 0 } else { 2 }, "{active}");
            world.set_computer_active(1, true);
            let own = Computers::waiting_on(&world, 1, super::BARRACKS);
            assert_eq!(own + world.counted_twice(1, 0), 2, "each once, active again");
        }
    }

    /// A unit a load strands is counted twice as it loads and taken off once as it dies, so it
    /// goes on counting once (deathmatch 166's save): three soldiers and one stranded count seven,
    /// and with an inactive player's, whose managers hear of no loss, eight.
    #[test]
    fn a_stranded_unit_goes_on_counting_once() {
        for (active, expected) in [(true, 7), (false, 8)] {
            let mut fixture = barracks_fixture(true);
            fixture.players = 3;
            let mut world = fixture.world(3);
            for at in 0..3 {
                world.spawn(1, 1, 20.5 + at as f32, 26.5, None).unwrap();
            }
            let lost = world.spawn(1, 1, 18.5, 18.5, None).unwrap();
            assert!(world.strand(lost), "it dies");
            let stranded = Computers::stranded_counts(&world);
            assert_eq!((stranded[1][0], stranded[2][0]), (1, 0), "its owner's");
            world.build_records(false, 0);
            world.set_ai_toggle(1, crate::world::AI_ACTIVE, active);
            Computers::count_loaded(&mut world, 1 << 1, &stranded);
            let own = if active { Computers::waiting_on(&world, 1, super::BARRACKS) } else { 0 };
            assert_eq!(own + world.counted_twice(1, 0), expected, "active: {active}");
            assert_eq!(world.stranded_waiting().count(), 0, "forgotten with the records built");
        }
    }

    /// The counts' numerator is the player's units (`FUN_0046c777`): every unit but a building
    /// counts for the Tower, a soldier also for the Barracks that trains it, a building for the
    /// AA Gun; another player's units and the dead count for nothing.
    #[test]
    fn the_counts_count_the_player_s_units() {
        let mut fixture = barracks_fixture(true);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        world.spawn(1, 34, 30.5, 24.5, None).unwrap();
        world.spawn(1, 2, 20.5, 20.5, None).unwrap();
        for at in 0..3 {
            world.spawn(1, 1, 20.5 + at as f32, 26.5, None).unwrap();
        }
        world.spawn(2, 1, 26.5, 30.5, None).unwrap();
        let fallen = world.spawn(1, 1, 18.5, 18.5, None).unwrap();
        let index = world.index_of(fallen).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        let buildings = world
            .units()
            .iter()
            .filter(|u| u.alive && u.owner == 1 && crate::units::is_building(world.class_of(u)))
            .count();
        let living = world.units().iter().filter(|u| u.alive && u.owner == 1).count();
        let towers = Computers::waiting_on(&world, 1, super::TOWER);
        assert_eq!(towers, i32::try_from(living - buildings).unwrap(), "every other unit");
        assert!(towers >= 4, "three soldiers and a citizen at least");
        assert_eq!(Computers::waiting_on(&world, 1, super::BARRACKS), 3, "its soldiers");
        let guarded = Computers::waiting_on(&world, 1, super::AA_GUN);
        assert_eq!(guarded, i32::try_from(buildings).unwrap(), "each building");
        // One made while a tick runs is told of at its end (`ChooseRally` 0046e0b9).
        world.added.ticking = true;
        world.spawn(1, 1, 22.5, 20.5, None).unwrap();
        assert_eq!(Computers::waiting_on(&world, 1, super::BARRACKS), 3, "not yet");
        world.list_pending();
        world.added.ticking = false;
        assert_eq!(Computers::waiting_on(&world, 1, super::BARRACKS), 4, "at the tick's end");
        let towers = towers + 1;
        // A class the tree does not hold (a campaign's own) counts for nothing.
        let untaught =
            world.rules.classes.iter().position(|c| {
                c.present && crate::techs::find(world.rules.techs, c.tech_id).is_none()
            });
        if let Some(class) = untaught {
            let class = u16::try_from(class).unwrap();
            world.spawn(1, class, 30.5, 30.5, None).unwrap();
            assert_eq!(Computers::waiting_on(&world, 1, super::TOWER), towers, "no tech node");
        }
        assert!(untaught.is_some(), "the fixture has one");
    }

    /// `PlaceBuilding` (0046580a) asks the unit manager's records for a free citizen
    /// (`FUN_0048f3a6` over `CollectCitizens` 0048f725): with only one made in the running tick
    /// a House waits in its queue, where with a citizen but no site it is dropped.
    #[test]
    fn a_citizen_made_this_tick_builds_nothing_yet() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(64, crate::classes::Class::default());
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let house =
            Request { class: super::HOUSE, count: 1, building: true, spot: (0, 0), list: 0 };
        world.added.ticking = true;
        world.spawn(1, 2, 20.5, 20.5, None).unwrap();
        assert!(!computers.place(&mut computer, &mut world, house), "nobody free: it waits");
        world.list_pending();
        world.added.ticking = false;
        assert!(computers.place(&mut computer, &mut world, house), "no House: dropped");
    }

    /// A Farm is not given to a citizen whose order is to work one (`+0x1ec`, 0048f463), though
    /// it walks an auto waypoint to it; another building is.
    #[test]
    fn a_farmer_on_its_way_builds_no_farm() {
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(64, crate::classes::Class::default());
        fixture.classes[usize::from(crate::units::FARM)] =
            crate::classes::Class { tile_size: 1, ..fixture.classes[34] };
        let mut world = fixture.world(3);
        let farm = world.spawn(1, crate::units::FARM, 24.5, 24.5, None).unwrap();
        let farmer = world.spawn(1, 2, 20.5, 20.5, None).unwrap();
        let index = world.index_of(farmer).unwrap();
        let mode = crate::behavior::Mode::Resource;
        let target = Target::Gather { resource: Some(farm), storage: None, mode };
        let walker = world.unit_mut(index);
        walker.goal = crate::behavior::Goal { target, player: false, attempts: 0 };
        crate::routes::put_behind_waypoint(walker, (22, 22));
        let unit = world.unit(farmer).unwrap();
        assert!(
            !super::builds_from(&world, (unit, crate::units::FARM), (26, 20), 0),
            "no second farm"
        );
        assert!(super::builds_from(&world, (unit, 34), (26, 20), 0), "but a Barracks");
    }

    /// The two-minute pass (`EveryTwoMinutes` 00465a8e): a Barracks left unfinished with
    /// nobody on it is given the free citizen nearest it; a second pass leaves it be while that
    /// citizen builds it. A finished Barracks is passed over. Two runs end alike.
    #[test]
    fn the_two_minute_pass_finds_a_builder_for_a_forgotten_site() {
        let attributes = attributes();
        let mut runs = Vec::new();
        for _ in 0..2 {
            let fixture = barracks_fixture(true);
            crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
                world.spawn(1, 4, 24.5, 24.5, None).unwrap();
                let site = world.spawn(1, 34, 30.5, 24.5, None).unwrap();
                let at = world.index_of(site).unwrap();
                world.units[crate::map::index(at)].foundation = true;
                world.units[crate::map::index(at)].hit_points = 1;
                world.spawn(1, 34, 24.5, 30.5, None).unwrap();
                let far = world.spawn(1, 2, 20.5, 20.5, None).unwrap();
                let near = world.spawn(1, 2, 27.5, 24.5, None).unwrap();
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.start(world); // the unit manager's records
                let computer = computers.computer(world, 1);
                computers.tend_sites(&computer, world);
                let building = |world: &crate::world::World<'_>, id| {
                    // Its build queue's first site (`order_site`), which Idle turns into a goal.
                    let u = world.unit(id).unwrap();
                    let goal = u.order_goal().target;
                    matches!(goal, Target::Build { site: s, .. } if s == site)
                        || (u.build_count > 0 && u.builds[0] == site)
                };
                assert!(building(world, near), "the nearest citizen is sent");
                assert!(!building(world, far), "and only it");
                computers.tend_sites(&computer, world);
                assert!(!building(world, far), "a site with a builder is left be");
                let index = world.index_of(near).unwrap();
                let target = world.build_target(site);
                let walker = world.unit_mut(index);
                walker.order = crate::units::Order::Idle;
                walker.goal = crate::behavior::Goal { target, player: false, attempts: 0 };
                crate::routes::put_behind_waypoint(walker, (28, 24));
                computers.tend_sites(&computer, world);
                assert!(!building(world, far), "its builder still walks its auto waypoints");
                runs.push(world.checksum());
            });
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// `FUN_00469312` looks through the builder's whole queue (`u+0x68` entries), so no other
    /// citizen is sent to a site far back in it: the last pieces of a long wall. The port keeps
    /// the sites past a unit's own eight in the spill (`crate::build_spill`). In the emulator's
    /// game 20002 NeoEE leaves two gatherers at work at tick 4861 for this.
    #[test]
    fn the_two_minute_pass_reads_a_builder_s_whole_queue() {
        let attributes = attributes();
        let fixture = barracks_fixture(true);
        crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let count = crate::behavior::BUILD_QUEUE_MAX + 3;
            let sites: Vec<u32> = (0..count)
                .map(|at| {
                    let x = f32::from(u8::try_from(at % 6).unwrap()) * 3.0 + 20.5;
                    let y = f32::from(u8::try_from(at / 6).unwrap()) * 3.0 + 28.5;
                    let site = world.spawn(1, 34, x, y, None).unwrap();
                    let index = world.index_of(site).unwrap();
                    world.unit_mut(index).foundation = true;
                    world.unit_mut(index).hit_points = 1;
                    site
                })
                .collect();
            let builder = world.spawn(1, 2, 20.5, 20.5, None).unwrap();
            let free = world.spawn(1, 2, 27.5, 24.5, None).unwrap();
            let index = world.index_of(builder).unwrap();
            let target = world.build_target(sites[0]);
            world.unit_mut(index).goal =
                crate::behavior::Goal { target, player: true, attempts: 0 };
            sites[1..].iter().for_each(|site| world.append_site(index, *site));
            assert_eq!(world.build_spill.listed(builder).count(), 2, "two past its own");
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(world); // the unit manager's records
            computers.tend_sites(&computers.computer(world, 1), world);
            let left = world.unit(free).unwrap();
            assert!(!matches!(left.order_goal().target, Target::Build { .. }), "left be");
            assert_eq!(left.build_count, 0, "nothing queued for it");
        });
    }

    /// The two-minute pass takes only the sites nobody has begun (slot 22, 00465a8e; `IsHurt`
    /// 005edc82 refuses every unfinished building): a site begun and left gets nobody, and one
    /// destroyed before it was begun still gets the free citizen, its body being on the list.
    #[test]
    fn the_two_minute_pass_leaves_a_begun_site() {
        let attributes = attributes();
        for (begun, killed, sent) in
            [(false, false, true), (true, false, false), (false, true, true), (true, true, false)]
        {
            let fixture = barracks_fixture(true);
            crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
                world.spawn(1, 4, 24.5, 24.5, None).unwrap();
                let site = world.spawn(1, 34, 30.5, 24.5, None).unwrap();
                let at = world.index_of(site).unwrap();
                let barracks = world.unit_mut(at);
                (barracks.foundation, barracks.begun, barracks.hit_points) = (true, begun, 1);
                let citizen = world.spawn(1, 2, 27.5, 24.5, None).unwrap();
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.start(world); // the unit manager's records
                if killed {
                    world.unit_mut(at).hit_points = 0;
                    world.kill(at);
                    assert!(world.unit(site).is_some_and(|s| !s.alive && !s.deleted), "a body");
                }
                computers.tend_sites(&computers.computer(world, 1), world);
                let goal = world.unit(citizen).unwrap().order_goal().target;
                let went = matches!(goal, Target::Build { site: s, .. } if s == site);
                assert_eq!(went, sent, "begun {begun}, killed {killed}");
            });
        }
    }

    /// The Farms a free citizen is sent to work (`FUN_0048bfd0`) come in the order of the unit
    /// manager's Farm record, nearest the base first, not the table's: a Farm laid before the
    /// citizen that sets the base stands at the record's back, and the pass takes one.
    #[test]
    fn idle_farms_are_worked_nearest_the_base_first() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(usize::from(super::FARM) + 1, crate::classes::Class::default());
        let plot = crate::classes::Class {
            tech_id: 0,
            resource_type: 2,
            resource_amount: 1000,
            passes: [true; crate::map::TILE_CLASS_COUNT],
            ..fixture.classes[34]
        };
        fixture.classes[usize::from(super::FARM)] = plot;
        crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
            let far = world.spawn(1, super::FARM, 30.5, 30.5, None).unwrap();
            let citizen = world.spawn(1, 2, 22.5, 22.5, None).unwrap();
            let near = world.spawn(1, super::FARM, 24.5, 22.5, None).unwrap();
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(world);
            let ids: Vec<u32> = world.record(1, super::FARM).collect();
            assert_eq!(ids, [near, far], "the record nearest the base first");
            let computer = computers.computer(world, 1);
            let mut citizens = super::super::assign::Queue::new();
            citizens.push(citizen);
            let boats = super::super::assign::Queue::new();
            let mut free = super::super::assign::Free {
                citizens,
                boats,
                need: 1,
                ..super::super::assign::Free::new()
            };
            computers.work_farms(&computer, world, &mut free);
            assert_eq!((free.need, free.citizens.len()), (0, 0), "one Farm worked, by it");
        });
    }

    /// The two-minute pass walks the player's list from its head (00465ab5): with two forgotten
    /// sites and one free citizen, the site first in the list takes it, whichever slot either
    /// holds. A unit removed before the sites are laid lets a later one take its slot, so the
    /// list and the slots disagree.
    #[test]
    fn the_two_minute_pass_walks_the_list() {
        let attributes = attributes();
        let fixture = barracks_fixture(true);
        crate::behavior::citizens::tests::on_script(fixture, 3, |world| {
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let gone = world.spawn(1, 2, 20.5, 20.5, None).unwrap();
            let first = world.spawn(1, 34, 30.5, 24.5, None).unwrap();
            world.remove(world.index_of(gone).unwrap());
            let second = world.spawn(1, 34, 24.5, 30.5, None).unwrap();
            for site in [first, second] {
                let at = world.index_of(site).unwrap();
                world.units[crate::map::index(at)].foundation = true;
                world.units[crate::map::index(at)].hit_points = 1;
            }
            let citizen = world.spawn(1, 2, 27.5, 24.5, None).unwrap();
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(world);
            let computer = computers.computer(world, 1);
            let listed = world
                .owner_list(1)
                .map(|at| world.units()[crate::map::index(at)].id)
                .find(|id| [first, second].contains(id))
                .unwrap();
            computers.tend_sites(&computer, world);
            // Its build queue's first site, or its goal's (as the pass above reads it).
            let unit = world.unit(citizen).unwrap();
            let goal = unit.order_goal().target;
            let sent = matches!(goal, Target::Build { site, .. } if site == listed)
                || (unit.build_count > 0 && unit.builds[0] == listed);
            assert!(sent, "the first listed");
        });
    }

    /// Something waiting for a later epoch makes the player want the next one; the epoch then
    /// goes to the research queue, unless the player leads every other, which puts it off a
    /// minute (`AttemptEpochAdvance` 0046c966). The queue (`QueueResearch` 00485f57) takes the
    /// epoch only with a record of one of its producers, here a Capitol (0x29) made by a
    /// building's tech; with none, the epoch is not filed, though the advance is marked.
    #[test]
    fn a_later_wish_pulls_the_epoch() {
        let attributes = attributes();
        for (leads, capitol) in [(false, true), (true, true), (false, false)] {
            let mut fixture = barracks_fixture(true);
            fixture.players = 3;
            let mut epoch = crate::techs::Tech { id: 1, ..Default::default() };
            (epoch.producers[0], epoch.producer_count) = (0x29, 1);
            fixture.techs.insert(0, epoch);
            fixture.techs.insert(1, crate::techs::Tech { id: 2, ..Default::default() });
            fixture.techs.push(crate::techs::Tech { id: 14020, object: 35, ..Default::default() });
            fixture.techs.push(crate::techs::Tech { id: 1040, object: 0x29, ..Default::default() });
            fixture.techs.sort_by_key(|t| t.id);
            fixture.classes[35] = crate::classes::Class { tech_id: 14020, ..fixture.classes[34] };
            let building = crate::classes::Class { tech_id: 1040, ..fixture.classes[34] };
            fixture.classes.resize(0x2a, building);
            let mut world = fixture.world(3);
            world.set_epochs_from_settings(1, u8::from(leads), 5);
            world.set_epochs_from_settings(2, 0, 5);
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            if capitol {
                world.spawn(1, 0x29, 30.5, 30.5, None).unwrap();
            }
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            // Started, player 1 is a computer, so only player 2, a person, leads the epochs.
            computers.start(&mut world);
            let mut computer: Computer = computers.computer(&world, 1);
            assert!(!Computers::wants_next_epoch(&computer, &world), "nothing wanted yet");
            assert!(Computers::queue_building(&mut computer, &world, 34, (false, false)));
            assert!(!Computers::wants_next_epoch(&computer, &world), "a Barracks is of now");
            assert!(Computers::queue_building(&mut computer, &world, 35, (false, false)));
            assert!(Computers::wants_next_epoch(&computer, &world), "a wonder of the last queue");
            computer.epoch_ms = 0;
            if leads {
                computers.attempt_epoch_advance(&mut computer, &mut world, 1000);
                assert_eq!(computer.epoch_ms, 61_000, "put off a minute");
                assert!(!computer.advancing, "no advance");
            } else if capitol {
                computers.attempt_epoch_advance(&mut computer, &mut world, 1000);
                assert!(computer.advancing, "the epoch is queued");
                assert_eq!(world.research[1].queued, 1, "at the front of the research queue");
            } else {
                computers.attempt_epoch_advance(&mut computer, &mut world, 1000);
                assert!(computer.advancing, "marked all the same (`+0x78`)");
                assert_eq!(world.research[1].queued, 0, "no producer's record: nothing queued");
            }
        }
    }

    /// The new flags and the military cursor survive the computer player's words.
    #[test]
    fn the_civilization_flags_survive_a_save() {
        let attributes = attributes();
        let mut fixture = barracks_fixture(true);
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        (computer.updated, computer.advancing, computer.counted) = (true, true, true);
        computer.military_cursor = 96;
        assert!(Computers::queue_building_at(&mut computer, &world, 4, (3, 5)));
        let mut words = Vec::new();
        computer.visit(&mut |word| words.push(word));
        assert_eq!(words.len(), computer.word_count(), "every word counted");
        let read = |words: &[u32]| {
            let mut words = words.iter().copied();
            let mut read = Computer::BLANK;
            read.read(&mut || words.next(), 1).map(|()| read)
        };
        assert_eq!(read(&words), Some(computer), "the same state back");
        assert_eq!(read(&words[..words.len() - 1]), None, "a request cut short");
        words[4] |= 1 << 31;
        assert_eq!(read(&words), None, "a cursor past the centers");
    }

    /// A town wants as many Houses as its morale area's most (`GetDensity` 004882ec): a
    /// Capitol (41) whose area (kind 5, a square of reach 10) counts 2 is empty with no House,
    /// half full with one going up, full with two standing; a House beyond its reach counts
    /// for nothing.
    #[test]
    fn houses_fill_a_town_to_its_most() {
        let mut fixture = barracks_fixture(true);
        fixture.classes.resize(44, crate::classes::Class::default());
        fixture.areas = std::vec![crate::effects::Area::default(); 2];
        fixture.areas[1] = crate::effects::Area {
            kind: 5,
            shape: 1,
            players: 1,
            unit_set: -1,
            amount: 0,
            radius: 10.0,
            range: 2,
        };
        let barracks = fixture.classes[34];
        fixture.classes[41] = crate::classes::Class { area_effects: [1, 0, 0, 0], ..barracks };
        fixture.classes[37] = barracks;
        let mut world = fixture.world(3);
        let capitol = world.spawn(1, 41, 20.5, 20.5, None).unwrap();
        let place = world.index_of(capitol).unwrap();
        world.units[crate::map::index(place)].houses_placed = true;
        let density = |world: &mut crate::world::World<'_>| {
            let town = *world.unit(capitol).unwrap();
            super::density(world, &town)
        };
        assert!(density(&mut world) == 0.0, "no House yet");
        let first = world.spawn(1, 37, 24.5, 20.5, None).unwrap();
        let at = world.index_of(first).unwrap();
        world.units[crate::map::index(at)].foundation = true;
        assert!(density(&mut world) == 0.5, "one going up");
        world.units[crate::map::index(at)].foundation = false;
        world.spawn(1, 37, 33.5, 20.5, None).unwrap();
        assert!(density(&mut world) == 0.5, "one standing; the far one is out of reach");
        world.spawn(1, 37, 20.5, 24.5, None).unwrap();
        assert!(density(&mut world) == 1.0, "two standing fill it");
    }

    /// The finished Houses are the area's own count (slot 19 after slot 17, 00664214): by each
    /// footprint's low corner in the tiles around the town's. With the town's centre on a tile's
    /// edge at 20.0 and a reach of 10 those are 10..=29, so a House of two tiles at 30.0 (low
    /// corner 29) counts and one at 10.0 (low corner 9), as near by its centre, does not.
    #[test]
    fn a_town_counts_finished_houses_by_their_low_corners() {
        for (x, expected) in [(30.0, 0.5), (10.0, 0.0), (12.0, 0.5), (32.0, 0.0)] {
            let mut fixture = barracks_fixture(true);
            fixture.classes.resize(44, crate::classes::Class::default());
            fixture.areas = std::vec![crate::effects::Area::default(); 2];
            fixture.areas[1] = crate::effects::Area {
                kind: 5,
                shape: 1,
                players: 1,
                unit_set: -1,
                amount: 0,
                radius: 10.0,
                range: 2,
            };
            let house = crate::classes::Class { tile_size: 2, ..fixture.classes[34] };
            fixture.classes[41] = crate::classes::Class { area_effects: [1, 0, 0, 0], ..house };
            fixture.classes[37] = house;
            let mut world = fixture.world(3);
            let capitol = world.spawn(1, 41, 20.0, 20.0, None).unwrap();
            world.spawn(1, 37, x, 20.0, None).unwrap();
            let place = world.index_of(capitol).unwrap();
            world.units[crate::map::index(place)].houses_placed = true;
            let town = *world.unit(capitol).unwrap();
            let density = super::density(&mut world, &town);
            assert!((density - expected).abs() < f32::EPSILON, "a House at {x}: {density}");
        }
    }

    /// What the next epoch still lacks (`FUN_004860d6`): of the Barracks (34, 5 wood, already
    /// researched by the one standing) and a dearer Temple (39, 50 wood), both counting, one
    /// missing building is the Temple, queued unforced; three missing are the Temple, then the
    /// list again from its cheapest, the Barracks and the Temple, all forced.
    #[test]
    fn the_epoch_asks_for_what_it_lacks() {
        let attributes = attributes();
        let mut runs = Vec::new();
        for need in [1, 3] {
            let mut fixture = barracks_fixture(true);
            fixture.classes[39] = crate::classes::Class { tech_id: 1039, ..fixture.classes[34] };
            let temple = crate::techs::Tech {
                id: 1039,
                costs: [0, 0, 0, 50, 0, 0, 0],
                object: 39,
                counts_toward_next_epoch: true,
                ..fixture.techs[1]
            };
            fixture.techs[1].counts_toward_next_epoch = true;
            fixture.techs.insert(2, temple);
            let mut world = fixture.world(3);
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            world.spawn(1, 34, 30.5, 24.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            computers.queue_epoch_buildings(&mut computer, &mut world, need);
            let live = &computer.requests[..usize::from(computer.request_count)];
            let classes: Vec<u16> = live.iter().map(|r| r.class).collect();
            runs.push(classes);
        }
        assert_eq!(runs[0], [39], "the building not yet researched");
        assert_eq!(runs[1], [39, 34, 39], "then the cheapest again, forced");
    }

    /// The candidates are ranked by the player's own price (`GetCost` with the class's cut,
    /// `FUN_00485c8f`): a Temple of 50 wood at half price comes before a Barracks of 40, and
    /// after it at the full price; an empty stockpile keeps neither out, the price being lent.
    #[test]
    fn the_epoch_s_buildings_are_ranked_by_the_player_s_price() {
        for (cut, first) in [(0.5, 39), (0.0, 34)] {
            let mut fixture = barracks_fixture(true);
            fixture.classes[39] =
                crate::classes::Class { tech_id: 1039, cost_cut: cut, ..fixture.classes[34] };
            fixture.techs[1].counts_toward_next_epoch = true;
            fixture.techs[1].costs = [0, 0, 0, 40, 0, 0, 0];
            let temple = crate::techs::Tech {
                id: 1039,
                costs: [0, 0, 0, 50, 0, 0, 0],
                object: 39,
                ..fixture.techs[1]
            };
            fixture.techs.insert(2, temple);
            let mut world = fixture.world(3);
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            world.set_stockpile(1, [0; crate::world::STOCKPILE_SLOTS]);
            let (ranked, count) = super::epoch_candidates(&world, 1, 0);
            let object = |at: usize| world.rules.techs[usize::from(ranked[at].1)].object;
            assert_eq!(count, 2, "both, with nothing in stock");
            assert_eq!(object(0), first, "a cut of {cut}");
            assert_eq!(ranked[0].0, if cut > 0.0 { 25 } else { 40 }, "its price");
        }
    }
}
