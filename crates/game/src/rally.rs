//! A building's rally goals (`notes/actions.md` 5.4): what a rally click makes
//! (`EEMSetRallyGoal::Execute` 004be00d), where the building keeps it (its goal queue 1, an
//! airport's queues 1 to 3), and what each unit it trains does with them
//! (`UpdateProduction_00624df8`).
//!
//! The click names the map point and the unit under the cursor (`+0x10`, `+0x18`). The
//! `Execute` decides one goal from them, in this order:
//! - no unit: a location goal at the point (`EEUGLocation` 00614ce6); a unit no longer in the
//!   world: nothing at all;
//! - a unit with an amount left (`+0x40 > 0`) gathers (`EEUGGather` 0060f6a4), unless it is a
//!   living citizen, or a complex unit other than a fish (family 18) that is unfinished or
//!   another player's (`+0x08`: the unit's node on the world's complex-unit list, which the
//!   checksum dump walks as `next = *(unit+8)->first` at 0054612f, so set for every complex
//!   unit, the list's last too, and cleared for the rest by `RTSUnit::Reset` 00628cdd);
//! - another player's unit whose owner is at war with the sender, seen by the sender
//!   (`IsUnitVisibleToPlayer_00631b64` with 1, or a fog image of it on its tile) and targetable (`IsTargetableClass_00631a09`),
//!   is attacked (`EEUGAttackUnit` 0060ad45); the airplanes' rally also asks
//!   `CanAttackTarget_004c02a3`; any other of another player's units gives the location goal;
//! - the sender's Farm (object 42) or a damaged building (class slot 21, hit points below the
//!   stats' `+0x144`) is built or repaired (`EEUGBuildRepair_0060bad0`); the sender's path
//!   point is patrolled (`EEUGPatrol` 0061549e), which no click reaches (the picker never lists
//!   it); the sender's living building with garrison room (`class+0x550`) is loaded
//!   (`EEUGLoadGarrison` 00614120); the building itself clears the rally; anything else is the
//!   location goal.
//!
//! The goal goes into goal queue 1 of each selected building of the building's object or an
//! equivalent one (`IsEquivalentObjectId_00620f6b`), replacing what was there unless the
//! click appends (`+0x20`); an airport (object 0x42) takes it into its queues 3, 2 and 1.
//! A trained unit (`UpdateProduction_00624df8`) empties its own queue and takes each rally goal
//! in turn, then enters the first's action once: a goal it cannot take (goal slot 28) becomes a
//! location goal at the goal's destination, nobody's order; a citizen's attack on what it can
//! gather (`CanGatherTarget_00616255`) becomes a gather; a build goal adds the site to its
//! build queue (`AppendToBuildQueue_005e8b19`) instead of a goal. Every walk's point moves to
//! room for the unit near the last tile toward it the building could stand on
//! (`World::rally_spot`), so units trained one after another gather side by side. Helicopters
//! take the goals of an airport's queue 2 (`World::rally_queue`).
//!
//! A garrison click first gives the container its own load-garrison goal
//! (`crate::behavior::garrisons`, `rally_garrison_goal`): when one would take nobody, the
//! click changes nothing. An airplane's rally (airplane classes take one, `dbobjects+0x234`)
//! joins its goal queues 0 and 1 and makes it take off when Idle (`airplane_rally`). A carrier's
//! is its airplanes' command (`carrier_rally`).
//!
//! The port **[port]**: a trained unit's garrison goal is the clone a passenger holds
//! (`Target::Board`), in the set of the load goal the container has (0061321d). Where it comes
//! out is `crate::exit_spot`. Other units that take
//! a rally (infantry, `dbobjects+0x234`) keep it in a queue 1 nothing reads; the port ignores
//! their rally.

use crate::behavior::places::spot_tile;
use crate::behavior::{Goal, Mode, Point, Target};
use crate::command::NO_TARGET;
use crate::world::World;

/// The most rally goals kept in the unit itself, the first and seven behind it **[port]**: the
/// original's queue has no bound. A building's goals past these wait in the tails
/// (`crate::queue_tails`), behind them in order, as an airplane's do.
pub const RALLIES_MAX: usize = 8;

/// An airport (`EEMSetRallyGoal::Execute` tests object 0x42 for its three queues).
const AIRPORT: u16 = 0x42;
/// The path point (`dbobjects` 223), whose rally is a patrol.
const PATH_POINT: u16 = 0xdf;
/// The fish family (`class+0x4c4`), gathered even while complex and another's.
const FISH_FAMILY: i32 = 18;
/// The airplanes' unit class (`class+0x4b4`), whose rally is flown at once.
const AIRPLANE: i32 = 3;
/// The carriers' unit class (`EEUCNavalBuilding`), whose rally is its airplanes' command.
const CARRIER: i32 = 21;
/// The navy yard (object 0x41), whose units of family 16 still take queue 1.
const NAVY_YARD: u16 = 0x41;
/// The family (`class+0x4c4`) whose units take their building's queue 2.
const QUEUE_TWO_FAMILY: i32 = 16;
/// The stance a citizen rallied to hunt takes (`DAT_008d2044[5]`, the `dbunitbehavior`
/// position).
const GATHER_STANCE: u8 = 5;
/// How far round its tile a rally's walk looks for room, in outer collision spheres
/// (`_DAT_008320a8`).
const REACH_SPHERES: f32 = 10.0;
/// The most rings that is (port-only: the widest shipped sphere's are fewer).
const RINGS_MAX: i32 = 64;
/// The longest line from a new unit to its rally (port-only: the widest map's side).
const LINE_MAJOR_MAX: u32 = 512;
const LINE_TILES_MAX: usize = rts_engine::tile_line::tiles_max(LINE_MAJOR_MAX) as usize;
/// The citizens' unit classes (`class+0x4b4`: land and naval citizens).
const CITIZEN_CLASSES: [i32; 2] = [6, 22];

const _: () = assert!(RALLIES_MAX < u8::MAX as usize, "a count in a byte");
const _: () = assert!(RINGS_MAX as u32 <= crate::free_spot::RINGS_MAX, "a search's");
const _: () = assert!(RALLIES_MAX >= 2, "a first and one behind it");

/// One rally goal, as the click made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rally {
    /// Walk to a tile (`EEUGLocation`).
    Place {
        tile: (u16, u16),
        /// The message's point, when it is not the tile's centre (`crate::clicked_point`).
        point: Point,
    },
    /// Attack a unit (`EEUGAttackUnit`), standing at `tile` when the click was made. One a load
    /// made (`loaded`) has lost its point: the goal's record leaves it out (0060b4b6), and the
    /// goal starts with zeros (00628755) that nothing sets for a building, whose goals never run.
    Attack { target: u32, tile: (u16, u16), loaded: bool },
    /// Gather a resource (`EEUGGather`), standing at `tile` when the click was made: an animal
    /// walks on, and the goal's point stays. (0, 0), from a save before the tile was kept, is
    /// where the resource stands now. [`NO_TARGET`] is the resource of a goal loaded after its
    /// own had gone (`EEUGGather::Save` 00611268 writes -1): only the point is left.
    Gather { resource: u32, tile: (u16, u16) },
    /// Build or repair a building (`EEUGBuildRepair`), `repair` as the goal's `+0x5a`, `at` the
    /// bits of the point where the site stood when the click was made (0060bad0): the goal
    /// keeps it while a building that falls shakes, once it is gone, and when another takes its
    /// place (0060d759). `None`, from a save before it was kept, is where the site stands now.
    Build { site: u32, repair: bool, at: Option<(u32, u32)> },
    /// Garrison in a building (`EEUGLoadGarrison`), the one that holds the goal too. `at` is the
    /// bits of the point of a goal read from a file (0061382c); `None`, a click's, the building's
    /// corner (006140af). `lost` is 0, or how many tiles a side the container had whose place
    /// another took, as it became another player's or was this holder itself: the goal goes on
    /// naming the one killed (006146f2), which stays where it stood, its corner at `at`.
    /// `count` is the goal's own (`+0x6c`): its container's room when the goal was made, or what
    /// its container's own goal had then, which a click clones (004be00d); each unit trained
    /// takes it along (006142e8), whatever the container's next tier is by then. A new container
    /// makes it again (00614203). `None`, from a save before it was kept, is the room as it is.
    Garrison { container: u32, at: Option<(u32, u32)>, lost: u8, count: Option<u32> },
}

impl Default for Rally {
    fn default() -> Rally {
        Rally::Place { tile: (0, 0), point: Point::Centre }
    }
}

impl Rally {
    /// The goal as saves and the checksum keep it: a tag (1 place, 2 attack, 3 gather, 4 build,
    /// 5 garrison, 6 a place at an exact point, its coordinates' bits, 7 build and 8 repair with
    /// the site's point, 9 an attack a load made, 10 a garrison with its goal's point, 11 to 26 one lost, of 1 to 16
    /// tiles a side) and three words, the last the exact point's height (0 for a click,
    /// what a scenario's goal holds otherwise) or the site's second coordinate. A garrison's
    /// count goes beside them ([`Rally::counted`]).
    pub(crate) fn words(self) -> (u8, u32, u32, u32) {
        let pack = |(x, y): (u16, u16)| u32::from(x) << 16 | u32::from(y);
        let words = match self {
            Rally::Place { tile, point: Point::Centre } => (1, pack(tile), 0, 0),
            Rally::Place { point: Point::Exact { x, y, z }, .. } => (6, x, y, z),
            Rally::Attack { target, tile, loaded: false } => (2, target, pack(tile), 0),
            Rally::Attack { target, tile, loaded: true } => (9, target, pack(tile), 0),
            Rally::Gather { resource, tile } => (3, resource, pack(tile), 0),
            Rally::Build { site, repair, at: None } => (4, site, u32::from(repair), 0),
            Rally::Build { site, repair, at: Some((x, y)) } => (7 + u8::from(repair), site, x, y),
            Rally::Garrison { container, at: None, .. } => (5, container, 0, 0),
            Rally::Garrison { container, at: Some((x, y)), lost, .. } => {
                (10 + lost, container, x, y)
            }
        };
        assert!((1..=26).contains(&words.0), "a known tag");
        let back = Rally::from_words(words).and_then(|rally| rally.with_count(self.counted()));
        assert_eq!(back, Some(self), "read back the same");
        words
    }

    /// A garrison goal's own count, when it keeps one.
    pub(crate) fn counted(self) -> Option<u32> {
        let count = match self {
            Rally::Garrison { count, .. } => count,
            _ => None,
        };
        assert!(count.is_none() || self.unit().is_some(), "a garrison's");
        count
    }

    /// The goal with `count` for its own; `None` when it is no garrison's and there is one.
    pub(crate) fn with_count(self, count: Option<u32>) -> Option<Rally> {
        let rally = match self {
            Rally::Garrison { container, at, lost, .. } => {
                Rally::Garrison { container, at, lost, count }
            }
            _ if count.is_some() => return None,
            other => other,
        };
        assert_eq!(rally.counted(), count, "as asked");
        assert_eq!(rally.unit(), self.unit(), "on the same unit");
        Some(rally)
    }

    /// The goal [`Rally::words`] wrote; `None` for words no goal makes.
    pub(crate) fn from_words((tag, a, b, c): (u8, u32, u32, u32)) -> Option<Rally> {
        let tile =
            |word: u32| Some((u16::try_from(word >> 16).ok()?, u16::try_from(word & 0xffff).ok()?));
        if c != 0 && (!(6..=8).contains(&tag) && tag < 10 || !f32::from_bits(c).is_finite()) {
            return None;
        }
        let on_map = |bits: u32| f32::from_bits(bits).is_finite() && f32::from_bits(bits) >= 0.0;
        let rally = match (tag, b) {
            (1, 0) => Rally::Place { tile: tile(a)?, point: Point::Centre },
            (6, _) => Rally::raised((a, b), c)?,
            (2 | 9, _) => Rally::Attack { target: a, tile: tile(b)?, loaded: tag == 9 },
            (3, _) => Rally::Gather { resource: a, tile: tile(b)? },
            (4, 0 | 1) => Rally::Build { site: a, repair: b == 1, at: None },
            (7 | 8, _) if on_map(b) && on_map(c) => {
                Rally::Build { site: a, repair: tag == 8, at: Some((b, c)) }
            }
            (5, 0) => Rally::Garrison { container: a, at: None, lost: 0, count: None },
            (10..=26, _) if on_map(b) && on_map(c) => {
                Rally::Garrison { container: a, at: Some((b, c)), lost: tag - 10, count: None }
            }
            _ => return None,
        };
        assert!((1..=26).contains(&tag), "a known tag");
        assert_eq!(rally.place().is_some(), tag == 1 || tag == 6, "a place is tag 1 or 6");
        Some(rally)
    }

    /// The place at the point whose coordinates have the bits `x` and `y`, at height 0
    /// (`EEUGLocation_00614ce6`); `None` off any map.
    pub(crate) fn at(point: (u32, u32)) -> Option<Rally> {
        Rally::raised(point, 0)
    }

    /// [`Rally::at`] at the height with the bits `z`, as a scenario's saved goal may hold.
    fn raised((x, y): (u32, u32), z: u32) -> Option<Rally> {
        assert!(f32::from_bits(z).is_finite(), "a height");
        let tile = crate::clicked_point::tile_of((x, y))?;
        let point = Point::exact(f32::from_bits(x), f32::from_bits(y), f32::from_bits(z));
        let rally = Rally::Place { tile, point };
        assert!(matches!(rally, Rally::Place { .. }), "a place");
        Some(rally)
    }

    /// The tile of a place goal; `None` for a goal on a unit.
    pub fn place(self) -> Option<(u16, u16)> {
        let place = match self {
            Rally::Place { tile, .. } => Some(tile),
            _ => None,
        };
        assert_eq!(place.is_some(), matches!(self, Rally::Place { .. }));
        assert!(place.is_some() != self.unit().is_some(), "a place or a unit");
        place
    }

    /// The unit the goal is on; `None` for a place.
    pub fn unit(self) -> Option<u32> {
        let unit = match self {
            Rally::Place { .. } => None,
            Rally::Attack { target: id, .. }
            | Rally::Gather { resource: id, .. }
            | Rally::Build { site: id, .. }
            | Rally::Garrison { container: id, .. } => Some(id),
        };
        assert_eq!(unit.is_none(), matches!(self, Rally::Place { .. }));
        unit
    }
}

/// A building's rally goals (goal queue 1), in the order they were added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rallies {
    goals: [Rally; RALLIES_MAX],
    count: u8,
}

impl Rallies {
    /// The goals, the first first.
    pub fn goals(&self) -> &[Rally] {
        let goals = &self.goals[..usize::from(self.count)];
        assert!(goals.len() <= RALLIES_MAX);
        assert!(self.goals[goals.len()..].iter().all(|g| *g == Rally::default()), "the rest empty");
        goals
    }

    /// The first goal; `None` with no rally.
    pub fn first(&self) -> Option<Rally> {
        let first = self.goals().first().copied();
        assert_eq!(first.is_none(), self.count == 0);
        assert!(first.is_none_or(|g| g == self.goals[0]), "the first held");
        first
    }

    /// Whether the building has no rally.
    pub fn is_empty(&self) -> bool {
        let empty = self.count == 0;
        assert_eq!(empty, self.goals().is_empty());
        assert_eq!(empty, self.first().is_none());
        empty
    }

    /// Adds `goal` last; false, and nothing changes, when full.
    pub(crate) fn push(&mut self, goal: Rally) -> bool {
        if usize::from(self.count) == RALLIES_MAX {
            return false;
        }
        self.goals[usize::from(self.count)] = goal;
        self.count += 1;
        assert!(usize::from(self.count) <= RALLIES_MAX);
        assert_eq!(self.goals().last(), Some(&goal), "last");
        true
    }

    /// Puts `goal` in the place of the one at `at`.
    pub(crate) fn set(&mut self, at: usize, goal: Rally) {
        assert!(at < usize::from(self.count), "a goal held");
        self.goals[at] = goal;
        assert_eq!(self.goals()[at], goal);
    }

    /// Takes the first goal out, the ones after it moving up.
    pub(crate) fn pop_first(&mut self) -> Option<Rally> {
        let first = self.first()?;
        self.goals.copy_within(1.., 0);
        self.goals[RALLIES_MAX - 1] = Rally::default();
        self.count -= 1;
        assert!(self.goals().len() < RALLIES_MAX, "one fewer");
        assert_eq!(self.is_empty(), self.count == 0, "nothing left past the count");
        Some(first)
    }

    /// The goals read back from a save; `None` when there are too many.
    pub(crate) fn from_goals(goals: &[Rally]) -> Option<Rallies> {
        let mut rallies = Rallies::default();
        for goal in goals {
            if !rallies.push(*goal) {
                return None;
            }
        }
        assert_eq!(rallies.goals(), goals, "the goals given");
        assert!(goals.len() <= RALLIES_MAX);
        Some(rallies)
    }
}

/// What a rally click does to a building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
    /// Nothing: the named unit is gone.
    Nothing,
    /// The click was on the building itself: its rally is cleared.
    Clear,
    /// The goal joins (or replaces) its rally.
    Goal(Rally),
}

impl World<'_> {
    /// A command from `player` to set its building `building`'s rally to the click at `tile`
    /// on unit `target` ([`NO_TARGET`] for none; `EEMSetRallyGoal::Execute` 004be00d), with
    /// `append` the click's `+0x20`. Every building in the player's selection of the same or
    /// an equivalent object takes the same goal, in the selection's order. The commanded
    /// building only says which object: unselected (the player let it go after the click), it
    /// takes nothing, as the original walks the selection alone (004be417..004be5dc). A place
    /// off the map's grid is kept as any other: 004be00d tests no bound, and a trained unit's
    /// walk ends by the last tile towards it the building may stand on (`World::rally_spot`).
    pub(crate) fn order_rally(
        &mut self,
        player: u8,
        building: u32,
        (tile, target): ((u16, u16), u32),
        append: bool,
    ) {
        let Some(index) = self.rallying(player, building) else { return };
        let found = self.units[crate::map::index(index)];
        let kind = self.kind(player, found.class);
        // A building, an airplane, whose rally `Execute` flies, or a carrier, whose queue 1
        // launches its airplanes; the other units' goal queue 1 leads nowhere in the port
        // **[port]**.
        let stands = kind.maximum_velocity <= 0.0 || matches!(kind.unit_class, AIRPLANE | CARRIER);
        if !stands {
            return;
        }
        let mut click = self.rally_click(player, index, tile, target);
        // The goal goes to the message's own point, not its tile's centre.
        if let (Click::Goal(Rally::Place { .. }), Some(at)) = (click, self.clicked(player, tile)) {
            click = Rally::at(at).map_or(click, Click::Goal);
        }
        if click == Click::Nothing {
            return;
        }
        // A container takes its own load-garrison goal first; one that would take nobody
        // leaves every rally as it was (004be00d's container branch).
        let clicked = click;
        if let Click::Goal(Rally::Garrison { container, .. }) = click {
            let host = self.index_of(container).expect("a clicked unit in the world");
            if !self.rally_garrison_goal(host) {
                return;
            }
            click = Click::Goal(self.rally_into(host));
        }
        let (takers, count) = self.rally_takers(player, index);
        for &taker in &takers[..count] {
            self.take_rally(taker, click, append);
        }
        self.ring_rally(player, clicked);
        let rallies = self.units[crate::map::index(index)].rally;
        let took = takers[..count].contains(&index);
        assert!(click != Click::Clear || !took || rallies.is_empty() || found.class == AIRPORT);
        assert!(stands, "only a building, an airplane or a carrier rallies");
        let ground = matches!(click, Click::Goal(Rally::Place { .. }));
        assert!(ground || target != NO_TARGET, "a click on no unit names a place");
    }

    /// The rally goal of a click on container `host`, whose own load-garrison goal is made: a
    /// clone of that goal (004be00d, `Clone` 006142e8), its count and the building it names,
    /// which for one made from a ruin or filled by a trigger is another (`Target::Garrison`).
    /// An unscripted container has no goal, so its room counts **[port]**.
    fn rally_into(&self, host: u32) -> Rally {
        let building = self.units[crate::map::index(host)];
        let room = self.kind(building.owner, building.class).garrison_capacity;
        let (count, named) = match building.goal.target {
            Target::Garrison { count, other, .. } => (count, other),
            _ => (room, None),
        };
        let rally = match named {
            Some(old) => self.fallen_rally((old, None, Some(count)), building.id),
            None => {
                Rally::Garrison { container: building.id, at: None, lost: 0, count: Some(count) }
            }
        };
        assert_eq!(rally.counted(), Some(count), "the goal's own");
        assert_eq!(rally.unit(), named.or(Some(building.id)), "into the one it names");
        rally
    }

    /// The units a rally click for `player`'s building at `index` sets, in the order they take
    /// it: `EEMSetRallyGoal::Execute` (004be00d) walks the player's selection (`+0x9bc`, its
    /// slots 6 and 5) from its first unit to its last, taking each of the same object or an
    /// equivalent one (`IsEquivalentObjectId_00620f6b`). An airplane enters its action as it
    /// takes the goal, so the order shows. The commanded building is one of them only when
    /// selected.
    fn rally_takers(
        &self,
        player: u8,
        index: u32,
    ) -> ([u32; crate::group_move::MEMBERS_MAX + 1], usize) {
        let found = self.units[crate::map::index(index)];
        let selected = self.moves.selected.of(usize::from(player));
        let mut takers = [index; crate::group_move::MEMBERS_MAX + 1];
        let mut count = 0;
        for &id in selected {
            let Some(other) = self.rallying(player, id) else { continue };
            let class = self.units[crate::map::index(other)].class;
            if class == found.class || crate::classes::equivalent_objects(found.class, class) {
                takers[count] = other;
                count += 1;
            }
        }
        let commanded = selected.contains(&found.id) && self.rallying(player, found.id).is_some();
        assert!(!commanded || takers[..count].contains(&index), "a selected building takes it");
        assert!(count <= selected.len(), "the selection alone");
        (takers, count)
    }

    /// The rings a rally leaves (`ShowOrderMarkerEffects_004b12a2` at the end of 004be00d, on
    /// the player's selection, queue 1, `crate::order_markers`): record 184 for a place, 185
    /// naming the unit for an attack, 186 naming it for the rest; none for a cleared rally.
    fn ring_rally(&mut self, player: u8, click: Click) {
        use crate::order_markers::{ATTACK, MOVE, OTHER, Order};
        let (record, target) = match click {
            Click::Goal(Rally::Place { .. }) => (MOVE, None),
            Click::Goal(Rally::Attack { target, .. }) => (ATTACK, Some(target)),
            Click::Goal(
                Rally::Gather { resource: unit, .. }
                | Rally::Build { site: unit, .. }
                | Rally::Garrison { container: unit, .. },
            ) => (OTHER, Some(unit)),
            Click::Clear | Click::Nothing => return,
        };
        let (mut members, mut count) = ([0u32; crate::group_move::MEMBERS_MAX], 0);
        for &id in self.moves.selected.of(usize::from(player)) {
            if let Some(index) = self.index_of(id) {
                members[count] = index;
                count += 1;
            }
        }
        let formation = self.selection_formation(player);
        let order = Order { record, target, player, queue: 1 };
        self.show_order_markers(&members[..count], formation, order);
        assert!(count <= crate::group_move::MEMBERS_MAX, "a bounded selection");
        assert!(record != MOVE || target.is_none(), "a place names no unit");
    }

    /// A rally's gather goal on `resource`, with the tile it stands on now (0060f6a4 takes its
    /// anchor tile's centre as the goal's point).
    pub(crate) fn rally_gather(&self, resource: u32) -> Rally {
        let at = self.unit(resource);
        let tile = at.map_or((0, 0), |on| crate::physics::waypoint(self.anchor_tile(on)));
        assert!(resource != NO_TARGET, "a resource");
        assert!(at.is_none_or(|on| on.id == resource), "the resource asked for");
        Rally::Gather { resource, tile }
    }

    /// A rally's build goal on `site`, with the point it stands at now (0060bad0).
    pub(crate) fn rally_build(&self, site: u32, repair: bool) -> Rally {
        let found = self.unit(site);
        let at = found.map(|on| (on.x.to_bits(), on.y.to_bits()));
        assert!(found.is_none_or(|on| on.x >= 0.0 && on.y >= 0.0), "on the map");
        assert!(found.is_none_or(|on| on.id == site), "the site asked for");
        Rally::Build { site, repair, at }
    }

    /// The index of `player`'s unit `id` a rally may set: one that takes orders, or an
    /// airplane held in its airport, which `Execute` finds by its id as any other.
    fn rallying(&self, player: u8, id: u32) -> Option<u32> {
        let index = self.owned(player, id).or_else(|| {
            let at = self.index_of(id)?;
            let unit = &self.units[crate::map::index(at)];
            let plane = self.class_of(unit).unit_class == AIRPLANE;
            (plane && unit.alive && unit.held && unit.owner == player).then_some(at)
        });
        assert!(index.is_none_or(|i| self.units[crate::map::index(i)].owner == player), "own");
        assert!(index.is_none_or(|i| self.units[crate::map::index(i)].id == id), "the unit");
        index
    }

    /// The goal a rally click makes for `player`'s building at `index` (the tests of
    /// `EEMSetRallyGoal::Execute` 004be00d, in its order; the module's notes).
    fn rally_click(&self, player: u8, index: u32, tile: (u16, u16), target: u32) -> Click {
        let place = Click::Goal(Rally::Place { tile, point: Point::Centre });
        if target == NO_TARGET {
            return place;
        }
        // A patrol point is a unit of the original's table (0053b889), so an order that names one
        // finds it.
        let Some(on) = self.selection_unit(target).filter(|u| !u.deleted) else {
            return Click::Nothing;
        };
        let building = self.units[crate::map::index(index)];
        let class = self.class_of(&on);
        let complex = crate::units::is_complex(class, on.class);
        let citizen = CITIZEN_CLASSES.contains(&class.unit_class) && on.hit_points > 0;
        let unfinished_or_others = on.foundation || on.owner != player;
        let kept = citizen || (class.family != FISH_FAMILY && complex && unfinished_or_others);
        if on.amount >= 1 && !kept {
            return Click::Goal(self.rally_gather(target));
        }
        if on.owner != player {
            let hostile = self.at_war(on.owner, player);
            // Out of the sender's sight, a unit some player keeps a fog image of on its tile
            // counts as seen (004be161..004be1aa asks no player of the images it walks).
            let seen = hostile
                && (crate::triggers::conditions::visible_to(self, &on, player, true)
                    || crate::remembered::imaged(self, &on));
            let targetable = crate::struck::targetable(class.unit_class, on.class);
            let plane = self.class_of(&building).unit_class == 3;
            if seen && targetable && (!plane || self.may_attack(building.id, target)) {
                // The goal is made for the building, so on a gate it takes the part nearest it.
                let target = self.attacked_part(building.id, &on);
                let tile = self.attack_tile(self.unit(target).unwrap_or(&on));
                return Click::Goal(Rally::Attack { target, tile, loaded: false });
            }
            return place;
        }
        let damaged = crate::units::is_building(class)
            && on.hit_points < self.kind(on.owner, on.class).hit_points;
        let click = if on.class == crate::units::FARM || damaged {
            let Target::Build { site, repair, .. } = self.build_target(target) else {
                unreachable!("a build target")
            };
            Click::Goal(self.rally_build(site, repair))
        } else if on.class == PATH_POINT {
            // The original rallies on the point's patrol (0061549e). No person's click names a
            // point (`AddUnitToPickList_0050f6e2` never lists one) **[port]**.
            place
        } else if self.kind(on.owner, on.class).garrison_capacity > 0 && complex && on.alive {
            Click::Goal(Rally::Garrison { container: target, at: None, lost: 0, count: None })
        } else if on.id == building.id {
            Click::Clear
        } else {
            place
        };
        assert!(on.owner == player, "the sender's own unit");
        click
    }

    /// One building's rally after a click: a click on the building clears goal queue 1, append
    /// or not; a plain click replaces it with the goal (`ClearGoalQueue_005e9664(1)`, then
    /// `AppendGoal_004412d4`); an appended one adds the goal behind the others. An airport takes
    /// the goal as its three kinds' commands instead (its queues 3, 2 and 1), the port keeping
    /// one each, so an appended click on a kind that has one changes nothing **[port]**.
    fn take_rally(&mut self, index: u32, click: Click, append: bool) {
        assert!(click != Click::Nothing, "a click that does something");
        if self.units[crate::map::index(index)].class == AIRPORT {
            self.airport_rally(index, click, append);
            return;
        }
        if self.class_of(&self.units[crate::map::index(index)]).unit_class == AIRPLANE {
            self.airplane_rally(index, click, append);
            return;
        }
        if self.class_of(&self.units[crate::map::index(index)]).unit_class == CARRIER {
            self.carrier_rally(index, click, append);
            return;
        }
        if !append || click == Click::Clear {
            self.tail_clear(index, 1);
            self.units[crate::map::index(index)].rally = Rallies::default();
        }
        if let Click::Goal(rally) = click {
            let building = &mut self.units[crate::map::index(index)];
            // The tail holds a building's goals only once the unit's own room is full.
            if !building.rally.push(rally) {
                self.tail_push(index, 1, self.rally_goal(rally));
            }
        }
        let building = self.units[crate::map::index(index)];
        assert_eq!(building.rally.is_empty(), click == Click::Clear, "set unless cleared");
        assert!(append || building.rally.goals().len() <= 1, "a plain click leaves one");
    }

    /// An airport's rally (object 0x42's branch): each kind's command becomes the goal, or is
    /// emptied unless the click appends; appended, it waits behind the others
    /// (`crate::queue_tails`).
    fn airport_rally(&mut self, index: u32, click: Click, append: bool) {
        let goal = match click {
            Click::Goal(rally) => Some(self.rally_target(rally)),
            _ => None,
        };
        for kind in (0..3).rev() {
            if !append {
                self.replace_sorties(index, kind, Goal::default());
            }
            if let Some(target) = goal {
                let goal = Goal { target, player: true, attempts: 0 };
                let _ = self.append_sortie(index, kind, goal);
            }
        }
        let airport = self.units[crate::map::index(index)];
        assert!(goal.is_none_or(|_| airport.sorties.iter().all(Goal::is_some)), "all three set");
        assert!(airport.rally.is_empty(), "an airport keeps no rally of its own");
    }

    /// A carrier's rally (objects 0x7e and 0x7f, whose panel has the button): the goal goes in
    /// its queue 1, the one its airplanes fly by whatever their family (the port's first
    /// sortie, as [`World::carrier_command`] sets it for other orders), emptied first unless the
    /// click appends; a click on the carrier empties it, append or not. No action is entered:
    /// its script finds an airplane to launch by itself (`HasQueuedShipGoal_0060697e`), which it
    /// does for a place or an attack at the queue's front, and for nothing else.
    fn carrier_rally(&mut self, index: u32, click: Click, append: bool) {
        if !append || click == Click::Clear {
            self.replace_sorties(index, 0, Goal::default());
        }
        if let Click::Goal(rally) = click {
            // A garrison stays one, which launches nobody, where an Airport's is a place.
            let goal = match rally {
                Rally::Garrison { .. } => self.rally_goal(rally),
                _ => Goal { target: self.rally_target(rally), player: true, attempts: 0 },
            };
            let _ = self.append_sortie(index, 0, goal);
        }
        let carrier = self.units[crate::map::index(index)];
        assert_eq!(carrier.sorties[0].is_some(), click != Click::Clear, "set unless cleared");
        assert!(carrier.rally.is_empty(), "a carrier keeps no rally of its own");
    }

    /// An airplane's rally (the class-3 branch of `EEMSetRallyGoal::Execute` 004be00d): unless
    /// the click appends, goal queues 0 and 1 are emptied (`ClearGoalQueue_005e9664`); the
    /// goal joins both (`AppendGoal_004412d4`: its own goals, which a landed airplane's airport
    /// reads to launch it, and its rally), and the airplane's action becomes TakeOff (1000)
    /// when it is Idle, else PrepareToMove, entered at once (class slot 29). A click on
    /// itself empties both and changes no action. An unscripted airplane, or one held in its
    /// airport (which launches it for the goal), takes the goal and enters nothing **[port]**.
    fn airplane_rally(&mut self, index: u32, click: Click, append: bool) {
        if !append {
            self.clear_goals(index);
            self.queue_one_clear(index);
        }
        let Click::Goal(rally) = click else { return };
        let goal = Goal { target: self.rally_target(rally), player: true, attempts: 0 };
        self.append_goal(index, goal);
        assert!(self.units[crate::map::index(index)].goal.is_some(), "a goal to fly to");
        // Behind another order's goals in queue 1, or past the rally's bound, it waits in the
        // tail (`crate::queue_one`).
        let plane = self.units[crate::map::index(index)];
        let behind = plane.queue_one.is_some() || self.tail_goals(plane.id, 1).next().is_some();
        if behind || !self.unit_mut(index).rally.push(rally) {
            self.tail_push(index, 1, goal);
        }
        let (action, held) = (
            self.units[crate::map::index(index)].action,
            self.units[crate::map::index(index)].held,
        );
        if action != 0 && !held {
            let idle = action == crate::behavior::action::IDLE;
            let next = if idle {
                crate::behavior::aircraft::flight::TAKEOFF
            } else {
                crate::behavior::action::PREPARE_TO_MOVE
            };
            self.enter(index, next);
        }
        // The action entered may give the goal up at once (a rally it cannot reach), as the
        // original's entry may.
        let plane = self.units[crate::map::index(index)];
        assert!(append || plane.rally.goals().len() == 1, "a plain click leaves one");
    }

    /// A rally goal as a unit's goal target. A garrison is a walk to the building, as the
    /// port's garrison order is **[port]**.
    pub(crate) fn rally_target(&self, rally: Rally) -> Target {
        let target = match rally {
            Rally::Place { tile: (x, y), point } => {
                Target::Location { x, y, point, facing: crate::behavior::Facing::NONE }
            }
            Rally::Attack { target, tile, .. } => Target::Unit { id: target, tile },
            Rally::Gather { resource: NO_TARGET, .. } => NO_RESOURCE,
            Rally::Gather { resource, .. } => gather_target(resource),
            // Each trained unit takes a clone of the rally's goal, which `Clone` (0060c22b)
            // makes afresh from the site: a site finished since is repaired.
            Rally::Build { site, .. } => self.build_target(site),
            Rally::Garrison { container, .. } => {
                let (x, y) = self.unit_or_replaced(container).map_or((0, 0), |host| host.tile());
                let tile = crate::physics::waypoint((x, y));
                Target::location(tile.0, tile.1)
            }
        };
        assert!(target != Target::None, "a goal");
        assert!(rally.place().is_none() || matches!(target, Target::Location { .. }), "a walk");
        target
    }

    /// The unit `unit` just trained by the building at `building` takes its rally goals
    /// (`UpdateProduction_00624df8`, 006251f7..00625633, read with the disassembly): its own
    /// queue is emptied, every goal of the building's queue for it is appended in order as
    /// [`World::trained_goal`] makes it, and only then, once, does it enter its head goal's
    /// action (goal slot 0x30): PrepareToMove for a walk or a garrison, CheckRange (2013) for
    /// an attack, MoveToWaitingArea (4023) for a gather. With no goal it enters nothing.
    pub(crate) fn take_rallies(&mut self, building: u32, unit: u32) {
        let trainer = self.units[crate::map::index(building)];
        let index = self.index_of(unit).expect("a unit just made");
        let trained = self.units[crate::map::index(index)];
        let queue = self.rally_queue(&trainer, self.class_of(&trained).family);
        if queue == 1 && trainer.class != AIRPORT {
            if trained.action == 0 {
                self.rally_unscripted(index, trainer.rally);
                return;
            }
            if trainer.rally.is_empty() {
                return;
            }
            self.clear_goals(index);
            for &rally in trainer.rally.goals() {
                let taken = self.trained_goal(&trainer, &trained, rally);
                self.take_goal(&trainer, index, taken);
            }
            self.take_tail(&trainer, (index, &trained), queue);
        } else if trainer.class == AIRPORT && trained.action != 0 {
            // An airport keeps its goals as its kinds' commands (`crate::queue_tails`).
            let head = trainer.sorties[usize::from(queue) - 1];
            if !head.is_some() {
                return;
            }
            self.clear_goals(index);
            let loaded = self.is_loaded_command(&trainer, queue, 0);
            let taken = self.trained_command(&trainer, &trained, (head, loaded));
            self.take_goal(&trainer, index, taken);
            self.take_tail(&trainer, (index, &trained), queue);
        }
        self.start_rally(index);
        assert!(self.unit(unit).is_none_or(|u| u.owner == trainer.owner), "the trainer's own");
    }

    /// Unit `index`, `trained` as it was made, takes the goals that wait behind the first of
    /// `trainer`'s goal queue `queue` (`crate::queue_tails`), in order.
    fn take_tail(
        &mut self,
        trainer: &crate::units::Unit,
        (index, trained): (u32, &crate::units::Unit),
        queue: u8,
    ) {
        assert!(trained.id != trainer.id, "another unit's goals");
        let before = if trainer.class == AIRPORT { 1 } else { RALLIES_MAX };
        for at in 0..crate::queue_tails::TAILS_MAX {
            let Some(goal) = self.tail_goals(trainer.id, queue).nth(at) else { break };
            let loaded = self.is_loaded_command(trainer, queue, before + at);
            let taken = self.trained_command(trainer, trained, (goal, loaded));
            self.take_goal(trainer, index, taken);
        }
        assert!(self.units[crate::map::index(index)].id == trained.id, "the same unit");
    }

    /// The goal queue of `building` a trained class of family `family` (`class+0x4c4`) takes
    /// (00624f66..00624f85): 2 for family 16 (helicopters and balloons) anywhere but at object
    /// 0x41, else 1. Only an airport's queue 2 ever holds a rally, so a balloon from the
    /// Capitol takes none.
    pub(crate) fn rally_queue(&self, building: &crate::units::Unit, family: i32) -> u8 {
        let second = family == QUEUE_TWO_FAMILY && building.class != NAVY_YARD;
        let queue = if second { 2 } else { 1 };
        assert!(building.alive, "a living building");
        assert!(queue == 1 || family == QUEUE_TWO_FAMILY, "the helicopters' queue");
        queue
    }

    /// The head goal's action, entered once every goal is taken.
    fn start_rally(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "just made");
        let start = match unit.goal.target {
            _ if unit.action == 0 => return,
            Target::None => return,
            Target::Unit { .. } => Some(crate::behavior::action::CHECK_RANGE),
            // Goal slot 0x30 (0061058d): with neither a resource nor a storage, the search.
            NO_RESOURCE => Some(crate::behavior::citizen::FIND_NEW_RESOURCE),
            Target::Gather { .. } => Some(crate::behavior::citizen::MOVE_TO_WAITING_AREA),
            // The goal's action is PrepareToMove whatever became of the building (goal slot 0x30,
            // 006255be), so a unit whose garrison is lost or unfinished still walks there.
            Target::Board { x, y, garrison: true, .. } => {
                let start = self.activate_boarding(index);
                if start.is_none() {
                    self.unit_mut(index).goal.target = Target::location(x, y);
                }
                Some(crate::behavior::action::PREPARE_TO_MOVE)
            }
            Target::Board { .. } => {
                self.activate_boarding(index).or_else(|| self.advance_goal(index))
            }
            _ => Some(crate::behavior::action::PREPARE_TO_MOVE),
        };
        assert_ne!(start, Some(0), "a real action");
        if let Some(start) = start {
            self.enter(index, start);
        }
    }

    /// What one of the trainer's goals gives unit `index`: a goal appended, its point moved
    /// first when it is a walk ([`World::rally_spot`]), or a site for its build queue.
    fn take_goal(&mut self, trainer: &crate::units::Unit, index: u32, taken: Taken) {
        assert!(self.units[crate::map::index(index)].action != 0, "a scripted unit");
        let (target, player) = match taken {
            Taken::Nothing => return,
            Taken::Site(site) => {
                self.append_site(index, site);
                return;
            }
            Taken::Hunt(prey) => {
                // 0062556a..00625592: the gather in place of the attack, and stance 5.
                self.unit_mut(index).stance = Some(GATHER_STANCE);
                (gather_target(prey), true)
            }
            Taken::Search(at) => {
                self.take_search(index, at);
                return;
            }
            Taken::Goal(target, player) => (target, player),
        };
        let unit = self.units[crate::map::index(index)];
        let target = match target {
            Target::Location { x, y, point, facing } => {
                let to = point.plane((x, y));
                let spot = self.rally_spot(trainer, &unit, to).and_then(|at| {
                    let z = self.map.height_at(at.0, at.1)?;
                    let tile = crate::clicked_point::tile_of((at.0.to_bits(), at.1.to_bits()))?;
                    Some((tile, Point::exact(at.0, at.1, z)))
                });
                let ((x, y), point) = spot.unwrap_or(((x, y), point));
                Target::Location { x, y, point, facing }
            }
            _ => target,
        };
        self.append_goal(index, Goal { target, player, attempts: 0 });
        self.join_rally_garrison(index, target);
        assert!(self.units[crate::map::index(index)].goal.is_some(), "a goal taken");
    }

    /// A trained unit that took a garrison's goal joins the set of the load goal the building
    /// has as its order (00625301..0062532d: `+0x50`'s `+0x1ec`, `AddUnitToSetIfAbsent`
    /// 0061321d), without which its script finds the goal lost at once. One bound for a building
    /// behind another goal waits in the set until that goal comes up.
    fn join_rally_garrison(&mut self, index: u32, target: Target) {
        let Target::Board { container, garrison: true, .. } = target else { return };
        if !self.holds_garrison(container) {
            return;
        }
        let head = self.units[crate::map::index(index)].goal.target == target;
        let unit = self.unit_mut(index);
        assert!(unit.id != container, "another unit's garrison");
        if head {
            unit.garrison_into = Some(container);
        } else if unit.garrison_into != Some(container) {
            unit.awaited_by.add(container);
        }
        let after = &self.units[crate::map::index(index)];
        let waits = after.garrison_into == Some(container) || after.awaited_by.holds(container);
        assert!(waits, "in the building's set");
    }

    /// Unit `index` takes a gather goal without a resource that keeps the rally's point, tile
    /// `at`'s centre (`EEUGGather::Clone` 0060fb02 copies `+0x20..+0x34`).
    fn take_search(&mut self, index: u32, at: (u16, u16)) {
        let mut point = [0.0f32; 3];
        assert!(self.tile_centre((i32::from(at.0), i32::from(at.1)), &mut point), "on the map");
        let (x, y, z) = (point[0], point[1], point[2]);
        let goal = Goal { target: NO_RESOURCE, player: true, attempts: 0 };
        if self.units[crate::map::index(index)].goal.is_some() {
            self.goal_push_back(index, goal, Some((x, y, z)));
        } else {
            self.append_goal(index, goal);
            let unit = self.unit_mut(index);
            unit.spot = Some((x, y, z));
            (unit.approach, unit.lead_height) = (Some((x, y)), Some(z));
        }
        assert!(self.units[crate::map::index(index)].goal.is_some(), "a goal taken");
    }

    /// Whether `unit` can take rally goal `rally` itself (goal slot 0x70): an attack by its own
    /// test, a gather or a build when it is a citizen, a garrison and a walk always (006159d7
    /// asks nothing: whether its class garrisons, `class+0x605`, is asked only of a new unit,
    /// [`World::trained_goal`]).
    pub(crate) fn takes_rally(&self, unit: &crate::units::Unit, rally: Rally) -> bool {
        let class = self.class_of(unit);
        let takes = match rally {
            Rally::Place { .. } | Rally::Garrison { .. } => true,
            Rally::Attack { target, .. } => self.attack_valid(unit, target),
            Rally::Gather { .. } | Rally::Build { .. } => {
                CITIZEN_CLASSES.contains(&class.unit_class)
            }
        };
        assert!(takes || !matches!(rally, Rally::Place { .. }), "anyone walks");
        assert!(!takes || unit.id != 0, "a unit");
        takes
    }

    /// The container a rally of `trainer` leads into, `at` its goal's point, standing where the
    /// original's object of it stands: alive or killed, or `trainer` itself when it was rebuilt
    /// in place from the container it rallied into. The goal goes on pointing at that killed
    /// object (006146f2, `unit_swaps`), which stays as it stood, and the port has no unit of its
    /// id: one `lost` as it became another player's stood on so many tiles from the goal's point.
    pub(crate) fn rally_host(
        &self,
        trainer: &crate::units::Unit,
        (container, at, lost): (u32, Option<(u32, u32)>, u8),
    ) -> Option<crate::units::Unit> {
        if let Some(host) = self.unit_or_replaced(container) {
            return Some(host);
        }
        if let Some((x, y)) = at.filter(|_| lost > 0) {
            let half = f32::from(lost) * 0.5;
            let (x, y) = (f32::from_bits(x) + half, f32::from_bits(y) + half);
            assert!(x.is_finite() && y.is_finite(), "the middle of its tiles");
            return Some(crate::units::Unit { id: container, x, y, held: false, ..*trainer });
        }
        assert!(container != trainer.id, "the trainer is there");
        let (x, y) = crate::physics::waypoint(self.anchor_tile(trainer));
        let corner = (f32::from(x).to_bits(), f32::from(y).to_bits());
        // A file the port wrote before it wrote the point holds zeros, which tell nothing.
        let own = at.is_none_or(|at| at == corner || at == (0, 0));
        assert!(trainer.alive, "it just trained a unit");
        own.then_some(*trainer)
    }

    /// What rally goal `rally` becomes for the unit `trained` (0062525d..006253a9): a goal it can
    /// take (goal slot 0x70: an attack's own test, a citizen for a gather or a build, anyone
    /// for the rest) is cloned, player-initiated as the click made it, whatever became of its
    /// unit since; one it cannot is a walk to the goal's point, nobody's order. A build is a site
    /// for its build queue; a garrison for a class that cannot garrison (`class+0x605`) a walk
    /// to the container.
    fn trained_goal(
        &self,
        trainer: &crate::units::Unit,
        trained: &crate::units::Unit,
        rally: Rally,
    ) -> Taken {
        let class = self.class_of(trained);
        let citizen = CITIZEN_CLASSES.contains(&class.unit_class);
        let taken = match rally {
            Rally::Place { .. } => Some(Taken::Goal(self.rally_target(rally), true)),
            Rally::Attack { target, .. } if self.attack_valid(trained, target) => {
                // An animal since eaten, its body gone, is gathered too: the gather looks for
                // another like it (00616255 with its last argument 1 asks no amount).
                let spent = |on: &crate::units::Unit| self.gatherable_spent(trained, on);
                let on = self.unit_or_replaced(target);
                if citizen && on.as_ref().is_some_and(spent) {
                    Some(Taken::Hunt(target))
                } else {
                    // `Clone` (0060b017) makes the goal afresh, so it keeps the tile the target
                    // has now, a building's low corner (0060adfc); any other tile and the
                    // attacker would take the building for one that moved.
                    let tile = on.map_or((0, 0), |on| self.attack_tile(&on));
                    Some(Taken::Goal(Target::Unit { id: target, tile }, true))
                }
            }
            Rally::Gather { resource: NO_TARGET, tile } if citizen => Some(Taken::Search(tile)),
            Rally::Gather { resource, .. } if citizen => {
                Some(Taken::Goal(gather_target(resource), true))
            }
            Rally::Build { site, .. } if citizen => Some(Taken::Site(site)),
            Rally::Garrison { container, at, lost, count } if class.can_garrison => {
                let host = self.rally_host(trainer, (container, at, lost));
                let tile = host.map_or((0, 0), |host| host.tile());
                let (x, y) = crate::physics::waypoint(tile);
                // The clone has the rally's own count (006142e8). One loaded from a save that kept
                // none takes the room, which it had when the building took citizens (004be00d).
                let room = host.map(|host| self.kind(host.owner, host.class).garrison_capacity);
                let count = count.or(room);
                let own = crate::behavior::OwnSet { count, ..crate::behavior::OwnSet::LISTED };
                let target = Target::Board { container, x, y, garrison: true, own };
                Some(Taken::Goal(target, true))
            }
            Rally::Garrison { container, at, lost, .. } => {
                let at = self.rally_host(trainer, (container, at, lost)).filter(|u| !u.held);
                let at = at.map(|u| (u.x, u.y));
                Some(at.map_or(Taken::Nothing, walk_to))
            }
            _ => None,
        };
        assert!(rally.place().is_none() || taken.is_some(), "anyone takes a walk");
        taken.unwrap_or_else(|| self.rally_point(rally).map_or(Taken::Nothing, walk_to))
    }

    /// [`World::trained_goal`] for a goal kept as one: an airport's queued command, what a rally
    /// click puts there or an airport order the unit takes as it is, or a building's rally past
    /// [`RALLIES_MAX`]; `loaded` when a load made it. Such a gather is at where its resource
    /// stands now, the click's tile not being kept **[port]**.
    fn trained_command(
        &self,
        trainer: &crate::units::Unit,
        trained: &crate::units::Unit,
        (command, loaded): (Goal, bool),
    ) -> Taken {
        assert!(command.is_some(), "a command");
        let citizen = CITIZEN_CLASSES.contains(&self.class_of(trained).unit_class);
        let rally = match command.target {
            Target::Unit { id, tile } => Rally::Attack { target: id, tile, loaded },
            Target::Gather { resource: Some(resource), .. } => self.rally_gather(resource),
            // Its point is not kept this far back in the queue, so only a citizen, who does not
            // walk to it, takes it **[port]**.
            Target::Gather { .. } if !citizen => return Taken::Nothing,
            Target::Build { site, repair, .. } => self.rally_build(site, repair),
            Target::Board { container, garrison: true, own, .. } => {
                Rally::Garrison { container, at: None, lost: 0, count: own.count }
            }
            other => return Taken::Goal(other, command.player),
        };
        assert!(rally.unit().is_some(), "a goal on a unit");
        self.trained_goal(trainer, trained, rally)
    }

    /// Where a walk to `to` for the new unit `unit` ends (006253bf..00625504): the line of tiles
    /// from the unit's to the point's (`RasterizeTileLine_0063379d`, its ends, no corners) is
    /// searched from the far end for one the *building* may stand on
    /// (`IsTilePassableForUnit_0062c7c8`, given the trainer), and the free-spot search runs
    /// round it (`FUN_0062e201`: one tile's footprint, the tile itself first, as many rings as
    /// ten outer collision spheres, no wall tests, sorted toward the building). `None` leaves
    /// the goal's point: no such tile, or no room.
    fn rally_spot(
        &self,
        trainer: &crate::units::Unit,
        unit: &crate::units::Unit,
        to: (f32, f32),
    ) -> Option<(f32, f32)> {
        let floor = crate::closest_tile::floor;
        let end = (i32::try_from(floor(to.0)).ok()?, i32::try_from(floor(to.1)).ok()?);
        let (x, y) = self.anchor_tile(unit);
        let start = (i32::try_from(x).ok()?, i32::try_from(y).ok()?);
        if end.0.abs_diff(start.0).max(end.1.abs_diff(start.1)) > LINE_MAJOR_MAX {
            return None;
        }
        let mut tiles = [(0i32, 0i32); LINE_TILES_MAX];
        let count = rts_engine::tile_line::tile_line(start, end, true, true, &mut tiles);
        let center = tiles[..crate::map::index(count)].iter().rev().copied().find(|&(x, y)| {
            let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
            self.map_tile_open((x, y)) && self.may_stand(trainer, (x, y))
        })?;
        let reach = self.class_of(unit).outer_collision_sphere * REACH_SPHERES;
        let rings = crate::scalar::round_ties_even(reach).clamp(0, RINGS_MAX);
        let search = crate::free_spot::Search {
            center,
            size: 1,
            rings: u32::try_from(rings).expect("clamped"),
            unchecked: true,
            own_tile: true,
            related: false,
        };
        let toward = spot_tile((trainer.x, trainer.y));
        let toward = (i32::try_from(toward.0).ok()?, i32::try_from(toward.1).ok()?);
        let spot = self.free_spot_toward(unit, search, Some(toward));
        assert!(count >= 1, "the ends at least");
        assert!(spot.is_none_or(|(x, y)| x >= 0.0 && y >= 0.0), "on the map");
        spot
    }

    /// Whether `tile` is on the map and off its edge lines (`IsOnMapDiamondEdge_00492878`).
    fn map_tile_open(&self, (x, y): (u32, u32)) -> bool {
        let open = self.map.tile(x, y).is_some() && !self.map.edge_line(x, y);
        assert!(!open || x < self.map.side(), "on the map");
        assert!(!open || y < self.map.side(), "on the map");
        open
    }

    /// An unscripted unit has no goal queue: it takes the first rally goal that gives an
    /// order, an attack it may make or a walk **[port]**.
    fn rally_unscripted(&mut self, index: u32, rallies: Rallies) {
        let trained = self.units[crate::map::index(index)];
        assert_eq!(trained.action, 0, "no script");
        for &rally in rallies.goals() {
            if let Rally::Attack { target, .. } = rally {
                if self.may_attack(trained.id, target) {
                    self.order_attack(trained.owner, trained.id, target);
                    return;
                }
            }
            let point = self.rally_point(rally);
            let tile =
                point.and_then(|(x, y)| crate::clicked_point::tile_of((x.to_bits(), y.to_bits())));
            if let Some(tile) = tile {
                let point = match rally {
                    Rally::Place { point, .. } => point,
                    _ => Point::Centre,
                };
                self.order_move_to(trained.owner, trained.id, (tile, point), false);
                return;
            }
        }
        assert!(self.units[crate::map::index(index)].alive, "still there");
    }

    /// The point a rally goal leads to (goal slot 0x28): a place's own point; the centre of the
    /// target's anchor tile (`+0x1c`, a building's low corner) for an attack (0060ad45), where
    /// the target stood when the click was made if it moves, the map's origin once a load made
    /// the goal (its record has no point, 0060b4b6, 00628755), and for a gather where the resource
    /// stood then, an animal gone or not (0060f6a4 makes the point, and nothing moves it); a
    /// site's position at the click (0060bad0); a container's anchor tile's corner, no half added
    /// (006140af), or the point a file gave it. `None` for a goal whose unit the port no longer knows **[port]**.
    pub(crate) fn rally_point(&self, rally: Rally) -> Option<(f32, f32)> {
        let on = rally.unit().and_then(|id| self.unit_or_replaced(id)).filter(|u| !u.held);
        let on = on.as_ref();
        let centre = |(x, y): (u16, u16)| (f32::from(x) + 0.5, f32::from(y) + 0.5);
        let anchor = |u: &crate::units::Unit| crate::physics::waypoint(self.anchor_tile(u));
        let point = match (rally, on) {
            (Rally::Place { tile, point }, _) => point.plane(tile),
            (Rally::Attack { loaded: true, .. }, _) => (0.0, 0.0),
            (Rally::Attack { tile, .. }, Some(on)) => {
                let stands = self.class_of(on).maximum_velocity <= 0.0;
                centre(if stands { anchor(on) } else { tile })
            }
            (Rally::Attack { tile, .. }, None) => centre(tile),
            (Rally::Gather { tile: (0, 0), .. }, on) => centre(anchor(on?)),
            (Rally::Gather { tile, .. }, _) => centre(tile),
            (Rally::Build { at: Some((x, y)), .. }, _) => (f32::from_bits(x), f32::from_bits(y)),
            (Rally::Build { at: None, .. }, Some(on)) => (on.x, on.y),
            (Rally::Garrison { at: Some((x, y)), .. }, _) => (f32::from_bits(x), f32::from_bits(y)),
            (Rally::Garrison { at: None, .. }, Some(on)) => {
                let (x, y) = anchor(on);
                (f32::from(x), f32::from(y))
            }
            (_, None) => return None,
        };
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "on the map");
        Some(point)
    }
}

/// What a trainer's goal gives its new unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    /// A goal in its queue, and whether it is the player's.
    Goal(Target, bool),
    /// A gather in place of an attack.
    Hunt(u32),
    /// A site in its build queue.
    Site(u32),
    /// A gather whose resource had gone before a load, its point the tile's centre.
    Search((u16, u16)),
    /// Nothing: a walk to a unit that is gone.
    Nothing,
}

/// The gather goal with neither a resource nor a storage.
const NO_RESOURCE: Target = Target::Gather { resource: None, storage: None, mode: Mode::Storage };

/// The gather goal on `resource`.
fn gather_target(resource: u32) -> Target {
    let target = Target::Gather { resource: Some(resource), storage: None, mode: Mode::Resource };
    assert!(resource != NO_TARGET, "a resource");
    assert!(matches!(target, Target::Gather { .. }));
    target
}

/// A walk to `point` that nobody ordered (`EEUGLocation` 00614d47 with player 0, 00625384).
fn walk_to(point: (f32, f32)) -> Taken {
    let Some((x, y)) = crate::clicked_point::tile_of((point.0.to_bits(), point.1.to_bits())) else {
        return Taken::Nothing;
    };
    let exact = Point::exact(point.0, point.1, 0.0);
    let facing = crate::behavior::Facing::NONE;
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    Taken::Goal(Target::Location { x, y, point: exact, facing }, false)
}

#[cfg(test)]
mod tests {
    use crate::behavior::action::{CHECK_RANGE, PREPARE_TO_MOVE};
    extern crate std;
    use super::*;
    use crate::command::{Action, Command, Queued};
    use crate::world::tests::Fixture;

    /// A rally click decides its goal by the unit under it, as `EEMSetRallyGoal::Execute`
    /// (004be00d) tests in order: the ground a place; a tree with wood left a gather; another
    /// player's unit whose owner is at war with the sender and is seen an attack, the same unit
    /// without the war a place at the click; the sender's damaged building a repair; a unit
    /// gone changes nothing; the building itself clears. An appended click adds behind, and the
    /// goals survive a save.
    #[test]
    fn a_rally_click_decides_its_goal_by_the_unit_under_it() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(5);
        world.set_sees_all(1, true);
        world.set_war(2, 1, false);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let other = world.spawn(1, 4, 8.5, 5.5, None).unwrap();
        let tree = world.spawn(0, 3, 5.5, 8.5, None).unwrap();
        let enemy = world.spawn(2, 1, 3.5, 4.5, None).unwrap();
        world.selection_add(1, hall);
        let index = world.index_of(other).unwrap();
        world.unit_mut(index).hit_points = 300;
        let mut sequence = 0;
        let mut click = |world: &mut World<'_>, target, append| {
            let tile = (3, 4);
            let action = if append {
                Action::Queue { unit: hall, order: Queued::Rally { tile, target } }
            } else {
                Action::SetRally { building: hall, tile, target }
            };
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            sequence += 1;
            world.step();
            world.unit(hall).unwrap().rally
        };
        let first = |r: Rallies| r.first();
        let place = Rally::Place { tile: (3, 4), point: Point::Centre };
        assert_eq!(first(click(&mut world, NO_TARGET, false)), Some(place));
        let gather = world.rally_gather(tree);
        assert_eq!(first(click(&mut world, tree, false)), Some(gather), "wood left");
        assert_eq!(first(click(&mut world, enemy, false)), Some(place));
        world.set_war(2, 1, true);
        let attack = Rally::Attack { target: enemy, tile: (3, 4), loaded: false };
        assert_eq!(first(click(&mut world, enemy, false)), Some(attack), "at war and seen");
        let repair = world.rally_build(other, true);
        assert_eq!(first(click(&mut world, other, false)), Some(repair), "a damaged building");
        assert_eq!(first(click(&mut world, 9999, false)), Some(repair), "a unit gone: nothing");
        let both = click(&mut world, tree, true);
        assert_eq!(both.goals(), [repair, gather], "appended behind");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut world, &bytes[..length]).unwrap();
        assert_eq!(world.unit(hall).unwrap().rally, both, "saved");
        assert!(click(&mut world, hall, true).is_empty(), "the building itself clears");
    }

    /// A rally on an animal keeps the centre of the tile it stood on at the click (0060f6a4):
    /// the point stays when the animal walks on, and when it is gone. A goal saved before the
    /// tile was kept, which reads as (0, 0), leads to where the animal stands.
    #[test]
    fn a_rally_on_an_animal_keeps_its_first_tile() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let animal = world.spawn(0, 3, 5.5, 8.5, None).unwrap();
        let rally = world.rally_gather(animal);
        assert_eq!(rally, Rally::Gather { resource: animal, tile: (5, 8) });
        assert_eq!(Rally::from_words(rally.words()), Some(rally), "saved with its tile");
        let index = world.index_of(animal).unwrap();
        world.unit_mut(index).x = 2.5;
        world.moved(index);
        assert_eq!(world.rally_point(rally), Some((5.5, 8.5)), "where it stood");
        let older = Rally::from_words((3, animal, 0, 0)).unwrap();
        assert_eq!(world.rally_point(older), Some((2.5, 8.5)), "where it stands");
        let gone = Rally::Gather { resource: 9999, tile: (5, 8) };
        assert_eq!(world.rally_point(gone), Some((5.5, 8.5)), "gone, the point stays");
    }

    /// A rally on a resource that was gone as the game was saved: the record names none and
    /// keeps the point (00611268, 00611117), so a soldier trained after the load comes out toward
    /// it and walks there, and a citizen takes the goal and looks for another resource
    /// (0061058d). Found by a player's own late game saved by NeoEE, which parted 1,513 ticks
    /// after the load. The original's record and the port's own save both keep it.
    #[test]
    fn a_loaded_rally_to_a_resource_gone_keeps_its_point() {
        use scenario::persist::Field;
        use scenario::players_fields::{Goal as Record, GoalBase, GoalFields};
        crate::behavior::tests::with_script_and(
            0,
            |fixture| fixture.classes[2].unit_class = 6,
            |world| {
                let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let record = Record {
                    kind: 6,
                    base: GoalBase { flag_1c: 1, ..GoalBase::blank() },
                    fields: GoalFields::Gather {
                        target: u32::MAX,
                        site: u32::MAX,
                        flag_a: 0,
                        point_a: [9.5, 7.5, 0.0],
                        flag_b: 0,
                        point_b: [9.5, 7.5, 0.0],
                    },
                };
                let building = *world.unit(hall).unwrap();
                let rally = crate::restore::rally_of(world, &building, &record);
                let rally = rally.expect("kept with no resource");
                assert_eq!(rally, Rally::Gather { resource: NO_TARGET, tile: (9, 7) });
                assert_eq!(Rally::from_words(rally.words()), Some(rally), "saved");
                assert_eq!(world.rally_point(rally), Some((9.5, 7.5)), "the point stays");
                let Target::Gather { resource, storage, .. } = world.rally_goal(rally).target
                else {
                    panic!("a gather")
                };
                assert_eq!((resource, storage), (None, None), "written as it was read");
                let [soldier] = rallied(world, &[rally], (1, [(6.5, 7.5)]));
                let unit = *world.unit(soldier).unwrap();
                let Target::Location { x, y, .. } = unit.goal.target else { panic!("a walk") };
                assert!(x.abs_diff(9) <= 1 && y.abs_diff(7) <= 1, "to the point: {x}, {y}");
                assert_eq!((unit.goal.player, unit.action), (false, PREPARE_TO_MOVE), "nobody's");
                let [citizen] = rallied(world, &[rally], (2, [(7.5, 8.5)]));
                let unit = *world.unit(citizen).unwrap();
                assert!(matches!(unit.goal.target, Target::Gather { .. }), "the goal itself");
                assert!(unit.goal.player, "the click's");
                assert_eq!(unit.spot.map(|(x, y, _)| (x, y)), Some((9.5, 7.5)), "and its point");
                assert_eq!(unit.action, crate::behavior::citizen::FIND_NEW_RESOURCE, "it looks");
            },
        );
    }

    /// A garrison building's rally into itself lasts through a load: its goal names the building
    /// as its container (006139e8 looks it up by its id alone). Found by a player's own late game
    /// saved by NeoEE, whose Capitol trained a citizen 143 ticks after the load that went in there.
    #[test]
    fn a_loaded_rally_into_the_building_itself_is_kept() {
        use scenario::persist::{Field, List};
        use scenario::players_fields::{ContainerGoal, Goal as Record, GoalBase, GoalFields};
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[2].can_garrison = true;
                fixture.classes[4].garrison_capacity = 2;
            },
            |world| {
                let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let container = ContainerGoal {
                    container: hall,
                    passengers: List::EMPTY,
                    float: 5.76,
                    point: [5.0, 5.0, 0.0],
                    tiles: [[5, 5]; 2],
                };
                let record = Record {
                    kind: 12,
                    base: GoalBase { flag_1c: 1, ..GoalBase::blank() },
                    fields: GoalFields::LoadGarrison { container, words: [2, 0], flag: 1 },
                };
                let building = *world.unit(hall).unwrap();
                let rally = crate::restore::rally_of(world, &building, &record);
                let at = Some((5.0f32.to_bits(), 5.0f32.to_bits()));
                let kept = Some(Rally::Garrison { container: hall, at, lost: 0, count: Some(2) });
                assert_eq!(rally, kept, "kept on itself, at the file's point");
            },
        );
    }

    /// A rally's click on a damaged building keeps the point it stood at (0060bad0): a trained
    /// unit faces there while the building falls and shakes, once it is gone, and when another
    /// takes its place. NeoEE's own numbers: deathmatch 1155's branch 1 of `cargo oracle
    /// branch`, tick 9522, a citizen let out at (114.85, 57.85) with the building, which stood
    /// at (103, 50), shaken to (103.051163, 50.01432): its transformation's sine is 0.8337.
    /// A goal saved before the point was kept leads to where the site stands.
    #[test]
    fn a_rally_on_a_damaged_building_keeps_its_first_point() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let site = world.spawn(1, 4, 5.5, 8.5, None).unwrap();
        let index = world.index_of(site).unwrap();
        let full = world.unit(site).unwrap().hit_points;
        world.unit_mut(index).hit_points = full - 1;
        let Click::Goal(rally) = world.rally_click(1, index, (5, 8), site) else {
            panic!("a repair")
        };
        let at = Some((5.5f32.to_bits(), 8.5f32.to_bits()));
        assert_eq!(rally, Rally::Build { site, repair: true, at });
        assert_eq!(Rally::from_words(rally.words()), Some(rally), "saved with its point");
        world.unit_mut(index).x = 5.551_163;
        world.unit_mut(index).y = 8.514_32;
        assert_eq!(world.rally_point(rally), Some((5.5, 8.5)), "where it stood");
        let older = Rally::from_words((4, site, 1, 0)).unwrap();
        assert_eq!(world.rally_point(older), Some((5.551_163, 8.514_32)), "where it stands");
        let gone = Rally::Build { site: 9999, repair: false, at };
        assert_eq!(world.rally_point(gone), Some((5.5, 8.5)), "gone, the point stays");
        assert_eq!(Rally::from_words(gone.words()), Some(gone), "a build as well");
        assert_eq!(Rally::from_words((7, site, f32::NAN.to_bits(), 0)), None, "no point");
        let sine = |(x, y): (f32, f32)| (114.85 - x) / (114.85 - x).hypot(57.85 - y);
        assert!((sine((103.0, 50.0)) - 0.8337).abs() < 5.0e-5, "NeoEE's facing");
        assert!((sine((103.051_16, 50.014_32)) - 0.8337).abs() > 5.0e-4, "not the shaken one");
    }

    /// A rally rings the selection's goals (`ShowOrderMarkerEffects_004b12a2` from 004be00d,
    /// queue 1): a place rings record 184 on the selected building at the tile's centre on the
    /// ground, a tree record 186 on nothing (a gather names the tree but rings no working
    /// goal's unit), shown to the sender; a cleared rally rings nothing.
    #[test]
    fn a_rally_rings_the_selections_rally_goals() {
        use crate::order_markers::{MOVE, OTHER};
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(5);
        world.set_sees_all(1, true);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let tree = world.spawn(0, 3, 5.5, 8.5, None).unwrap();
        let mut sequence = 0;
        let mut send = |world: &mut World<'_>, action| {
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            sequence += 1;
            world.step();
            let (markers, made) = world.order_markers();
            (markers.last().copied(), made)
        };
        send(&mut world, Action::Select { unit: hall });
        let (marker, made) =
            send(&mut world, Action::SetRally { building: hall, tile: (3, 4), target: NO_TARGET });
        let marker = marker.expect("a ring for the place");
        assert_eq!((made, marker.record, marker.unit, marker.queue), (1, MOVE, Some(hall), 1));
        assert_eq!(
            (marker.point[0], marker.point[1], marker.player),
            (3.5, 4.5, 1),
            "the tile's centre"
        );
        let (marker, made) =
            send(&mut world, Action::SetRally { building: hall, tile: (5, 8), target: tree });
        assert_eq!(made, 1, "a gather's ring names a working goal's unit: none");
        assert_ne!(marker.map(|m| m.record), Some(OTHER), "no ring of 186");
        let (_, made) =
            send(&mut world, Action::SetRally { building: hall, tile: (5, 5), target: hall });
        assert_eq!(made, 1, "a cleared rally rings nothing");
    }

    /// A rally clicked past the edge of the map's grid is kept, with no ring, and the walk it
    /// gives a trained unit ends on the map: 004be00d tests no bound, and 006253bf..00625504
    /// takes the last tile of the line towards the point that the building may stand on. (Live
    /// game Ships1 rallied a Dock to (151, 86) on a grid of 150: NeoEE's boats sail that way.)
    #[test]
    fn a_rally_past_the_edge_is_kept() {
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        // Ground the building may stand on, and a body for the soldier to find room for.
        fixture.classes[4].passes = [true; crate::map::TILE_CLASS_COUNT];
        fixture.classes[1].inner_collision_sphere = 0.25;
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let soldier = world.spawn(1, 1, 8.5, 5.5, None).unwrap();
        let side = u16::try_from(world.map().side()).unwrap();
        let send = |world: &mut World<'_>, sequence, action| {
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            world.step();
        };
        send(&mut world, 0, Action::Select { unit: hall });
        let made = world.order_markers().1;
        let tile = (side + 1, 5);
        send(&mut world, 1, Action::SetRally { building: hall, tile, target: NO_TARGET });
        let building = *world.unit(hall).unwrap();
        assert_eq!(building.rally.goals(), [Rally::Place { tile, point: Point::Centre }]);
        assert_eq!(world.order_markers().1, made, "no ring off the map");
        let to = world.rally_point(building.rally.goals()[0]).unwrap();
        assert_eq!(to, (f32::from(side) + 1.5, 5.5), "the point as clicked");
        let unit = *world.unit(soldier).unwrap();
        let (x, y) = world.rally_spot(&building, &unit, to).expect("a spot on the map");
        assert!(x > unit.x && x < f32::from(side), "towards the edge: {x}");
        assert!((y - 5.5).abs() < 2.0, "along the line: {y}");
    }

    /// A rally reaches the selected buildings in the selection's order (004be00d walks it from
    /// its first unit), not the unit table's: three halls selected last made first take it that
    /// way whichever is commanded, another class is passed by, and a hall that is not selected
    /// takes nothing, its order passing to the selected halls alone (004be417..004be5dc).
    #[test]
    fn a_rally_is_taken_in_the_selections_order() {
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(5);
        let halls = [(3.5, 3.5), (6.5, 3.5), (9.5, 3.5), (3.5, 8.5)]
            .map(|(x, y)| world.spawn(1, 4, x, y, None).unwrap());
        let soldier = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        for (sequence, unit) in (0u32..).zip([halls[2], soldier, halls[0], halls[1]]) {
            let action = Action::Select { unit };
            world.submit(Command { tick: world.tick(), player: 1, sequence, action }).unwrap();
        }
        world.step();
        let at = halls.map(|id| world.index_of(id).unwrap());
        let takers = |building: u32| {
            let (takers, count) = world.rally_takers(1, building);
            takers[..count].to_vec()
        };
        assert_eq!(takers(at[0]), [at[2], at[0], at[1]], "the selection's order");
        assert_eq!(takers(at[2]), [at[2], at[0], at[1]], "whichever is commanded");
        assert_eq!(takers(at[3]), [at[2], at[0], at[1]], "not selected: not taking it");
    }

    /// A trained unit takes its building's rally goals (`UpdateProduction_00624df8`): with the
    /// rally on a tree, the citizen the town center trains goes to gather it; with it on an
    /// enemy at war, the next one attacks.
    #[test]
    fn trained_units_take_the_rally_on_a_unit() {
        let prepare = |fixture: &mut Fixture| fixture.players = 3;
        crate::behavior::citizens::tests::with_fixture(prepare, rally_on_a_unit);
    }

    /// [`trained_units_take_the_rally_on_a_unit`] on a world whose citizens run the script.
    fn rally_on_a_unit(world: &mut World<'_>) {
        world.set_sees_all(1, true);
        world.set_war(2, 1, true);
        world.set_stockpile(1, [0, 0, 30, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let tree = world.spawn(0, 3, 5.5, 8.5, None).unwrap();
        let enemy = world.spawn(2, 1, 2.5, 5.5, None).unwrap();
        world.selection_add(1, hall);
        let mut sequence = 0;
        let mut trained = |world: &mut World<'_>, target| {
            let tick = world.tick();
            let orders = [
                Action::SetRally { building: hall, tile: (3, 4), target },
                Action::Train { building: hall, class: 2 },
            ];
            for action in orders {
                world.submit(Command { tick, player: 1, sequence, action }).unwrap();
                sequence += 1;
            }
            let before = world.units().iter().filter(|u| u.class == 2).count();
            (0..200)
                .find_map(|_| {
                    world.step();
                    world.units().iter().filter(|u| u.class == 2).nth(before).copied()
                })
                .expect("a citizen trained")
        };
        let gatherer = trained(world, tree);
        let gathers = gatherer.order_goal().target;
        assert!(
            matches!(gathers, Target::Gather { resource: Some(r), .. } if r == tree),
            "the tree: {gathers:?}"
        );
        let fighter = trained(world, enemy);
        let attacks = fighter.order_goal().target;
        assert!(
            matches!(attacks, Target::Unit { id, .. } if id == enemy),
            "the enemy: {attacks:?}"
        );
        assert!(world.unit(hall).unwrap().rally.first().is_some(), "the rally stays");
    }

    /// A hall at (5.5, 5.5) with `goals` for its rally, and units of class `class` made beside
    /// it at `spots`, each taking the rally as it is made.
    fn rallied<const N: usize>(
        world: &mut World<'_>,
        goals: &[Rally],
        (class, spots): (u16, [(f32, f32); N]),
    ) -> [u32; N] {
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let building = world.index_of(hall).unwrap();
        for goal in goals {
            assert!(world.unit_mut(building).rally.push(*goal), "a rally");
        }
        spots.map(|(x, y)| {
            let unit = world.spawn(1, class, x, y, None).unwrap();
            world.take_rallies(building, unit);
            unit
        })
    }

    /// The original's queue 1 has no bound (`AppendGoal_004412d4`): shifted clicks past the room
    /// in the building join its rally all the same, a save keeps them, a trained citizen takes
    /// every one in order, and a plain click replaces them all.
    #[test]
    fn a_rally_longer_than_the_buildings_room_is_kept_whole() {
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let tree = world.spawn(0, 3, 9.5, 8.5, None).unwrap();
                let building = world.index_of(hall).unwrap();
                let place = |x: u16| Rally::Place { tile: (x, 9), point: Point::Centre };
                for x in 1..=10 {
                    world.take_rally(building, Click::Goal(place(x)), true);
                }
                let gather = world.rally_gather(tree);
                world.take_rally(building, Click::Goal(gather), true);
                assert_eq!(world.unit(hall).unwrap().rally.goals().len(), RALLIES_MAX);
                assert_eq!(world.tail_goals(hall, 1).count(), 11 - RALLIES_MAX, "the rest behind");
                let before = world.checksum();
                let mut bytes = std::vec![0u8; 1 << 20];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                crate::save::load(world, &bytes[..length]).unwrap();
                assert_eq!(world.checksum(), before, "saved");
                let citizen = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
                world.take_rallies(building, citizen);
                let unit = *world.unit(citizen).unwrap();
                let taken: std::vec::Vec<_> = core::iter::once(&unit.goal)
                    .chain(world.goals_queued(&unit))
                    .map(|goal| (goal.player, goal.target))
                    .collect();
                assert_eq!(taken.len(), 11, "every goal: {taken:?}");
                assert!(
                    taken.iter().all(|(player, _)| *player),
                    "a player's, as the clicks made them"
                );
                let last = taken[10].1;
                assert!(matches!(last, Target::Gather { resource: Some(r), .. } if r == tree));
                world.take_rally(building, Click::Goal(place(3)), false);
                assert_eq!(world.unit(hall).unwrap().rally.goals(), [place(3)], "a plain click");
                assert_eq!(world.tail_goals(hall, 1).count(), 0, "nothing behind it");
            },
        );
    }

    /// A walk's point (006253bf..00625504): not the click's but the first with room for the unit
    /// on the click's tile, then, for one trained while another stands there, the next; nobody
    /// claims the click itself.
    #[test]
    fn a_rallied_unit_walks_to_room_near_the_click() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[1].inner_collision_sphere = 0.5;
                fixture.classes[1].outer_collision_sphere = 0.5;
                fixture.classes[1].path_obstacle = true;
            },
            |world| {
                let click = Rally::at((9.75f32.to_bits(), 6.75f32.to_bits())).unwrap();
                let point = |world: &World<'_>, id: u32| match world.unit(id).unwrap().goal {
                    Goal { target: Target::Location { x, y, point, .. }, player, .. } => {
                        assert!(player, "the click's own goal, cloned");
                        assert_eq!(world.unit(id).unwrap().action, PREPARE_TO_MOVE);
                        point.plane((x, y))
                    }
                    other => panic!("a walk: {other:?}"),
                };
                let [first] = rallied(world, &[click], (1, [(7.5, 5.5)]));
                assert_eq!(point(world, first), (9.25, 6.25), "the tile's first spot with room");
                // The first has come to stand there.
                let at = world.index_of(first).unwrap();
                world.relocate(at, 8.5, 5.75);
                world.relocate(at, 9.25, 6.25);
                let [second] = rallied(world, &[click], (1, [(7.5, 6.5)]));
                let next = point(world, second);
                assert_ne!(next, (9.25, 6.25), "another's place");
                assert!((next.0 - 9.5).abs() < 2.0 && (next.1 - 6.5).abs() < 2.0, "near: {next:?}");
            },
        );
    }

    /// Every goal is appended before the first is entered, once (00624df8): a site joins the
    /// build queue and the walk behind it leaves it there; an attack enters CheckRange (its
    /// goal slot 0x30, 2013); a goal a soldier cannot take is a walk nobody ordered.
    #[test]
    fn rally_goals_are_all_taken_then_entered_once() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[2].unit_class = 6;
            },
            |world| {
                world.set_war(1, 0, true);
                let place = Rally::at((9.5f32.to_bits(), 6.5f32.to_bits())).unwrap();
                let site = world.spawn(1, 4, 3.5, 8.5, None).unwrap();
                let build = world.rally_build(site, true);
                let goals = [place, build, place];
                let [citizen] = rallied(world, &goals, (2, [(7.5, 5.5)]));
                let unit = *world.unit(citizen).unwrap();
                assert_eq!((unit.build_count, unit.builds[0]), (1, site), "the site queued");
                assert!(matches!(unit.goal.target, Target::Location { .. }), "the walk first");
                assert_eq!(unit.queued.len(), 1, "and the other behind it");
                let [soldier] = rallied(world, &[build], (1, [(7.5, 6.5)]));
                let unit = *world.unit(soldier).unwrap();
                assert!(matches!(unit.goal.target, Target::Location { .. }) && !unit.goal.player);
                assert_eq!(unit.build_count, 0, "no builder");
                let enemy = world.spawn(0, 1, 9.5, 3.5, None).unwrap();
                let attack = Rally::Attack { target: enemy, tile: (9, 3), loaded: false };
                let [soldier] = rallied(world, &[attack, place], (1, [(6.5, 7.5)]));
                let unit = *world.unit(soldier).unwrap();
                assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == enemy));
                assert_eq!(unit.action, CHECK_RANGE, "not InitialAttackState");
                assert_eq!(unit.queued.len(), 1, "the walk behind the attack");
            },
        );
    }

    /// A rally outlives what it was set on: a soldier trained after the target died and its body
    /// went still takes the attack (0060b96b asks no life), a citizen the gather of an animal
    /// eaten up (0062554d, whatever is left), and a unit whose garrison fell walks to where it
    /// stood (goal slot 0x30, 006255be).
    #[test]
    fn a_rally_outlives_its_target() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[2].unit_class = 6;
                fixture.classes[2].carry_capacity = 10.0;
                fixture.classes[1].resource_type = 2;
                fixture.classes[1].can_garrison = true;
                fixture.classes[4].garrison_capacity = 5;
            },
            |world| {
                world.set_war(1, 0, true);
                world.set_sees_all(1, true);
                let prey = world.spawn(0, 1, 9.5, 3.5, None).unwrap();
                let house = world.spawn(1, 4, 3.5, 8.5, None).unwrap();
                world.step();
                for id in [prey, house] {
                    let index = world.index_of(id).unwrap();
                    let unit = world.unit_mut(index);
                    (unit.alive, unit.deleted) = (false, true);
                    (unit.hit_points, unit.amount) = (0, 0);
                }
                let attack = Rally::Attack { target: prey, tile: (9, 3), loaded: false };
                let [soldier] = rallied(world, &[attack], (1, [(6.5, 7.5)]));
                let unit = *world.unit(soldier).unwrap();
                assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == prey));
                assert_eq!(unit.action, CHECK_RANGE, "the attack's action");
                let [citizen] = rallied(world, &[attack], (2, [(7.5, 5.5)]));
                let goal = world.unit(citizen).unwrap().goal.target;
                let hunts = matches!(goal, Target::Gather { resource: Some(r), .. } if r == prey);
                assert!(hunts, "{goal:?}");
                let inside = Rally::Garrison { container: house, at: None, lost: 0, count: None };
                let [soldier] = rallied(world, &[inside], (1, [(7.5, 7.5)]));
                let unit = *world.unit(soldier).unwrap();
                assert!(matches!(unit.goal.target, Target::Location { .. }), "{:?}", unit.goal);
                assert_eq!(unit.action, PREPARE_TO_MOVE, "on its way");
                assert_eq!(unit.garrison_into, None, "into nothing");
            },
        );
    }

    /// A garrison rebuilt in place while it rallies into itself keeps its goal on the unit it
    /// was (006146f2 tests the holder), and that object stays where it was killed: a unit whose
    /// class cannot garrison, trained after, walks to its position (0062533f, slot 0x5c), one
    /// that can to its tile, into nothing. NeoEE's own: the friend's autosave 23, where a hero
    /// of the Capitol 020028ea, rebuilt from the Town Center 0200187a, has a walk at tick 2,339.
    #[test]
    fn a_rebuilt_garrisons_rally_into_itself_leads_to_where_it_stood() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[1].can_garrison = true;
                fixture.classes[4].garrison_capacity = 5;
            },
            |world| {
                let hall = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
                world.step();
                let index = world.index_of(hall).unwrap();
                let corner = world.anchor_tile(world.unit(hall).unwrap());
                let corner = crate::physics::waypoint(corner);
                let at = Some((f32::from(corner.0).to_bits(), f32::from(corner.1).to_bits()));
                let inside = Rally::Garrison { container: hall, at: None, lost: 0, count: None };
                world.unit_mut(index).rally = Rallies::from_goals(&[inside]).unwrap();
                world.added.ticking = true;
                let _ = world.rebuild_as_new(index, 1, 4);
                let new = world.units()[crate::map::index(index)].id;
                world.queue_swap_from((1, 4), hall, new);
                world.add_pending_units();
                world.added.ticking = false;
                world.apply_unit_swaps();
                assert!(world.unit(hall).is_none(), "its old id is nobody's");
                let trainer = *world.unit(new).unwrap();
                let kept = Rally::Garrison { container: hall, at, lost: 3, count: None };
                assert_eq!(trainer.rally.goals(), [kept], "still on the old one, at its corner");
                let toward = (f32::from(corner.0), f32::from(corner.1));
                assert_eq!(world.rally_point(kept), Some(toward), "a new unit comes out so");
                let hero = world.spawn(1, 2, 3.5, 9.5, None).unwrap();
                let unit = *world.unit(hero).unwrap();
                assert!(!world.class_of(&unit).can_garrison, "a walker");
                let walk = walk_to((trainer.x, trainer.y));
                assert_eq!(world.trained_goal(&trainer, &unit, kept), walk);
                let soldier = world.spawn(1, 1, 4.5, 9.5, None).unwrap();
                let unit = *world.unit(soldier).unwrap();
                let Taken::Goal(Target::Board { container, x, y, .. }, true) =
                    world.trained_goal(&trainer, &unit, kept)
                else {
                    panic!("a garrison")
                };
                assert_eq!((container, (x, y)), (hall, crate::physics::waypoint(trainer.tile())));
                let other = Some((1.0f32.to_bits(), 1.0f32.to_bits()));
                let lost = Rally::Garrison { container: hall, at: other, lost: 0, count: None };
                let own = crate::behavior::OwnSet::LISTED;
                let nowhere = Target::Board { container: hall, x: 0, y: 0, garrison: true, own };
                let taken = world.trained_goal(&trainer, &unit, lost);
                assert_eq!(taken, Taken::Goal(nowhere, true), "not the trainer's place");
            },
        );
    }

    /// A rally's building replaced this tick is the old one still: the goal a trained soldier
    /// clones keeps its tile (0060ad45 reads the unit held, whatever its life; `IsValid` asks no
    /// hit points), attack or garrison, not the map's corner.
    #[test]
    fn a_rallys_building_replaced_this_tick_keeps_its_tile() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[4].combat_type = Some(0); // One the soldier can hurt.
                fixture.classes[1].can_garrison = true;
                fixture.classes.resize(6, crate::classes::Class::default());
                fixture.classes[5] = fixture.classes[4];
            },
            |world| {
                let trainer = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let soldier = world.spawn(1, 1, 4.5, 9.5, None).unwrap();
                let target = world.spawn(0, 4, 9.5, 6.5, None).unwrap();
                world.set_war(1, 0, true);
                let trainer = *world.unit(trainer).unwrap();
                let unit = *world.unit(soldier).unwrap();
                let rallies = [
                    Rally::Attack { target, tile: (9, 6), loaded: false },
                    Rally::Garrison { container: target, at: None, lost: 0, count: None },
                ];
                let before = rallies.map(|rally| world.trained_goal(&trainer, &unit, rally));
                assert!(matches!(before[0], Taken::Goal(Target::Unit { .. }, true)), "attacks");
                world.added.ticking = true;
                world.convert_units(0, 4, 5);
                assert!(world.index_of(target).is_none(), "rebuilt under a new id");
                let after = rallies.map(|rally| world.trained_goal(&trainer, &unit, rally));
                assert_eq!(after, before, "the old one's tile");
                assert_ne!(world.goal_tile_of(target), (0, 0), "a shot's goal the same");
            },
        );
    }

    /// The emulator's battle 91013 at tick 4319: a gunship trained on an attack rally holds its
    /// building target's tile, the footprint's low corner (`Clone` 0060b017, the constructor
    /// 0060adfc: `+0x1c`, `+0x20`), as an attack order's goal does, not the tile of its middle,
    /// whose difference EnemyUnitMoved would take for a move.
    #[test]
    fn a_trained_attack_keeps_its_buildings_corner() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[4].tile_size = 4;
                fixture.classes[4].combat_type = Some(0); // One the soldier can hurt.
            },
            |world| {
                world.set_war(1, 0, true);
                let house = world.spawn(0, 4, 9.0, 4.0, None).unwrap();
                assert_eq!(world.unit(house).unwrap().tile(), (9, 4), "its middle");
                let attack = Rally::Attack { target: house, tile: (7, 2), loaded: false };
                let [soldier] = rallied(world, &[attack], (1, [(6.5, 8.5)]));
                let goal = world.unit(soldier).unwrap().goal.target;
                assert_eq!(goal, Target::Unit { id: house, tile: (7, 2) }, "its low corner");
            },
        );
    }

    /// The mixed game 318 at tick 4539: a citizen trained on an attack rally at an enemy's Dock,
    /// whose class has a food type and nothing in it, keeps the attack while the Dock's low
    /// corner is on deep water (00616311 asks the tile at the unit's `+0x14`), whatever is under
    /// its middle; with the corner ashore it is sent to gather there (0062554d asks no amount).
    #[test]
    fn a_dock_is_attacked_by_its_low_corners_water() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[2].unit_class = 6;
                fixture.classes[2].carry_capacity = 10.0;
                fixture.classes[4].tile_size = 2;
                fixture.classes[4].resource_type = 2;
                fixture.classes[4].combat_type = Some(0);
            },
            |world| {
                world.set_war(1, 0, true);
                world.set_sees_all(1, true);
                let dock = world.spawn(0, 4, 9.0, 4.0, None).unwrap();
                assert_eq!(world.unit(dock).unwrap().tile(), (9, 4), "its middle");
                let attack = Rally::Attack { target: dock, tile: (8, 3), loaded: false };
                let deep = crate::map::TILE_CLASS_DEEP_WATER;
                assert!(world.map_mut().set_class(9, 4, deep));
                let [ashore] = rallied(world, &[attack], (2, [(6.5, 8.5)]));
                let goal = world.unit(ashore).unwrap().goal.target;
                let gathers = matches!(goal, Target::Gather { resource: Some(r), .. } if r == dock);
                assert!(gathers, "the corner is land: {goal:?}");
                assert!(world.map_mut().set_class(8, 3, deep));
                let [fighter] = rallied(world, &[attack], (2, [(5.5, 8.5)]));
                let goal = world.unit(fighter).unwrap().goal.target;
                assert_eq!(goal, Target::Unit { id: dock, tile: (8, 3) }, "the corner is deep");
            },
        );
    }

    /// Family 16 takes a building's queue 2 (00624f66), which only an airport's rally fills: a
    /// helicopter from an airport takes its command, one from any other building none.
    #[test]
    fn helicopters_take_queue_two() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[1].family = 16;
                let hall = fixture.classes[4];
                fixture.classes.resize(67, crate::classes::Class::default());
                fixture.classes[66] = hall;
            },
            |world| {
                let place = Rally::at((9.5f32.to_bits(), 6.5f32.to_bits())).unwrap();
                let [balloon] = rallied(world, &[place], (1, [(7.5, 5.5)]));
                assert!(!world.unit(balloon).unwrap().goal.is_some(), "queue 2 is empty");
                let airport = world.spawn(1, 66, 3.5, 8.5, None).unwrap();
                let index = world.index_of(airport).unwrap();
                let command = Goal { target: Target::location(9, 6), player: true, attempts: 0 };
                world.set_sortie(index, 1, command);
                let copter = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
                world.take_rallies(index, copter);
                let goal = world.unit(copter).unwrap().goal;
                assert!(matches!(goal.target, Target::Location { x: 9, y: 6, .. }), "{goal:?}");
            },
        );
    }

    /// An airport rallied to an attack its helicopter cannot make sends it to the goal's point
    /// (0062525d..006253a9, goal slot 10): beside the target, and toward the map's origin once a
    /// load made the goal (0060b4b6, 00628755), as the port's own save keeps it; a command given
    /// since leads to its target again, and so does the copy an upgraded or converted building
    /// holds of a rally (005e9f92, 0060b017).
    #[test]
    fn a_loaded_airport_command_leads_to_the_origin() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| {
                fixture.classes[1].family = 16;
                let hall = fixture.classes[4];
                fixture.classes.resize(67, crate::classes::Class::default());
                fixture.classes[66] = hall;
            },
            |world| {
                let target = world.spawn(0, 4, 9.5, 6.5, None).unwrap();
                let airport = world.spawn(1, 66, 3.5, 8.5, None).unwrap();
                let index = world.index_of(airport).unwrap();
                let tile = world.attack_tile(world.unit(target).unwrap());
                let command =
                    Goal { target: Target::Unit { id: target, tile }, player: true, attempts: 0 };
                let walk = |world: &mut World<'_>| {
                    let copter = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
                    assert!(!world.attack_valid(world.unit(copter).unwrap(), target), "at peace");
                    world.take_rallies(index, copter);
                    let goal = world.unit(copter).unwrap().goal;
                    let Target::Location { x, y, .. } = goal.target else { panic!("{goal:?}") };
                    let at = world.index_of(copter).unwrap();
                    world.unit_mut(at).hit_points = 0;
                    world.kill(at);
                    (x, y)
                };
                world.set_sortie(index, 1, command);
                let near = walk(world);
                assert!(near.0 >= 7, "toward the target: {near:?}");
                world.commands_loaded(index, 2, 1);
                let far = walk(world);
                assert!(far.0 <= 3 && far.1 <= 3, "toward the origin: {far:?}");
                let mut bytes = std::vec![0u8; 1 << 22];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                crate::save::load(world, &bytes[..length]).unwrap();
                assert_eq!(world.unit(airport).unwrap().loaded_commands, [0, 1, 0], "kept");
                world.replace_sorties(index, 1, command);
                assert_eq!(walk(world), near, "a new command");
                let loaded = Rally::Attack { target, tile, loaded: true };
                let rallies = Rallies::from_goals(&[loaded]).unwrap();
                let made = Rally::Attack { target, tile, loaded: false };
                assert_eq!(world.rally_cloned(rallies).goals(), [made], "a clone's is its own");
            },
        );
    }
}
