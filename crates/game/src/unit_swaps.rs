//! The tick's unit swaps (`EEPhysics+0xe8`, `notes/calamities.md` 5.2): a unit replaced by a
//! new one (a priest's conversion, `ChangeUnitOwner_00638670`; a wall piece rebuilt as a gate's
//! part, `ReplaceUnitWithClass_0062f192`) is queued with its replacement
//! (`EEPhysics::QueueUnitSwap` 0054770c), and at the tick's end, after every player has added
//! its new units and before the deletion lists (`EEPhysics_cpp_00545c8f`), each pair repoints
//! what still names the old unit (`EEPhysics::ApplyUnitReplacements_00547025`), then the list
//! is emptied:
//!
//! 1. A computer player's personnel (its slot 39 override 0043d7cc → `FUN_00483114`,
//!    `World::replace_in_personnel`), then every player but the world's (slots 1 up,
//!    `EEPlayer::ReplaceUnitsInGroups` 00558fa5)
//!    walks its units (`FUN_005ee5b3`): each goal of each of the unit's queues, head first (a
//!    trainer's rally goals and an airport's commands are queues 1 to 3), is asked to
//!    replace each pair in order (goal slot 27). The cast goal's (`EEUGCastCalamity::ReplaceUnit`
//!    0060ec0a) takes the new unit as its target when its target is the old one, whoever owns
//!    either; so do the attack goal's (0060b931, `goal+0x30`) and the heal goal's (00612f97,
//!    `SetHealee_00612de9`, the second gathered dropped). The gather goal's (006117d2) takes a
//!    new storage of the old one's owner, else has none. The build goal's
//!    (`EEUGBuildRepair::ReplaceUnit` 0060d759) takes a new site of its player's or of a player
//!    its player is not at war with, else has none. So a soldier goes on attacking a building
//!    that a tech just rebuilt, unless its own turn came between the two and found the old one
//!    dead. A transport's load goal and its passengers' clones (00613d0b) take the new container
//!    of the old one's owner, and their sets the new unit for the old
//!    (`World::replace_in_loads`). A projectile is on its player's list as well, so a shell in flight follows its target
//!    to the new unit (`World::replace_in_shots`). The unload goal's (`EEUGUnloadTransport::ReplaceUnit` 00616052) needs nothing
//!    here: the port's names no transport, and its other owner's branch needs hit points the
//!    old unit no longer has (`notes/movement.md` 5.7). The unit's build queue is then emptied
//!    and filled again with the new units in the old ones' places
//!    ([`World::replace_in_builds`]), so a citizen still builds or repairs a building rebuilt
//!    while it waited. Then each pair's new unit, when it is an
//!    unfinished wall, joins the player's repair sites (`crate::repair_sites`). Each player's
//!    selection (`+0x9bc`) lets the old unit go and, when the two units have one owner, takes
//!    the new one (`World::replace_in_selections`); air traffic follows, and the saved groups
//!    and the copies of the selection outside the world follow the log (`crate::swap_log`).
//! 2. Each pair in order (`ReplaceUnitEverywhere_00546f84`): every contagion, in its manager's
//!    order (`EEContagionManager::SwapUnit` 004af7da), lets the old unit go and takes the new
//!    (`EEContagionHelper::SwapUnit` 004af19e): when its list holds the old unit, it is erased
//!    (`EEContagionHelper::RemoveUnit` 004aeda3, through `ContagionReleaseInfected_004aee1a`
//!    with no release call: the old unit's affliction bit is cleared but the functor's release,
//!    which gives a plague's or fire's unit its deletable byte back and lets a cry's unit's
//!    morale go, is not run), and the new unit is appended unless listed already or without hit
//!    points (`ContagionAddInfected_004aea34` with no infection call: no blow, no morale lowered,
//!    no deletable byte cleared until the contagion's next damage).
//!
//! The contagions are the plague, fire, the famine, the cries and the Resonator: the classes
//! whose `Begin`, `PrepareInstance` or `Update` makes one (`EEContagionManager::
//! CreateContagion_004af420` from 004a950a, 004a9cfa, 004aabc0, 004ab4a0, 004abfbb). The port's
//! lists are [`Calamity::infected`], in insertion order like the original's vectors.
//!
//! **Does the old unit still have hit points?** No: both replacements kill it (slot 0x60), and
//! `EEUnit::Kill` (00616c31) zeroes them (`this[0xf] = 0`) whenever it had some, so a contagion
//! ticking between the replacement and the tick's end (one replaced while the units update,
//! before the calamities) has already let the old unit go as dead, with its release, and the
//! swap then finds nothing to do. The swap counts for the replacements made after the
//! calamities' tick: by the computer players and the triggers.
//!
//! 3. In step 1, after its units' goals, each player's selection (`+0x9bc`), for each pair in
//!    order with both units: when it holds the old unit, the old unit leaves (slot 10, the sort
//!    flag kept), and when the two units have one owner (`+0x18`) the new one joins at the end
//!    (slot 1, the flag set). So a unit rebuilt for its own player (a tech's conversion, a full
//!    garrison's upgrade, a gate's part: `ReplaceUnitWithClass_0062f192`) stays selected, and
//!    one given away does not ([`World::replace_in_selections`]).
//!
//! The rest of a swap (`ApplyUnitReplacements_00547025`, `00558fa5`, and pair by pair
//! `ReplaceUnitEverywhere_00546f84`) is done where each thing is kept: the twenty saved groups by
//! whoever keeps them, from [`crate::swap_log`] (`lockstep::original_orders`' `Selections`, and
//! the app's selection), the air traffic by `World::replace_in_air_traffic`, the scenario's ids by
//! `Triggers::replace_units`, and the camera and the effects by the app (`camera_keys`,
//! `unit_effects`).

use crate::behavior::{Goal, Target};
use crate::calamity::{
    Calamity, KIND_AREA_EFFECT, KIND_EXTRA_DAMAGE, KIND_FAMINE, KIND_FIRE, KIND_PLAGUE,
};
use crate::rally::Rally;
use crate::units::Unit;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The most swaps one tick queues **[port: the original's vector (`EEPhysics+0xe8`, 0054770c)
/// has no bound; past this the game stops]**. A tech rebuilds every unit its player has of a
/// class in one tick, walls and towers among them, so there is room for more than a player's
/// whole side: a recorded game queued 93, and one had 935 units of one player.
pub const SWAPS_MAX: usize = 4096;

const _: () = assert!(SWAPS_MAX <= u16::MAX as usize, "a count in a u16");
const _: () = assert!(SWAPS_MAX >= 5, "a gate's five pieces at least");

/// No class: an old unit that was making none.
const NOTHING: u16 = u16::MAX;

/// How an old unit's model stood as it was killed: its animation, the frame of it and the tilt
/// it held, with what steps the animation once more in the turn it still takes
/// ([`World::old_pose_turn`]). The kill changes none of them, and the new unit starts its
/// animation again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    animation: u8,
    frame: u16,
    held_tilt: Option<(f32, f32)>,
    animation_held: bool,
    frame_milliseconds: u32,
    speed: f32,
    yaw_rate: f32,
    /// Its target scan's countdown (`+0x2ac`), which the threat test asks of the dead too.
    scan_milliseconds: i32,
}

impl Pose {
    /// How `unit` stands.
    fn of(unit: &Unit) -> Pose {
        assert!(usize::from(unit.animation) < crate::animation::ANIMATIONS, "an animation");
        let Unit { animation, frame, held_tilt, animation_held, .. } = *unit;
        let Unit { frame_milliseconds, speed, yaw_rate, scan_milliseconds, .. } = *unit;
        assert!(speed.is_finite() && yaw_rate.is_finite(), "a unit's motion");
        Pose {
            animation,
            frame,
            held_tilt,
            animation_held,
            frame_milliseconds,
            speed,
            yaw_rate,
            scan_milliseconds,
        }
    }
}

/// A unit replaced this tick as the tiles still list it: killed, but on its tile until the
/// tick's deletions (`DeleteQueuedUnits` 0055f947), for the readers that ask no hit points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Remaining {
    pub(crate) owner: u8,
    pub(crate) class: u16,
    /// Its speed (`+0x238`), which its kill (005ed43f) leaves as it was.
    pub(crate) speed: f32,
    /// Its group (`+0x1c8`), which its kill leaves to the group's own upkeep.
    pub(crate) group: u16,
    /// Its place among that group's members (`EEGroup+0x24`).
    pub(crate) rank: u16,
    pub(crate) square: Square,
}

/// The square of tiles a unit is listed on: its low corner and its side.
type Square = ((u32, u32), u32);

/// The pairs queued this tick, old unit first, in queueing order.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UnitSwaps {
    pairs: [(u32, u32); SWAPS_MAX],
    /// Whose each old unit was, read as the pair is queued: a unit made anew in its own slot no
    /// longer answers to its old id, and the id's top byte names who made it, not who had it.
    owners: [u8; SWAPS_MAX],
    /// The class each old unit was of, as its new unit is of another.
    classes: [u16; SWAPS_MAX],
    /// The class of the unit each old unit was making, [`NOTHING`] for none.
    making: [u16; SWAPS_MAX],
    /// How each old unit stood, `None` where nothing noted it.
    poses: [Option<Pose>; SWAPS_MAX],
    /// The group each old unit was in and the square it was listed on, `None` for one on no list.
    places: [Option<(u16, Square)>; SWAPS_MAX],
    /// The rank each old unit had in that group.
    ranks: [u16; SWAPS_MAX],
    /// When each old unit came onto its tile's list ([`Unit::listed`]).
    stamps: [u32; SWAPS_MAX],
    /// When each old unit came into its region cell ([`Unit::regioned`]).
    region_stamps: [u32; SWAPS_MAX],
    count: u16,
}

impl UnitSwaps {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: UnitSwaps = UnitSwaps {
        pairs: [(0, 0); SWAPS_MAX],
        owners: [0; SWAPS_MAX],
        classes: [0; SWAPS_MAX],
        making: [NOTHING; SWAPS_MAX],
        poses: [None; SWAPS_MAX],
        places: [None; SWAPS_MAX],
        ranks: [0; SWAPS_MAX],
        stamps: [0; SWAPS_MAX],
        region_stamps: [0; SWAPS_MAX],
        count: 0,
    };

    /// Forgets every pair; what lies beside them is written as the next is queued.
    pub(crate) fn clear(&mut self) {
        self.count = 0;
        assert!(self.pairs().is_empty(), "emptied");
    }

    /// What decides later play (`crate::world::fields`): the pairs queued, none between ticks.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let UnitSwaps {
            pairs: _,
            owners: _,
            classes: _,
            making: _,
            poses: _,
            places: _,
            ranks: _,
            stamps: _,
            region_stamps: _,
            count,
        } = self;
        let pairs = self.pairs();
        assert_eq!(pairs.len(), usize::from(*count), "every pair queued");
        assert!(pairs.len() <= SWAPS_MAX, "a bounded list");
        pairs
    }

    /// The pairs queued.
    pub(crate) fn pairs(&self) -> &[(u32, u32)] {
        assert!(usize::from(self.count) <= SWAPS_MAX, "a bounded list");
        let pairs = &self.pairs[..usize::from(self.count)];
        assert!(pairs.iter().all(|(old, new)| old != new), "a unit is never its own swap");
        pairs
    }

    /// Notes the unit that `old`, whose pair is queued, was making. Its kill leaves the item in
    /// production (`+0x25c`) as a ruin's does (`World::ruin_keeps_production`).
    pub(crate) fn was_making(&mut self, old: u32, making: Option<u16>) {
        assert!(making != Some(NOTHING), "a class");
        let at = self.pairs().iter().position(|(queued, _)| *queued == old);
        assert!(at.is_some(), "a pair queued");
        if let Some(at) = at {
            self.making[at] = making.unwrap_or(NOTHING);
        }
    }

    /// Notes how `old`, whose pair is queued, stood before it was rebuilt.
    pub(crate) fn stood_as(&mut self, old: &Unit) {
        let at = self.pairs().iter().position(|(queued, _)| *queued == old.id);
        assert!(at.is_some(), "a pair queued");
        if let Some(at) = at {
            self.poses[at] = Some(Pose::of(old));
        }
    }

    /// Notes where `old`, whose pair is queued, is still listed, by the side of the square its
    /// class is listed on, and that it was in `group` as it was killed.
    pub(crate) fn listed_as(&mut self, old: &Unit, group: u16, (side, map_side): (u8, u32)) {
        let at = self.pairs().iter().position(|(queued, _)| *queued == old.id);
        assert!(at.is_some(), "a pair queued");
        let tile = crate::contacts::anchor(old, side, map_side);
        // One made this tick, or off the map, is on no tile.
        if let Some(at) = at.filter(|_| old.listed != 0 && tile != crate::contacts::END) {
            self.places[at] = Some((group, ((tile % 512, tile / 512), u32::from(side))));
            self.ranks[at] = old.group_rank;
            self.stamps[at] = old.listed;
            self.region_stamps[at] = old.regioned;
        }
        assert!(side > 0, "every unit stands on a tile");
    }

    /// The units replaced this tick that are still listed on a tile, in queueing order.
    pub(crate) fn remaining(&self) -> impl Iterator<Item = Remaining> + '_ {
        let count = usize::from(self.count);
        assert!(count <= SWAPS_MAX, "a bounded list");
        let places = self.places[..count].iter().zip(&self.poses[..count]).enumerate();
        places.filter_map(|(at, (place, pose))| {
            let (group, square) = (*place)?;
            let speed = (*pose)?.speed;
            let (owner, class, rank) = (self.owners[at], self.classes[at], self.ranks[at]);
            Some(Remaining { owner, class, speed, group, rank, square })
        })
    }

    /// Player `player`'s replaced units leave their groups, as its groups' upkeep drops the dead.
    pub(crate) fn leave_groups_of(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let count = usize::from(self.count);
        for (place, owner) in self.places[..count].iter_mut().zip(&self.owners[..count]) {
            if let Some((group, _)) = place.as_mut().filter(|_| *owner == player) {
                *group = crate::active_groups::NO_GROUP;
            }
        }
        assert!(count <= SWAPS_MAX, "a bounded list");
    }

    /// A new group takes slot `slot`, freed as the last living member of another left it: the
    /// units replaced this tick that were in that one are none of the new one's.
    pub(crate) fn group_made(&mut self, slot: u16) {
        assert!(slot != crate::active_groups::NO_GROUP, "a group");
        for (group, _) in self.places[..usize::from(self.count)].iter_mut().flatten() {
            if *group == slot {
                *group = crate::active_groups::NO_GROUP;
            }
        }
        assert!(self.remaining().all(|old| old.group != slot), "nobody replaced is in it");
    }

    /// The class of the unit that `old`, replaced this tick, was making.
    pub(crate) fn making(&self, old: u32) -> Option<u16> {
        let at = self.pairs().iter().position(|(queued, _)| *queued == old)?;
        assert!(at < usize::from(self.count), "a queued pair");
        Some(self.making[at]).filter(|class| *class != NOTHING)
    }

    /// The pair of the unit that `new` stands for until the tick's end, the first of them when
    /// it was replaced more than once: the one that was on the active list as the tick began.
    fn first_of(&self, new: u32) -> Option<usize> {
        let (mut now, mut first) = (new, None);
        for (at, (old, made)) in self.pairs().iter().enumerate().rev() {
            if *made == now {
                (now, first) = (*old, Some(at));
            }
        }
        assert!(first.is_none_or(|at| at < usize::from(self.count)), "a queued pair");
        assert!(first.is_some() || now == new, "never replaced");
        first
    }

    /// The class of the unit that `new` stands for until the tick's end, the first of them when
    /// it was replaced more than once: what is asked of the old unit's class in between.
    pub(crate) fn class_before(&self, new: u32) -> Option<u16> {
        let (mut now, mut class) = (new, None);
        for (at, (old, made)) in self.pairs().iter().enumerate().rev() {
            if *made == now {
                (now, class) = (*old, Some(self.classes[at]));
            }
        }
        assert!(class.is_none() || now != new, "another unit's");
        assert!(class.is_some() || now == new, "never replaced");
        class
    }

    /// The class unit `old` was of when its pair was queued, and the unit that stands in its
    /// place now: a unit replaced twice in a tick is followed through both pairs.
    pub(crate) fn replaced(&self, old: u32) -> Option<(u16, u32)> {
        let pairs = self.pairs();
        let first = pairs.iter().position(|(queued, _)| *queued == old)?;
        let mut now = pairs[first].1;
        for (queued, new) in &pairs[first + 1..] {
            if *queued == now {
                now = *new;
            }
        }
        assert!(first < usize::from(self.count), "a queued pair");
        assert!(now != old, "another unit");
        Some((self.classes[first], now))
    }

    /// Whose unit `old` was when its pair was queued, if one was.
    pub(crate) fn owner_of(&self, old: u32) -> Option<u8> {
        let at = self.pairs().iter().position(|(queued, _)| *queued == old)?;
        assert!(at < usize::from(self.count), "a queued pair");
        assert!(usize::from(self.owners[at]) < PLAYER_COUNT_MAX, "a player slot");
        Some(self.owners[at])
    }
}

/// What a rally goal does with a pair (goal slot 27).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Swapped {
    /// Nothing: it names another unit, or keeps the old one.
    Kept,
    /// It names the new unit, or none.
    To(Rally),
    /// Its queue advances past its first goal.
    Advanced,
}

/// Whether a calamity of kind `kind` keeps a contagion, whose list a swap repoints.
pub fn keeps_contagion(kind: i32) -> bool {
    let keeps = matches!(
        kind,
        KIND_PLAGUE | KIND_FIRE | KIND_FAMINE | KIND_EXTRA_DAMAGE | KIND_AREA_EFFECT
    );
    assert!(!keeps || kind > 0, "a calamity's kind");
    assert!(keeps || kind != KIND_PLAGUE, "the plague keeps one");
    keeps
}

impl Calamity {
    /// `EEContagionHelper::RemoveUnit` (004aeda3) without its release call: unit `id` leaves
    /// the list, the units after it moving up; whether it was listed.
    pub fn remove_infected(&mut self, id: u32) -> bool {
        let count = usize::from(self.infected_count);
        let Some(at) = self.infected[..count].iter().position(|u| *u == id) else {
            return false;
        };
        self.infected.copy_within(at + 1..count, at);
        self.infected_count -= 1;
        assert_eq!(usize::from(self.infected_count), count - 1, "one fewer");
        assert!(!self.afflicted().contains(&id), "listed once, now gone");
        true
    }
}

impl World<'_> {
    /// `EEPhysics::QueueUnitSwap` (0054770c): unit `old` is replaced by unit `new`, to be
    /// repointed at the tick's end ([`World::apply_unit_swaps`]).
    pub(crate) fn queue_unit_swap(&mut self, old: u32, new: u32) {
        let (owner, class) =
            self.unit(old).map_or(((old >> 24) as u8, 0), |unit| (unit.owner, unit.class));
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player's unit");
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        self.queue_swap_from((owner, class), old, new);
    }

    /// [`World::queue_unit_swap`] for an old unit known to have been `owner`'s, of `class`.
    pub(crate) fn queue_swap_from(&mut self, (owner, class): (u8, u16), old: u32, new: u32) {
        assert_ne!(old, new, "a replacement is another unit");
        let count = usize::from(self.unit_swaps.count);
        assert!(count < SWAPS_MAX, "room for a tick's swaps");
        self.unit_swaps.pairs[count] = (old, new);
        self.unit_swaps.owners[count] = owner;
        self.unit_swaps.classes[count] = class;
        self.unit_swaps.making[count] = NOTHING;
        self.unit_swaps.poses[count] = None;
        self.unit_swaps.places[count] = None;
        self.unit_swaps.count += 1;
        if let Some(index) = self.index_of(new).filter(|_| self.added.ticking) {
            self.units[crate::map::index(index)].swap_waits = true;
        }
        assert_eq!(self.unit_swaps.pairs().last(), Some(&(old, new)), "queued last");
    }

    /// The pairs queued so far this tick, old unit first, for the scenario's objects
    /// (`Triggers::replace_units`).
    pub fn queued_unit_swaps(&self) -> &[(u32, u32)] {
        let pairs = self.unit_swaps.pairs();
        assert!(pairs.len() <= SWAPS_MAX, "a bounded list");
        assert!(pairs.len() == usize::from(self.unit_swaps.count), "every pair queued");
        pairs
    }

    /// The tick's end for the swaps (`EEPhysics::ApplyUnitReplacements_00547025`): the
    /// players' goals, then each pair through the contagions; the list emptied.
    pub(crate) fn apply_unit_swaps(&mut self) {
        if self.unit_swaps.count == 0 {
            return;
        }
        #[allow(clippy::large_stack_arrays, reason = "32 KB, no allocation")]
        let mut queued = [(0u32, 0u32); SWAPS_MAX];
        let count = self.unit_swaps.pairs().len();
        queued[..count].copy_from_slice(self.unit_swaps.pairs());
        let pairs = &queued[..count];
        // Each computer player's slot 39 override (`EEComputerPlayer::ReplaceUnitsInGroups`
        // 0043d7cc) runs before its base's goals, players 1 up: its personnel's part
        // (`FUN_004716d1` → `FUN_00483114`, `crate::computer::personnel`), the civilization
        // manager's (its slot 1, 0046d6ad: the held town upgrade, `crate::computer::upgrades`,
        // the gatherer lists, `crate::computer::gatherers`, and the wall line's pieces), each new drop site offered to the player's
        // resource centers (`TryAttachDropSite` asks it to be that player's), the old one
        // having left them as it died, and the explorers (`FUN_0047b072`).
        for player in 1..self.player_count() {
            if self.computer_state.players[usize::from(player)].is_some() {
                self.replace_in_personnel(player, pairs);
                self.release_replaced(player, pairs);
                self.replace_gatherers(player, pairs);
                self.replace_wall_pieces(player, pairs);
                for &(_, new) in pairs {
                    let index = self.index_of(new);
                    if let Some(index) =
                        index.filter(|i| self.units[crate::map::index(*i)].owner == player)
                    {
                        self.offer_to_centers(index);
                    }
                }
                self.replace_explorers(player, pairs);
            }
        }
        self.replace_in_goals(pairs);
        self.keep_bodies(pairs);
        self.converted_leave_loads(pairs);
        self.replace_in_loads(pairs);
        self.replace_in_garrisons(pairs);
        self.replace_in_shots(pairs);
        for &(_, new) in pairs {
            self.settle_builders(new);
        }
        self.replace_in_selections(pairs);
        // Each player's slot 39 also lists the unfinished walls among the replacements; the
        // players' lists are their own, so pair by pair gives each list the players' order.
        for &(_, new) in pairs {
            self.list_replacement(new);
        }
        // Air traffic, and the log the lists outside the world follow (`crate::swap_log`).
        self.log_unit_swaps(pairs);
        for &(old, new) in pairs {
            self.swap_in_contagions(old, new);
        }
        self.swaps_done(pairs);
        self.replaced_blockers_stay(pairs);
        self.unit_swaps.clear();
        assert!(!pairs.is_empty(), "the pairs were applied");
    }

    /// The new units of `pairs` are what every list names from here on: no swap of theirs waits
    /// ([`Unit::swap_waits`]), and the targets the old ones had given up go with them
    /// ([`World::rebuilt_marks_go`]).
    fn swaps_done(&mut self, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "swaps to end");
        assert!(pairs.len() <= SWAPS_MAX, "a bounded list");
        for &(_, new) in pairs {
            if let Some(index) = self.index_of(new) {
                self.swap_done(index);
            }
        }
    }

    /// [`World::swaps_done`] for unit `index`.
    fn swap_done(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        if core::mem::take(&mut self.units[crate::map::index(index)].swap_waits) {
            self.rebuilt_marks_go(index);
        }
        assert!(!self.units[crate::map::index(index)].swap_waits, "none waits");
    }

    /// The builders whose goals now name `new` count themselves, so its remainder
    /// ([`crate::units::Unit::builders_kept`]) is what its count held past them: those whose
    /// goals ended while they still named the unit it replaced.
    pub(crate) fn settle_builders(&mut self, new: u32) {
        let Some(at) = self.index_of(new) else { return };
        let head = self.chain_head(at);
        let kept = self.units[crate::map::index(head)].builders_kept;
        // A gate's parts are each a pair: the head's own settles them all.
        if kept == 0 || head != at {
            return;
        }
        let goals = crate::rebuilt::kept_count(self.builders_with_goals(new));
        self.units[crate::map::index(head)].builders_kept = kept.saturating_sub(goals);
        assert!(goals >= 0, "a count");
        assert!(self.units[crate::map::index(head)].builders_kept <= kept, "less the goals");
    }

    /// `ReplaceUnitWithClass_0062f192`'s queue (`EEPhysics::QueueUnitSwap` 0054770c): unit
    /// `index`, just rebuilt for its own owner from `old` ([`World::rebuild_as_new`]),
    /// whose factory made a complex part (`complex`, the pair being the two complex parts), is
    /// queued with it. Outside a tick the unit keeps its id and nothing is queued.
    pub(crate) fn queue_replaced(&mut self, old: &Unit, index: u32, complex: bool) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = &self.units[crate::map::index(index)];
        let (new, owner) = (unit.id, unit.owner);
        assert!(new == old.id || self.added.ticking, "a new id only in play");
        if complex && new != old.id {
            let making = self.unit_in_production(index);
            self.queue_swap_from((owner, old.class), old.id, new);
            self.unit_swaps.was_making(old.id, making);
            self.unit_swaps.stood_as(old);
            self.old_still_listed(old, old.group);
        }
    }

    /// `old`, just replaced and in `group` as it was killed, stays on its tile's list until the
    /// tick's deletions ([`UnitSwaps::remaining`]).
    pub(crate) fn old_still_listed(&mut self, old: &Unit, group: u16) {
        let class = &self.rules.classes[usize::from(old.class)];
        let side = crate::contacts::footprint(class.unit_class, class.tile_size);
        let map_side = self.map.side();
        assert!(map_side <= 512, "tiles numbered in nine bits an axis");
        self.unit_swaps.listed_as(old, group, (side, map_side));
        assert!(self.unit_swaps.count > 0, "its pair queued");
    }

    /// The units replaced this tick that `tile`'s list still holds, each as it was but dead
    /// ([`World::unit_or_replaced`]), with the stamp it was listed under: killed, and on the
    /// list until the tick's deletions (`DeleteQueuedUnits` 0055f947), while the new unit is on
    /// none before its end. [`World::listed_on`] gives neither, so a reader of the list that
    /// asks no hit points reads these too.
    pub(crate) fn replaced_on(&self, (x, y): (u32, u32)) -> impl Iterator<Item = Unit> + '_ {
        assert!(x < 512 && y < 512, "a tile of the largest map");
        let count = usize::from(self.unit_swaps.count);
        assert!(count <= SWAPS_MAX, "a bounded list");
        (0..count).filter_map(move |at| {
            let (_, ((low_x, low_y), side)) = self.unit_swaps.places[at]?;
            if !(low_x..low_x + side).contains(&x) || !(low_y..low_y + side).contains(&y) {
                return None;
            }
            let old = self.unit_or_replaced(self.unit_swaps.pairs[at].0)?;
            Some(Unit { listed: self.unit_swaps.stamps[at], ..old })
        })
    }

    /// The unit a goal's pointer to `id` reads. A unit rebuilt this tick
    /// (`ReplaceUnitWithClass_0062f192`) is killed, not deleted, until the tick's end, when its
    /// pair repoints the goals: a goal evaluated in between still reads the old unit where it
    /// stood, valid (`+0x2b`), of its old class, with no hit points and no garrison (`Kill`
    /// 00616c31, 005eb0c4), and with no waypoint left though its speed stays (005e9770, from
    /// 005ed43f). The port rebuilds the unit in place under its new id, so the old one
    /// is read back from the pair, standing as it did then: its kill changes no animation, and
    /// a projectile meets its model at the frame it was on (0061f6a4).
    pub(crate) fn unit_or_replaced(&self, id: u32) -> Option<Unit> {
        if let Some(unit) = self.unit(id) {
            return Some(*unit);
        }
        let first = self.unit_swaps.pairs().iter().position(|(old, _)| *old == id)?;
        // Rebuilt again in the same tick, its new unit is an old one of a later pair.
        let mut now = id;
        for &(old, new) in &self.unit_swaps.pairs()[first..] {
            if now == old {
                now = new;
            }
        }
        let new = *self.unit(now)?;
        let (owner, class) = (self.unit_swaps.owners[first], self.unit_swaps.classes[first]);
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        assert_ne!(now, id, "another unit in its place");
        let pose = self.unit_swaps.poses[first].unwrap_or(Pose::of(&new));
        let Pose { animation, frame, held_tilt, scan_milliseconds, .. } = pose;
        let mut dead = Unit { hit_points: 0, garrison: 0, alive: false, scan_milliseconds, ..new };
        dead.pop_waypoints();
        Some(Unit { id, owner, class, animation, frame, held_tilt, ..dead })
    }

    /// The units replaced this tick that the region table and the influence grid still hold,
    /// each dead, with its anchor tile and how many tiles past it a building's footprint goes.
    /// The kill takes a unit out of neither: its player's slot 14 (00559db2) does, from the tick's
    /// deletions (`DeleteQueuedUnits` 0055f947), and the unit made in its place enters both only
    /// at the tick's end. So a ship upgraded as its player thinks still threatens the ground
    /// round it when the next player asks (004660b9; NeoEE's game 142, tick 20,449).
    pub(crate) fn replaced_still_filed(
        &self,
    ) -> impl Iterator<Item = (Unit, (i32, i32), i32)> + '_ {
        let count = usize::from(self.unit_swaps.count);
        assert!(count <= SWAPS_MAX, "a bounded list");
        (0..count).filter_map(|at| {
            let (_, ((x, y), _)) = self.unit_swaps.places[at]?;
            let object = self.unit_swaps.classes[at];
            let class = &self.rules.classes[usize::from(object)];
            if !crate::regions::enters(class, object) {
                return None;
            }
            let unit = self.unit_or_replaced(self.unit_swaps.pairs[at].0)?;
            let wide =
                if crate::units::is_building(class) { class.tile_size.clamp(1, 16) } else { 1 };
            let small = |value: u32| i32::try_from(value).expect("a tile");
            assert!(!unit.alive, "its kill came with its replacement");
            let unit = Unit { regioned: self.unit_swaps.region_stamps[at], ..unit };
            Some((unit, (small(x), small(y)), small(wide) - 1))
        })
    }

    /// The step of its animation that the dead unit `index` was rebuilt from this tick takes in
    /// its turn (0062462b, as [`World::gone_animation`]): from where it stood as it was killed,
    /// with a draw where a held idle ends, so a shot whose turn comes later meets it a step on
    /// (0061f6a4). Returns whether it was noted.
    pub(crate) fn old_pose_turn(&mut self, index: u32) -> bool {
        let new = self.units[crate::map::index(index)];
        assert!(new.rebuilt, "rebuilt this tick");
        let Some(at) = self.unit_swaps.first_of(new.id) else { return false };
        let Some(pose) = self.unit_swaps.poses[at] else { return false };
        let (owner, class) = (self.unit_swaps.owners[at], self.unit_swaps.classes[at]);
        let rules = &self.rules.classes[usize::from(class)];
        if crate::tick::only_produces(rules) || crate::tick::fish_update(rules, class) {
            return true;
        }
        // The old one stands in the new one's slot for the step alone, which reads and writes
        // nothing past its class and its animation.
        let Pose { animation, frame, held_tilt, animation_held, .. } = pose;
        let Pose { frame_milliseconds, speed, yaw_rate, scan_milliseconds, .. } = pose;
        let old = Unit { owner, class, animation, frame, held_tilt, animation_held, ..new };
        let old = Unit { scan_milliseconds, ..old };
        self.units[crate::map::index(index)] = Unit { frame_milliseconds, speed, yaw_rate, ..old };
        self.advance_animation(index, self.step_milliseconds());
        self.unit_swaps.poses[at] = Some(Pose::of(&self.units[crate::map::index(index)]));
        self.units[crate::map::index(index)] = new;
        assert_eq!(self.units[crate::map::index(index)].class, new.class, "the new one's again");
        true
    }

    /// The slot of the unit a goal's pointer to `id` reads, as [`World::unit_or_replaced`]: one
    /// made anew this tick stands in its old one's slot, at its place.
    pub(crate) fn named_slot(&self, id: u32) -> Option<u32> {
        let found = self
            .index_of(id)
            .or_else(|| self.unit_swaps.replaced(id).and_then(|(_, now)| self.index_of(now)));
        assert!(found.is_none_or(|index| index < self.unit_count), "a unit of the table");
        assert!(found.is_none() || self.unit_or_replaced(id).is_some(), "the unit read there");
        found
    }

    /// Runs `work` with the unit a goal's pointer to `id` reads standing in its slot: for one
    /// replaced this tick the old one, dead where it stood ([`World::unit_or_replaced`]), and
    /// the new one is put back after. Meanwhile the old id finds the slot and the new one finds
    /// nothing, as in the original no list holds the new unit yet. `work` may write other units,
    /// never this one.
    pub(crate) fn with_old_in_place<R>(&mut self, id: u32, work: impl FnOnce(&mut Self) -> R) -> R {
        if self.index_of(id).is_some() {
            return work(self);
        }
        let Some((slot, old)) = self.named_slot(id).zip(self.unit_or_replaced(id)) else {
            return work(self);
        };
        let at = crate::map::index(slot);
        let new = self.units[at];
        assert_ne!(new.id, id, "another unit in its place");
        self.reid(slot, id);
        self.units[at] = Unit { id_next: self.units[at].id_next, ..old };
        let answer = work(self);
        assert!(self.units[at].id == id && !self.units[at].alive, "the old one, untouched");
        self.units[at] = Unit { id, id_next: self.units[at].id_next, ..new };
        self.reid(slot, new.id);
        answer
    }

    /// `EEPlayer::ReplaceUnitsInGroups` (00558fa5) for players 1 up, the selection's part: for
    /// each pair in order, a selection holding the old unit lets it go (slot 10), and takes the
    /// new one (slot 1, appended, the sort flag set) when both are its player's, as the old one
    /// was to be in it (the original compares the two units' owners, `+0x18`). The player's
    /// selection bit follows the vector.
    pub(crate) fn replace_in_selections(&mut self, pairs: &[(u32, u32)]) {
        for player in 1..PLAYER_COUNT_MAX {
            let owner = u8::try_from(player).expect("a slot");
            for &(old, new) in pairs {
                if old == 0 || new == 0 || !self.moves.selected.of(player).contains(&old) {
                    continue;
                }
                self.selection_remove(owner, old);
                if let Some(index) = self.index_of(old) {
                    self.units[crate::map::index(index)].selected &= !(1u32 << player);
                }
                let Some(index) = self.index_of(new) else { continue };
                if self.units[crate::map::index(index)].owner != owner {
                    continue;
                }
                self.selection_add(owner, new);
                if self.moves.selected.of(player).contains(&new) {
                    self.units[crate::map::index(index)].selected |= 1u32 << player;
                }
                assert!(!self.moves.selected.of(player).contains(&old), "the old unit gone");
            }
        }
        assert!(!pairs.is_empty(), "called with swaps");
    }

    /// `EEPlayer::ReplaceUnitsInGroups` (00558fa5) for players 1 up, the goals' part
    /// (`FUN_005ee5b3`): each goal of each unit still on its player's list, head first, asked
    /// for each pair in order.
    fn replace_in_goals(&mut self, pairs: &[(u32, u32)]) {
        let mut repointed = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            if unit.owner == 0 || unit.deleted {
                continue;
            }
            self.replace_in_builds(index, pairs);
            if let Some(goal) = self.replaced_order(index, unit.goal, pairs) {
                let before = unit.goal;
                let unit = &mut self.units[crate::map::index(index)];
                unit.chain.rerouted(&before.target, &goal.target);
                unit.goal = goal;
                self.short_path_follows(index, &before.target, &goal.target);
                repointed += 1;
            }
            // The order a walk's auto waypoints lead to is a goal of the same queue, behind them.
            if let Some(order) = self.replaced_order(index, unit.chain.order, pairs) {
                let chain = &mut self.units[crate::map::index(index)].chain;
                chain.rerouted(&unit.chain.order.target, &order.target);
                chain.order = order;
                self.short_path_follows(index, &unit.chain.order.target, &order.target);
                repointed += 1;
            }
            for at in 0..unit.queued.len() {
                let waiting = self.goals_queued(&self.units[crate::map::index(index)]);
                let before = waiting[crate::map::index(at)];
                if let Some(goal) = self.replaced_order(index, before, pairs) {
                    let chain = &mut self.units[crate::map::index(index)].chain;
                    chain.rerouted(&before.target, &goal.target);
                    self.goal_queued_set(index, at, goal);
                    self.short_path_follows(index, &before.target, &goal.target);
                    repointed += 1;
                }
            }
            // A goal's sidesteps (`EEUGAttackUnit+0x3c`) are its own, and 0060b931 writes its
            // target alone: the port's count, kept by target, goes on to the new one.
            let (mut target, count) = unit.sidesteps;
            for &(old, new) in pairs {
                if count > 0 && target == old {
                    target = new;
                }
            }
            self.units[crate::map::index(index)].sidesteps = (target, count);
            // The queues behind the first come after it: what a load goal there did to the
            // rally is done.
            self.replace_in_rally(index, pairs);
            self.replace_in_commands(index, pairs);
        }
        // A head and a walk's order a unit, and the goals behind them.
        let goals = self.unit_count.saturating_mul(2) + self.goals_held();
        assert!(repointed <= goals, "each goal once at most");
        assert!(!pairs.is_empty(), "called with swaps");
    }

    /// [`World::replaced_goal`] for `goal`, one of unit `index`'s own queue. A load-garrison goal
    /// whose container a pair names asks the unit's rally first (006146f2, 0061470e to
    /// 0061474f): when a garrison heads it, the *rally* advances and the goal goes on naming the
    /// old container, whoever owns the new one. ORIGINAL BUG (kept): the queue advanced is
    /// always the rally, whichever queue the goal is in.
    fn replaced_order(&mut self, index: u32, goal: Goal, pairs: &[(u32, u32)]) -> Option<Goal> {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.owner != 0, "the world's player is not asked");
        if !matches!(goal.target, Target::Garrison { .. }) {
            return self.replaced_goal((unit.id, unit.owner), goal, pairs);
        }
        let mut now = goal;
        for &(old, new) in pairs {
            let Target::Garrison { other, .. } = now.target else { unreachable!("a garrison's") };
            if other.unwrap_or(unit.id) != old || new == unit.id {
                continue;
            }
            let rally = self.units[crate::map::index(index)].rally.first();
            if matches!(rally, Some(Rally::Garrison { .. })) {
                self.advance_rally(index);
            } else if let Some(next) = self.replaced_goal((unit.id, unit.owner), now, &[(old, new)])
            {
                now = next;
            }
        }
        assert!(matches!(now.target, Target::Garrison { .. }), "a garrison's still");
        assert_eq!(now.player, goal.player, "the same order");
        (now != goal).then_some(now)
    }

    /// [`World::replace_in_goals`] for unit `index`'s rally goals (goal queue 1): `FUN_005ee5b3`
    /// walks every queue of the unit (`+0x94`, 0x28 bytes each), not the first alone. A goal is
    /// asked for each pair until the queue no longer holds it in its place.
    fn replace_in_rally(&mut self, index: u32, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "called with swaps");
        let holder = self.units[crate::map::index(index)];
        for at in 0..holder.rally.goals().len() {
            for &pair in pairs {
                let unit = self.units[crate::map::index(index)];
                let Some(&goal) = unit.rally.goals().get(at) else { return };
                match self.replaced_rally(&unit, goal, pair) {
                    Swapped::Kept => {}
                    Swapped::To(goal) => self.unit_mut(index).rally.set(at, goal),
                    Swapped::Advanced => {
                        self.advance_rally(index);
                        break;
                    }
                }
            }
        }
        let after = self.units[crate::map::index(index)].rally.goals().len();
        assert!(after <= holder.rally.goals().len(), "goals only leave");
    }

    /// What rally goal `goal` of `holder` does with the pair (goal slot 27): an attack follows
    /// the new unit whoever owns it (0060b931), a build one of its player's or of a player at
    /// peace with it and else has no site (0060d759). A garrison (006146f2) whose container was
    /// replaced has the queue advance when a garrison heads it (0061472f to 0061474f), and
    /// follows a new container of the same owner when none does; so a building's rally into a
    /// garrison ends when the garrison is rebuilt, and its rally into itself does not. A gather's resource stays (006117d2).
    fn replaced_rally(&self, holder: &Unit, goal: Rally, (old, new): (u32, u32)) -> Swapped {
        assert_ne!(old, new, "a replacement is another unit");
        assert!(holder.owner != 0, "the world's player is not asked");
        let new_owner = self.unit(new).map(|unit| unit.owner);
        match goal {
            Rally::Attack { target, tile, loaded } if target == old => {
                Swapped::To(Rally::Attack { target: new, tile, loaded })
            }
            Rally::Build { site, repair, at } if site == old => {
                let lost = new_owner
                    .is_none_or(|other| other != holder.owner && self.at_war(holder.owner, other));
                let site = if lost { crate::behavior::NO_SITE } else { new };
                Swapped::To(Rally::Build { site, repair, at })
            }
            Rally::Garrison { container, at, count, .. }
                if container == old && holder.id != new =>
            {
                if matches!(holder.rally.first(), Some(Rally::Garrison { .. })) {
                    return Swapped::Advanced;
                }
                let was = self.unit_swaps.owner_of(old);
                let was = was.or_else(|| self.unit(old).map(|unit| unit.owner));
                let building = self.unit(new).filter(|unit| was == Some(unit.owner));
                Swapped::To(match building {
                    Some(building) => {
                        let count = self.count_remade(building, count);
                        Rally::Garrison { container: new, at, lost: 0, count }
                    }
                    None => self.fallen_rally((old, at, count), new),
                })
            }
            Rally::Garrison { container, at, count, .. } if container == old => {
                Swapped::To(self.fallen_rally((old, at, count), new))
            }
            _ => Swapped::Kept,
        }
    }

    /// The own count of a load-garrison goal that had `count`, made again for `building`
    /// (`SetUpAcceptance_00614203` from 006143ea): the room when the building takes citizens, else
    /// what it was. A goal with none kept asks the building itself, now as before.
    fn count_remade(&self, building: &Unit, count: Option<u32>) -> Option<u32> {
        let remade = match self.garrison_target(building) {
            Target::Garrison { count: room, accepting: true, .. } => count.map(|_| room),
            _ => count,
        };
        assert_eq!(remade.is_some(), count.is_some(), "one is kept or none");
        remade
    }

    /// The rally into `old`, replaced by `new`, whose goal goes on naming the old unit: its own
    /// building's, rebuilt from it (006146f2 asks the holder), or one behind a walk whose new
    /// container is another player's. Its object stays as it was killed, so the goal keeps its
    /// point, the old unit's corner (006140af), where `new` stands now, and its count.
    pub(crate) fn fallen_rally(
        &self,
        (old, at, count): (u32, Option<(u32, u32)>, Option<u32>),
        new: u32,
    ) -> Rally {
        assert_ne!(old, new, "a replacement is another unit");
        let corner = |on: &Unit| {
            let (x, y) = crate::physics::waypoint(self.anchor_tile(on));
            (f32::from(x).to_bits(), f32::from(y).to_bits())
        };
        let now = self.unit(new);
        let at = at.or_else(|| now.map(corner));
        // The new one is of the old one's size and stands in its place: a building keeps its
        // class with a new owner, and its size through its garrison's tiers.
        let side = |on: &Unit| self.class_of(on).tile_size.clamp(1, 16);
        let lost = now.map_or(0, |on| u8::try_from(side(on)).expect("clamped to 16"));
        let lost = if at.is_some() { lost } else { 0 };
        let rally = Rally::Garrison { container: old, at, lost, count };
        assert_eq!(rally.unit(), Some(old), "the old one's still");
        rally
    }

    /// `EEComplexUnit::AdvanceGoalQueue` (005eae25) on unit `index`'s queue 1: its first goal
    /// goes, and with it each after it that the unit cannot take itself. The goal it stops at is
    /// activated (slot 0x54), though it is a new unit's to follow and not the building's own:
    /// the building enters the goal's first action. A building that garrisons (Land Garrison)
    /// has PrepareToMove in its script, which leads a garrison order it was filling for back to
    /// its wait and else keeps it there; an Airport's leads to Idle. In any other building's
    /// script the action has no entry, and `SetAction` (005efcf0) leaves it with none, which
    /// does nothing; the port keeps the action's id, whose missing entry does nothing either.
    /// A ruin raised as its next tier whose rally goes on to a walk or an attack enters that
    /// goal's action too, since `SetAction` asks a building nothing; here it does not **[port]**.
    fn advance_rally(&mut self, index: u32) {
        let count = self.units[crate::map::index(index)].rally.goals().len();
        assert!(count > 0, "a goal heads the queue");
        for _ in 0..count {
            let _ = self.unit_mut(index).rally.pop_first();
            let unit = self.units[crate::map::index(index)];
            if unit.rally.first().is_none_or(|next| self.takes_rally(&unit, next)) {
                break;
            }
        }
        let left = self.units[crate::map::index(index)];
        assert!(left.rally.goals().len() < count, "the first at least");
        let headed = left.rally.first();
        assert!(
            headed.is_none_or(|next| self.takes_rally(&left, next)),
            "one it can take heads it"
        );
        let start = headed.and_then(|next| self.rally_activation(&left, next));
        if let Some(start) = start.filter(|_| left.alive && left.action != 0) {
            self.enter(index, start);
        }
    }

    /// The action rally goal `rally`, now at the head of `holder`'s queue 1, sets as it is
    /// activated: a walk Idle on its very point, else PrepareToMove (0061529e; a click's goal has
    /// no facing and does not fight on its way), an attack InitialAttackState (00628690 with
    /// 0060b498), a garrison PrepareToMove for a holder with hit points (0061459e). A gather and
    /// a build are a citizen's, which has no rally.
    fn rally_activation(&self, holder: &Unit, rally: Rally) -> Option<u16> {
        use crate::behavior::action;
        const AIRPLANE: i32 = 3;
        let start = match rally {
            Rally::Place { tile, point } => {
                let flies = self.class_of(holder).unit_class == AIRPLANE;
                let there = !flies && point.plane(tile) == (holder.x, holder.y);
                Some(if there { action::IDLE } else { action::PREPARE_TO_MOVE })
            }
            Rally::Attack { .. } => Some(action::INITIAL_ATTACK_STATE),
            Rally::Garrison { .. } => (holder.hit_points > 0).then_some(action::PREPARE_TO_MOVE),
            Rally::Gather { .. } | Rally::Build { .. } => None,
        };
        assert!(self.takes_rally(holder, rally), "a goal it can take");
        assert!(start != Some(0), "a real action");
        start
    }

    /// [`World::replace_in_goals`] for what unit `index`'s queues 1 to 3 hold besides a rally:
    /// an airport's or a carrier's commands, an airplane's queue 1 (`crate::queue_one`), and
    /// the goals behind either (`crate::queue_tails`).
    fn replace_in_commands(&mut self, index: u32, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "called with swaps");
        let unit = self.units[crate::map::index(index)];
        assert!(unit.owner != 0, "the world's player is not asked");
        if let Some(goal) = self.replaced_goal((unit.id, unit.owner), unit.queue_one, pairs) {
            self.unit_mut(index).queue_one = goal;
        }
        for (kind, sortie) in unit.sorties.iter().enumerate() {
            if let Some(goal) = self.replaced_goal((unit.id, unit.owner), *sortie, pairs) {
                self.unit_mut(index).sorties[kind] = goal;
            }
        }
        for at in 0..self.queue_tails.entries().len() {
            let tail = self.queue_tails.entries()[at];
            if tail.unit != unit.id {
                continue;
            }
            if let Some(goal) = self.replaced_goal((unit.id, unit.owner), tail.goal, pairs) {
                self.queue_tails.set_goal(at, goal);
            }
        }
        let after = self.units[crate::map::index(index)];
        assert_eq!(after.queue_one.is_some(), unit.queue_one.is_some(), "no goal leaves");
        for (sortie, before) in after.sorties.iter().zip(&unit.sorties) {
            assert_eq!(sortie.is_some(), before.is_some(), "no command leaves");
        }
    }

    /// Whether unit `id` was replaced this tick by another player's.
    pub(crate) fn converted_now(&self, id: u32) -> bool {
        let Some(owner) = self.unit_swaps.owner_of(id) else { return false };
        let (_, new) = self.unit_swaps.replaced(id).expect("a queued pair");
        assert_ne!(new, id, "another unit");
        self.unit(new).is_some_and(|unit| unit.owner != owner)
    }

    /// A passenger that passed to another player leaves every set that waited for it, and its new
    /// self joins none (`EEUGLoadContainer::ReplaceUnit` 00613d0b takes the old unit out, and puts
    /// the new one in only when their owners are one). Until then it is waited for: its kill
    /// takes it out of the set only of a container its goals name (slot 19, 00613992). Its new
    /// self stands in its slot when it was given away or aboard a converted ship
    /// ([`World::give_to`]), and in another when a priest converted it ([`World::convert`]).
    fn converted_leave_loads(&mut self, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "called with swaps");
        for &(old, _) in pairs {
            if !self.converted_now(old) {
                continue;
            }
            let new = self.unit_swaps.replaced(old).map(|(_, new)| new);
            let slot = self.index_of(old).or_else(|| new.and_then(|new| self.index_of(new)));
            let Some(index) = slot else { continue };
            let unit = self.unit_mut(index);
            unit.garrison_into = None;
            unit.awaited_by = crate::load_sets::Awaiting::default();
            assert!(unit.id == old || new == Some(unit.id), "the old unit or its new self");
        }
    }

    /// The sets of the transports' load goals (`EEUGLoadContainer::ReplaceUnit` 00613d0b), once
    /// the goals name the new units. A transport made anew holds a copy of the old one's goal
    /// with its set, so whoever the old one waited for is waited for by the new one: a passenger
    /// on its way, whose clone names the new one now, and one sent elsewhere. A transport given
    /// to another player is not the one its passengers' clones name. (The other half, a passenger
    /// made anew, is `World::rebuilt_leaves_loads`.)
    fn replace_in_loads(&mut self, pairs: &[(u32, u32)]) {
        use crate::transport::Ferry;
        assert!(!pairs.is_empty(), "called with swaps");
        for &(old, new) in pairs {
            let owner = self.unit(new).map(|unit| unit.owner);
            if owner.is_none() || owner != self.unit_swaps.owner_of(old) || !self.holds_load(new) {
                continue;
            }
            for index in 0..self.unit_count {
                let unit = self.units[crate::map::index(index)];
                let bound = unit.ferry == (Ferry::Boarding { transport: old });
                if !bound && !unit.awaited_by.holds(old) {
                    continue;
                }
                let order = unit.order_goal().target;
                let named = matches!(order, Target::Board { container, .. } if container == new);
                // One no script drives has no clone: it is bound by its `ferry` alone **[port]**.
                let goes = bound && (named || !self.has_passenger_actions(&unit));
                let unit = &mut self.units[crate::map::index(index)];
                unit.awaited_by.remove(old);
                if goes {
                    unit.ferry = Ferry::Boarding { transport: new };
                } else {
                    if bound {
                        unit.ferry = Ferry::None;
                    }
                    unit.awaited_by.add(new);
                }
                assert!(World::member(unit, new, false), "waited for by the new one");
                assert!(!World::member(unit, old, false), "and not by the old");
            }
        }
    }

    /// [`World::replace_in_loads`] for the garrisons' goals: a building made anew by its own
    /// upgrade holds a copy of the goal with its set (00613181) until its next update, so a
    /// citizen sent in after the rest were let go is bound for the new building, not the old. The
    /// set is copied whole, with those given another goal since (`Unit::awaited_by`): the new
    /// building waits for them too.
    fn replace_in_garrisons(&mut self, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "called with swaps");
        for &(old, new) in pairs {
            let Some(building) = self.unit(new).copied() else { continue };
            if self.unit_swaps.owner_of(old) != Some(building.owner) {
                continue;
            }
            let holds = matches!(building.order_goal().target, Target::Garrison { .. });
            for index in 0..self.unit_count {
                let unit = self.unit_mut(index);
                if unit.garrison_into == Some(old) {
                    unit.garrison_into = holds.then_some(new);
                }
                if holds && unit.awaited_by.holds(old) {
                    unit.awaited_by.remove(old);
                    if unit.garrison_into != Some(new) {
                        unit.awaited_by.add(new);
                    }
                }
                assert_ne!(unit.garrison_into, Some(unit.id), "never bound for itself");
            }
        }
    }

    /// [`World::replace_in_goals`] for the projectiles in flight, which are on their players'
    /// lists as any unit is: an attack goal on a replaced unit takes the new one, whoever owns
    /// it, and keeps the tile it recorded (0060b931 does not go through `SetTarget_0060b544`).
    /// So a shell on its way to a unit a priest converts still strikes it.
    fn replace_in_shots(&mut self, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "called with swaps");
        let count = self.shot_count;
        for shot in &mut self.shots[..count] {
            // The world's player is not asked, as for its units.
            if shot.source.owner == 0 || shot.target == crate::shots::GROUND {
                continue;
            }
            for &(old, new) in pairs {
                if shot.target == old {
                    shot.target = new;
                }
            }
            assert_ne!(shot.target, crate::shots::GROUND, "a unit's replacement is a unit");
        }
    }

    /// `goal`, a goal of unit `holder` of player `owner`, with each pair in order put to its
    /// `ReplaceUnit` (goal slot 27), when that changes it. The cast (0060ec0a), attack
    /// (0060b931) and heal (00612f97) goals take the new unit whoever owns it, the heal goal
    /// starting its second again. The gather goal (006117d2) compares the two storages' owners:
    /// the old one was the gatherer's player's. The build goal (0060d759) is left no site
    /// (`NO_SITE`) when its player is at war with the new owner. A passenger's clone of a
    /// transport's load (00613d0b) takes a new container of the old one's owner. A citizen's
    /// clone of a garrison's (006146f2) does too, and meets it at its own tile, with the count of
    /// the new one's room when that takes citizens and the count it had when it does not
    /// (`SetUpAcceptance_00614203`). So does a building's own goal, but for the goal the new
    /// building holds itself, which goes on naming the old one (0061475c).
    fn replaced_goal(
        &self,
        (holder, owner): (u32, u8),
        goal: Goal,
        pairs: &[(u32, u32)],
    ) -> Option<Goal> {
        assert!(!pairs.is_empty(), "called with swaps");
        let follow = |from: u32| {
            let mut now = from;
            for &(old, new) in pairs {
                if now == old {
                    now = new;
                }
            }
            (now != from).then_some(now)
        };
        let new_owner = |id: u32| self.unit(id).map(|unit| unit.owner);
        let target = match goal.target {
            Target::Cast { target, x, y, power } => {
                Target::Cast { target: follow(target)?, x, y, power }
            }
            Target::Unit { id, tile } => Target::Unit { id: follow(id)?, tile },
            Target::Heal { id, place, .. } => Target::Heal { id: follow(id)?, elapsed: 0, place },
            Target::Gather { resource, storage, mode } => {
                let now = follow(storage?)?;
                let kept = new_owner(now) == Some(owner);
                Target::Gather { resource, storage: kept.then_some(now), mode }
            }
            Target::Board { container, x, y, garrison: false, own } => {
                let now = follow(container)?;
                if self.unit_swaps.owner_of(container) != new_owner(now) {
                    return None;
                }
                Target::Board { container: now, x, y, garrison: false, own }
            }
            Target::Board { container, garrison: true, own, .. } => {
                let now = follow(container)?;
                let building = self.unit(now)?;
                if self.unit_swaps.owner_of(container) != Some(building.owner) {
                    return None;
                }
                // `Reset_006143ea` works the meeting tile out again (006141b6): the building's.
                let (x, y) = self.kept_tile(building);
                let tile = |at: u32| u16::try_from(at).expect("a tile of the map");
                let count = self.count_remade(building, own.count);
                let own = crate::behavior::OwnSet { count, ..own };
                Target::Board { container: now, x: tile(x), y: tile(y), garrison: true, own }
            }
            Target::Garrison { count, other, .. } => {
                let (was, mut now) = (other.unwrap_or(holder), other.unwrap_or(holder));
                for &(old, new) in pairs {
                    let same = self.unit_swaps.owner_of(old) == new_owner(new);
                    if now == old && new != holder && same {
                        now = new;
                    }
                }
                let building = self.unit(now).filter(|_| now != was)?;
                let Target::Garrison { count: room, upgrade, accepting, .. } =
                    self.garrison_target(building)
                else {
                    unreachable!("a garrison's goal")
                };
                let count = if accepting { room } else { count };
                Target::Garrison { count, upgrade, accepting, other: Some(now) }
            }
            Target::Build { site, repair, work, class } => {
                let now = follow(site)?;
                let lost = new_owner(now).is_none_or(|other| self.at_war(owner, other));
                let now = if lost { crate::behavior::NO_SITE } else { now };
                Target::Build { site: now, repair, work, class }
            }
            _ => return None,
        };
        assert!(goal.is_some(), "a goal with a target");
        Some(Goal { target, ..goal })
    }

    /// The build queue's part of `FUN_005ee5b3`: every site still in the world is popped
    /// (`PopBuildQueue_005ede39`; the old units are, until the deletion lists after this) and
    /// the queue filled again in the same order: for each site, for each pair in order, the new
    /// unit where the site is the pair's old one, else the site itself, each appended unless
    /// queued already (`AppendToBuildQueue_005e8b19`). So with one pair the new unit takes the
    /// old one's place; with more, the old one also stays, put back by the pairs it is not in,
    /// and the next pop passes over it.
    fn replace_in_builds(&mut self, index: u32, pairs: &[(u32, u32)]) {
        let unit = self.units[crate::map::index(index)];
        let own = usize::from(unit.build_count);
        if own == 0 {
            return;
        }
        // The spill holds entries of the unit only behind a full eight.
        let spilled = (own == unit.builds.len()).then_some(self.build_spill);
        self.clear_builds(index);
        let waiting = spilled.iter().flat_map(|spill| spill.listed(unit.id));
        for site in unit.builds[..own].iter().copied().chain(waiting) {
            if self.unit(site).is_none_or(|u| u.deleted)
                && pairs.iter().all(|(old, _)| *old != site)
            {
                continue;
            }
            for &(old, new) in pairs {
                self.append_site(index, if site == old { new } else { site });
            }
        }
        assert!(!pairs.is_empty(), "called with swaps");
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "the same citizen");
    }

    /// `EEContagionManager::SwapUnit` (004af7da): each contagion, in the calamities' order,
    /// lets `old` go and takes `new` when it held `old` (`EEContagionHelper::SwapUnit`
    /// 004af19e).
    fn swap_in_contagions(&mut self, old: u32, new: u32) {
        let joins = self.unit(new).is_some_and(|u| u.alive && u.hit_points > 0);
        for at in 0..self.calamity_count {
            let kind = self.calamity_class(self.calamities[at].class).map_or(0, |c| c.kind);
            if !keeps_contagion(kind) {
                continue;
            }
            let calamity = &mut self.calamities[at];
            if !calamity.remove_infected(old) {
                continue;
            }
            if joins && !calamity.afflicted().contains(&new) {
                // The old one's place is free by now.
                let count = usize::from(calamity.infected_count);
                let most = crate::calamity::INFECTED_MAX;
                calamity.infected[crate::room::place("calamity's units", count, most)] = new;
                calamity.infected_count += 1;
                self.mark_afflicted(new, kind);
            }
            self.unmark_afflicted(old, kind);
            assert!(!self.calamities[at].afflicted().contains(&old), "the old unit let go");
        }
        assert!(self.calamity_count <= crate::calamity::CALAMITIES_MAX, "a bounded list");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec;

    use crate::behavior::{Goal, Target};
    use crate::calamity::Calamity;

    /// `RemoveUnit` takes the unit out and keeps the order of the rest; a unit not listed
    /// changes nothing.
    #[test]
    fn a_removed_unit_leaves_the_rest_in_order() {
        let mut calamity = Calamity::default();
        calamity.infected[..4].copy_from_slice(&[7, 8, 9, 10]);
        calamity.infected_count = 4;
        assert!(calamity.remove_infected(8));
        assert_eq!(calamity.afflicted(), &[7, 9, 10]);
        assert!(!calamity.remove_infected(8), "gone already");
        assert!(calamity.remove_infected(10));
        assert_eq!(calamity.afflicted(), &[7, 9], "the last taken");
    }

    /// A unit converted after the calamities' tick: until the tick's end the plague lists the
    /// old unit and the prophet's cast goal names it; then both name the new unit, appended
    /// after the units the plague already held, and the swap list is empty. A Shield Battery,
    /// which keeps no contagion, keeps the old unit.
    #[test]
    fn a_conversion_moves_the_plague_and_the_cast_goal() {
        let mut fixture = crate::world::tests::Fixture::new();
        let plague = crate::calamity::Class {
            kind: crate::calamity::KIND_PLAGUE,
            duration_milliseconds: 300_000,
            ..crate::calamity::Class::default()
        };
        let battery = crate::calamity::Class { kind: crate::calamity::KIND_MORALE, ..plague };
        fixture.calamities = vec![plague, battery];
        fixture.players = 3;
        let mut world = fixture.world(2);
        let prophet = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let other = world.spawn(2, 2, 7.5, 5.5, None).unwrap();
        let sick = world.spawn(2, 2, 5.5, 5.5, Some(20)).unwrap();
        for class in [0, 1] {
            let mut calamity =
                Calamity { class, caster: prophet, player: 1, ..Calamity::default() };
            calamity.infected[..2].copy_from_slice(&[sick, other]);
            calamity.infected_count = 2;
            world.append_calamity(calamity);
        }
        let index = world.index_of(prophet).unwrap();
        let goal = Target::Cast { target: sick, x: 5, y: 5, power: 0 };
        world.units[crate::map::index(index)].goal =
            Goal { target: goal, player: true, attempts: 0 };
        let new = world.convert(world.index_of(sick).unwrap(), 1).expect("room for it");
        assert_eq!(world.unit_swaps.pairs(), &[(sick, new)], "queued");
        assert_eq!(world.calamities()[0].afflicted(), &[sick, other], "until the tick's end");
        world.apply_unit_swaps();
        assert_eq!(world.calamities()[0].afflicted(), &[other, new], "the new unit last");
        assert_eq!(world.calamities()[1].afflicted(), &[sick, other], "no contagion, no swap");
        let goal = world.unit(prophet).unwrap().goal.target;
        assert_eq!(goal, Target::Cast { target: new, x: 5, y: 5, power: 0 }, "repointed");
        assert!(world.unit_swaps.pairs().is_empty(), "emptied");
    }

    /// A plague that afflicts as many units as the port lists still takes a converted one's new
    /// unit, last, in the place the old one leaves.
    #[test]
    fn a_full_plague_takes_the_new_unit() {
        let mut fixture = crate::world::tests::Fixture::new();
        let kind = crate::calamity::KIND_PLAGUE;
        fixture.calamities = vec![crate::calamity::Class { kind, ..Default::default() }];
        fixture.players = 3;
        let mut world = fixture.world(2);
        let [sick, new] = [5.5, 7.5].map(|x| world.spawn(2, 2, x, 5.5, None).unwrap());
        let mut calamity = Calamity { player: 1, ..Calamity::default() };
        for (at, slot) in calamity.infected.iter_mut().enumerate() {
            *slot = 1_000_000 + u32::try_from(at).unwrap();
        }
        calamity.infected[0] = sick;
        calamity.infected_count = u16::try_from(calamity.infected.len()).unwrap();
        world.append_calamity(calamity);
        world.swap_in_contagions(sick, new);
        let held = world.calamities()[0].afflicted();
        assert_eq!(held.len(), crate::calamity::INFECTED_MAX, "as many as before");
        assert_eq!((held[0], held.last()), (1_000_001, Some(&new)), "the new unit last");
    }

    /// A unit given away in a tick is still asked for by its old id until the tick's end: it is
    /// dead, and its model stands at the frame it was on, though the new unit began its animation
    /// again. A second gift in the same tick leaves the first one's frame alone.
    #[test]
    fn a_replaced_unit_keeps_the_frame_it_was_on() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(2);
        let old = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(old).unwrap();
        world.unit_mut(index).frame = 7;
        world.unit_mut(index).held_tilt = Some((0.25, 0.5));
        world.added.ticking = true;
        world.set_owner(index, 2);
        let second = world.units()[crate::map::index(index)].id;
        assert_ne!(second, old, "a new unit");
        assert_eq!(world.unit(second).unwrap().frame, 0, "which starts its animation again");
        world.unit_mut(index).frame = 2;
        world.set_owner(index, 3);
        for (id, frame, owner) in [(old, 7, 1), (second, 2, 2)] {
            let dead = world.unit_or_replaced(id).unwrap();
            assert_eq!((dead.alive, dead.hit_points, dead.owner), (false, 0, owner), "dead");
            assert_eq!(dead.frame, frame, "at the frame it was on");
        }
        let tilt = world.unit_or_replaced(old).unwrap().held_tilt;
        assert_eq!(tilt, Some((0.25, 0.5)), "and as it leaned");
    }

    /// The dead unit a new one was rebuilt from steps its animation in the turn it still takes,
    /// so a shot after that turn meets it a frame on, and one before it at the frame it was
    /// killed on: given away and upgraded alike. Given away twice, only the first, the one on
    /// the active list, steps; and the new unit's own animation is left alone.
    #[test]
    fn a_replaced_unit_steps_once_more_in_its_turn() {
        use crate::animation::{ATTACK, Animation};
        let swing = Animation {
            start: 3,
            end: 30,
            frame_milliseconds: 100,
            looping: true,
            ..Animation::default()
        };
        for upgraded in [true, false] {
            for (carried, stepped) in [(50, 8), (49, 7)] {
                let mut fixture = crate::world::tests::Fixture::new();
                fixture.players = 4;
                for class in [1, 2] {
                    fixture.classes[class].animations[usize::from(ATTACK)] = swing;
                }
                let mut world = fixture.world(2);
                let old = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
                world.step();
                let index = world.index_of(old).unwrap();
                let unit = world.unit_mut(index);
                (unit.animation, unit.animation_held) = (ATTACK, false);
                (unit.frame, unit.frame_milliseconds) = (7, carried);
                assert_eq!(world.step_milliseconds(), 50, "a tick at the defaults");
                world.added.ticking = true;
                if upgraded {
                    world.convert_units(1, 1, 2);
                } else {
                    world.set_owner(index, 2);
                    let second = world.units()[crate::map::index(index)].id;
                    world.set_owner(index, 3);
                    assert_eq!(world.unit_or_replaced(second).unwrap().frame, 3, "begun again");
                }
                let made = world.units()[crate::map::index(index)];
                assert!(made.rebuilt && made.id != old, "a new unit");
                let frame =
                    |world: &crate::world::World<'_>| world.unit_or_replaced(old).unwrap().frame;
                assert_eq!(frame(&world), 7, "before its turn");
                let before = world.random_state();
                world.unit_turn(index, 1);
                assert_eq!(frame(&world), stepped, "after it, {carried} ms carried");
                assert_eq!(world.random_state(), before, "no draw but an idle's");
                let after = world.units()[crate::map::index(index)];
                assert_eq!((after.id, after.class, after.owner), (made.id, made.class, made.owner));
                assert_eq!((after.frame, after.frame_milliseconds), (3, 0), "the new one's own");
            }
        }
    }

    /// An attack that waits behind an auto waypoint (a wall piece's attacker on a long walk, the
    /// piece rebuilt as a gate's meanwhile) takes the new unit as one at the head does, and the
    /// walk still leads to it; an attack with waypoints waiting behind it keeps them.
    #[test]
    fn a_walks_order_follows_the_unit_that_replaced_its_target() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let walker = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let old = world.spawn(2, 2, 7.5, 7.5, None).unwrap();
        let new = world.spawn(2, 2, 8.5, 7.5, None).unwrap();
        let attack = |id| Target::Unit { id, tile: (7, 7) };
        let index = world.index_of(walker).unwrap();
        let unit = world.unit_mut(index);
        unit.goal = Goal { target: attack(old), player: true, attempts: 0 };
        crate::routes::put_behind_waypoint(unit, (6, 6));
        world.queue_unit_swap(old, new);
        world.apply_unit_swaps();
        let unit = *world.unit(walker).unwrap();
        assert_eq!(unit.chain.head(&unit.goal), Some((6, 6)), "still on its walk");
        assert_eq!(unit.chain.order.target, attack(new), "to the new unit");
        assert!(unit.chain.routed(&attack(new)), "and routed to it");
        let unit = world.unit_mut(index);
        unit.goal = unit.chain.order;
        (unit.chain.behind, unit.chain.order) = (true, Goal::default());
        world.queue_unit_swap(new, old);
        world.apply_unit_swaps();
        let unit = world.unit(walker).unwrap();
        assert_eq!(unit.goal.target, attack(old), "the head follows");
        assert!(unit.chain.leads_from(&unit.goal), "its waypoints still wait behind it");
    }

    /// `ReplaceUnitsInGroups` (00558fa5) on player 1's selection of three units: a pair whose
    /// new unit is player 1's too takes the old one's place at the end, selected and with the
    /// sort flag set; a pair whose new unit is player 2's only takes the old one out; a pair
    /// for a unit not selected changes nothing.
    #[test]
    fn a_selection_follows_a_unit_rebuilt_for_its_owner() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let ids = [2.5, 3.5, 4.5].map(|x| world.spawn(1, 1, x, 3.5, None).unwrap());
        for id in ids {
            world.order_select(1, id, true);
        }
        let spare = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
        let kept = world.spawn(1, 1, 8.5, 7.5, None).unwrap();
        let given = world.spawn(2, 2, 9.5, 7.5, None).unwrap();
        world.moves.selected.dirty[1] = false;
        world.queue_unit_swap(ids[0], kept);
        world.queue_unit_swap(ids[1], given);
        world.queue_unit_swap(spare, 77);
        world.apply_unit_swaps();
        assert_eq!(world.moves.selected.of(1), &[ids[2], kept], "the new unit at the end");
        assert!(world.moves.selected.dirty[1], "slot 1 sets the sort flag");
        assert!(world.selected_by(1, kept), "and its bit");
        assert!(!world.selected_by(1, ids[0]) && !world.selected_by(1, ids[1]), "both gone");
        assert!(!world.selected_by(1, given) && !world.selected_by(2, given), "not joined");
    }

    /// A selected Settlement whose garrison fills is rebuilt as its next class in play
    /// (`EEUGLoadGarrison::UpgradeContainer_006147b0` → `ReplaceUnitWithClass_0062f192`): the
    /// pair is queued, and at the tick's end the new building is selected in its place.
    #[test]
    fn an_upgraded_building_stays_selected() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[4];
        let mut world = fixture.world(1);
        let old = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        world.order_select(1, old, true);
        let index = world.index_of(old).unwrap();
        world.added.ticking = true;
        world.upgrade_garrison(index, 5);
        let new = world.units()[index as usize].id;
        assert_ne!(new, old, "a new unit in play");
        assert_eq!(world.unit_swaps.pairs(), &[(old, new)], "queued");
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        assert_eq!(world.moves.selected.of(1), &[new], "selected in the old one's place");
        assert!(world.selected_by(1, new), "with its bit");
    }

    /// `FUN_005ee5b3` on a citizen's build queue of ten sites, two of them in the spill: with
    /// one pair the new unit takes the old one's place, in the unit's own sites or in the
    /// spill, and a site no longer in the world is dropped; with two pairs the old one is
    /// put back behind it by the pair it is not in; a new unit queued already is not queued
    /// twice.
    #[test]
    fn a_build_queue_follows_a_building_rebuilt() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 30.5, 26.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let mut spawn = |at: u8| world.spawn(1, 1, 22.5 + f32::from(at), 30.5, None).unwrap();
        let sites: [u32; 10] = core::array::from_fn(|at| spawn(u8::try_from(at).unwrap()));
        let [first, last] = [12, 14].map(&mut spawn);
        let queue = |world: &crate::world::World<'_>| {
            let unit = world.units()[crate::map::index(index)];
            let mut queue = unit.builds[..usize::from(unit.build_count)].to_vec();
            queue.extend(world.build_spill.listed(citizen));
            queue
        };
        for site in sites {
            world.append_site(index, site);
        }
        let mut expected = sites.to_vec();
        world.replace_in_builds(index, &[(sites[1], first)]);
        expected[1] = first;
        assert_eq!(queue(&world), expected, "in the old one's place");
        world.replace_in_builds(index, &[(sites[9], last)]);
        expected[9] = last;
        assert_eq!(queue(&world), expected, "and in the spill");
        world.replace_in_builds(index, &[(sites[0], last), (first, sites[1])]);
        let mut twice = vec![last, sites[0], first, sites[1]];
        twice.extend_from_slice(&sites[2..9]);
        assert_eq!(queue(&world), twice, "the old ones behind or before, the new one once");
        world.clear_builds(index);
        world.append_site(index, 9999);
        world.append_site(index, sites[3]);
        world.replace_in_builds(index, &[(sites[0], last)]);
        assert_eq!(queue(&world), [sites[3]], "a site gone from the world is dropped");
        world.queue_unit_swap(sites[3], first);
        world.apply_unit_swaps();
        assert_eq!(queue(&world), [first], "at the tick's end");
    }

    /// Each kind of goal through the pairs (goal slot 27): the cast, attack and heal goals
    /// follow their unit through each pair in order, whoever owns the new one (0060ec0a,
    /// 0060b931, 00612f97, the heal goal's second starting again); a gatherer keeps a storage
    /// that stays its player's and loses one that does not (006117d2); a builder keeps a site
    /// whose new owner its player is not at war with (0060d759). A pair of other units changes
    /// nothing.
    #[test]
    fn a_goal_follows_its_unit() {
        use crate::behavior::{Mode, Work};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let [old, own] = [3.5, 5.5].map(|x| world.spawn(1, 1, x, 3.5, None).unwrap());
        let theirs = world.spawn(2, 2, 7.5, 3.5, None).unwrap();
        world.set_war(1, 2, true);
        let goal = |target: Target| Goal { target, player: true, attempts: 0 };
        let after = |world: &crate::world::World<'_>, target: Target, pairs: &[(u32, u32)]| {
            let moved = world.replaced_goal((u32::MAX, 1), goal(target), pairs);
            assert!(moved.is_none_or(|m| m.player), "the rest of the goal kept");
            moved.map(|m| m.target)
        };
        let cast = |target| Target::Cast { target, x: 3, y: 4, power: 2 };
        let twice = [(old, own), (own, theirs)];
        assert_eq!(after(&world, cast(old), &twice), Some(cast(theirs)));
        assert_eq!(after(&world, cast(old), &twice[1..]), None, "another unit's pair");
        let attack = |id| Target::Unit { id, tile: (1, 1) };
        assert_eq!(after(&world, attack(old), &twice), Some(attack(theirs)));
        let heal = Target::Heal { id: old, elapsed: 400, place: [1, 2, 3] };
        let healed = Target::Heal { id: own, elapsed: 0, place: [1, 2, 3] };
        assert_eq!(after(&world, heal, &[(old, own)]), Some(healed));
        let gather = |storage| Target::Gather { resource: None, storage, mode: Mode::default() };
        assert_eq!(after(&world, gather(Some(old)), &[(old, own)]), Some(gather(Some(own))));
        assert_eq!(after(&world, gather(Some(old)), &[(old, theirs)]), Some(gather(None)));
        assert_eq!(after(&world, gather(None), &[(old, own)]), None, "no storage");
        let work = Work { counted: true, smoothed: true, first: 7 };
        let build = |site| Target::Build { site, repair: true, work, class: 1 };
        assert_eq!(after(&world, build(old), &[(old, own)]), Some(build(own)));
        let none = build(crate::behavior::NO_SITE);
        assert_eq!(after(&world, build(old), &[(old, theirs)]), Some(none), "an enemy's");
        world.set_war(1, 2, false);
        assert_eq!(after(&world, build(old), &[(old, theirs)]), Some(build(theirs)), "at peace");
    }

    /// A citizen still on its way to a Settlement that others have filled is on its way to the
    /// Town Center it becomes: its goal takes the new building (006146f2 at 00614756) and meets
    /// it at that one's tile (`Reset_006143ea`, 006141b6). One given away in the same tick keeps
    /// the old. A citizen bound for the old one is bound for the new while that holds the goal.
    #[test]
    fn a_citizen_on_its_way_follows_the_upgraded_building() {
        for (heir, follows) in [(1, true), (2, false)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(2);
            let old = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
            let new = world.spawn(heir, 1, 30.5, 33.5, None).unwrap();
            let late = world.spawn(1, 1, 40.5, 32.5, None).unwrap();
            let at = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
            let (host, walker) = (at(&world, new), at(&world, late));
            let held = Target::Garrison { count: 5, upgrade: None, accepting: true, other: None };
            world.unit_mut(host).goal = Goal { target: held, player: true, attempts: 0 };
            let bound = Target::Board {
                container: old,
                x: 24,
                y: 32,
                garrison: true,
                own: crate::behavior::OwnSet::LISTED,
            };
            let unit = world.unit_mut(walker);
            unit.goal = Goal { target: bound, player: true, attempts: 2 };
            unit.garrison_into = Some(old);
            world.queue_swap_from((1, 1), old, new);
            world.apply_unit_swaps();
            let unit = *world.unit(late).unwrap();
            let moved = Target::Board {
                container: new,
                x: 30,
                y: 33,
                garrison: true,
                own: crate::behavior::OwnSet::LISTED,
            };
            assert_eq!(unit.goal.target, if follows { moved } else { bound });
            assert_eq!(unit.goal.attempts, 2, "the rest of the goal is kept");
            assert_eq!(unit.garrison_into, Some(if follows { new } else { old }));
        }
    }

    /// A garrison made anew has a copy of the old one's goal with its whole set (00613181), so it
    /// waits for a citizen that has left for another building since, as the old one did, and
    /// that citizen's own order is left alone. With no load goal there is no set.
    #[test]
    fn a_garrison_made_anew_waits_for_one_sent_elsewhere() {
        for holds in [true, false] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let mut world = fixture.world(2);
            let [old, new, other] =
                [24.5, 30.5, 36.5].map(|x| world.spawn(1, 1, x, 32.5, None).unwrap());
            let citizen = world.spawn(1, 1, 40.5, 32.5, None).unwrap();
            let [host, walker] = [new, citizen].map(|id| world.index_of(id).unwrap());
            if holds {
                let target =
                    Target::Garrison { count: 5, upgrade: None, accepting: true, other: None };
                world.unit_mut(host).goal = Goal { target, player: true, attempts: 0 };
            }
            world.unit_mut(walker).garrison_into = Some(other);
            world.unit_mut(walker).awaited_by.add(old);
            world.queue_swap_from((1, 1), old, new);
            world.apply_unit_swaps();
            let unit = *world.unit(citizen).unwrap();
            assert_eq!(unit.awaited_by.holds(new), holds, "in the new one's set");
            assert_eq!(unit.awaited_by.holds(old), !holds, "and no more in the old one's");
            assert_eq!(unit.garrison_into, Some(other), "bound for the other still");
        }
    }

    /// A tech rebuilds a whole side's units of a class in one tick, 600 here: every pair is
    /// queued, the last one named by its class and owner, and the list ends empty.
    #[test]
    fn a_whole_side_is_rebuilt_in_one_tick() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let old = |at: u32| 1 << 24 | (1_000 + at);
        for at in 0..600 {
            world.queue_swap_from((1, 1), old(at), old(at) + 1_000);
        }
        assert_eq!(world.unit_swaps.pairs().len(), 600, "none dropped");
        assert_eq!(world.unit_swaps.replaced(old(599)), Some((1, old(599) + 1_000)));
        assert_eq!(world.unit_swaps.owner_of(old(599)), Some(1));
        world.apply_unit_swaps();
        assert!(world.unit_swaps.pairs().is_empty(), "applied");
        assert_eq!(world.unit_swaps_logged(), 600, "each logged");
    }

    /// A trainer's rally goals are goals of its queue 1 (`FUN_005ee5b3` walks every queue): an
    /// attack on a building goes on against the one it is rebuilt as (0060b931), keeping its
    /// tile, as the rally of the elephant of mixed game 5016 trained at tick 7,233 did; a build
    /// follows its site; a garrison at the head ends (006146f2), and with it what the trainer
    /// could not take itself, up to a walk; behind a walk it follows. An airport's command, an
    /// airplane's queue 1 and what waits behind them follow too.
    #[test]
    fn rally_goals_and_commands_follow_a_replaced_unit() {
        use crate::behavior::Point;
        use crate::rally::{Rallies, Rally};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let trainer = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let index = world.index_of(trainer).unwrap();
        let [old, new, other] = [5.5, 7.5, 9.5].map(|x| world.spawn(1, 1, x, 3.5, None).unwrap());
        let mut after = |rallies: &[Rally]| {
            world.unit_mut(index).rally = Rallies::from_goals(rallies).unwrap();
            world.queue_unit_swap(old, new);
            world.apply_unit_swaps();
            world.units()[crate::map::index(index)].rally
        };
        let attack = |target| Rally::Attack { target, tile: (36, 25), loaded: false };
        let build = |site| Rally::Build { site, repair: true, at: None };
        let garrison = |container| Rally::Garrison { container, at: None, lost: 0, count: None };
        let walk = Rally::Place { tile: (4, 4), point: Point::Centre };
        let both = after(&[attack(old), attack(other), build(old)]);
        assert_eq!(both.goals(), [attack(new), attack(other), build(new)]);
        assert_eq!(after(&[garrison(old)]).goals(), [], "the rally ends");
        assert_eq!(after(&[garrison(old), attack(other), walk]).goals(), [walk], "up to the walk");
        assert_eq!(after(&[garrison(old), garrison(other)]).goals(), [garrison(other)], "any");
        assert_eq!(after(&[garrison(other)]).goals(), [garrison(other)], "another's");
        assert_eq!(after(&[walk, garrison(old)]).goals(), [walk, garrison(new)], "behind a walk");
        let goal =
            |id| Goal { target: Target::Unit { id, tile: (36, 25) }, player: true, attempts: 0 };
        let unit = world.unit_mut(index);
        (unit.queue_one, unit.sorties[2]) = (goal(old), goal(old));
        let tail = crate::queue_tails::Tail { unit: trainer, queue: 3, goal: goal(old) };
        world.queue_tails.push(tail);
        world.queue_unit_swap(old, new);
        world.apply_unit_swaps();
        let unit = world.units()[crate::map::index(index)];
        assert_eq!((unit.queue_one, unit.sorties[2]), (goal(new), goal(new)));
        assert_eq!(world.tail_goals(trainer, 3).next(), Some(goal(new)), "behind it");
    }

    /// The goal a trainer's rally comes to as its garrison leaves the queue is activated on the
    /// trainer itself (005eae25, slot 0x54): PrepareToMove for a walk or a garrison, Idle for a
    /// walk to where it stands, InitialAttackState for an attack. Without a garrison to give up,
    /// nothing is.
    #[test]
    fn a_rally_that_advances_activates_its_next_goal() {
        use crate::behavior::{Point, action};
        use crate::rally::{Rallies, Rally};
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let trainer = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let index = world.index_of(trainer).unwrap();
                let [old, new, other] =
                    [4.5, 5.5, 6.5].map(|x| world.spawn(1, 1, x, 8.5, None).unwrap());
                let foe = world.spawn(0, 1, 7.5, 5.5, None).unwrap();
                world.set_war(1, 0, true);
                let stands = *world.unit(trainer).unwrap();
                let garrison =
                    |container| Rally::Garrison { container, at: None, lost: 0, count: None };
                let walk = Rally::Place { tile: (4, 4), point: Point::Centre };
                let point = Point::exact(stands.x, stands.y, 0.0);
                let tile = crate::physics::waypoint(stands.tile());
                let home = Rally::Place { tile, point };
                let attack = Rally::Attack { target: foe, tile: (7, 5), loaded: false };
                let attacks = world.attack_valid(&stands, foe);
                for (rallies, entered) in [
                    (&[garrison(old), walk][..], action::PREPARE_TO_MOVE),
                    (&[garrison(old), garrison(other)], action::PREPARE_TO_MOVE),
                    (&[garrison(old), home], action::IDLE),
                    (&[garrison(old), attack], action::INITIAL_ATTACK_STATE),
                    (&[garrison(old)], WAITS),
                    (&[walk, garrison(old)], WAITS),
                ] {
                    if rallies.contains(&attack) && !attacks {
                        continue;
                    }
                    world.unit_mut(index).rally = Rallies::from_goals(rallies).unwrap();
                    world.unit_mut(index).action = WAITS;
                    world.queue_unit_swap(old, new);
                    world.apply_unit_swaps();
                    let after = world.units()[crate::map::index(index)];
                    assert_eq!(after.action, entered, "{rallies:?}");
                    assert_eq!(after.goal, stands.goal, "no goal of its own");
                }
            },
        );
        /// An action the trainer is given to tell that nothing was entered.
        const WAITS: u16 = crate::behavior::garrisons::container::WAIT_FOR_GARRISON_COST;
    }

    /// A building's own load goal that names a container replaced (one raised from a ruin that is
    /// raised again) follows it to the new building, unless a garrison heads the building's
    /// *rally*: then the rally advances (0061472f to 0061474f) and the goal names the old one
    /// still, whoever owns the new one. A rally into the same container goes by it alone, once.
    /// Expected from the code; no recorded game has it.
    #[test]
    fn a_load_goal_whose_container_goes_advances_a_garrison_rally() {
        use crate::behavior::{Point, action};
        use crate::rally::{Rallies, Rally};
        const HOLDS: u16 = crate::behavior::garrisons::container::WAIT_FOR_GARRISON_COST;
        crate::behavior::tests::with_script_and(
            0,
            |fixture| fixture.classes[4].garrison_capacity = 5,
            |world| {
                let holder = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let index = world.index_of(holder).unwrap();
                let [old, new, other] =
                    [4.5, 5.5, 6.5].map(|x| world.spawn(1, 4, x, 8.5, None).unwrap());
                let foreign = world.spawn(0, 4, 7.5, 5.5, None).unwrap();
                let into =
                    |container| Rally::Garrison { container, at: None, lost: 0, count: Some(5) };
                let walk = Rally::Place { tile: (3, 3), point: Point::Centre };
                for (rallies, new, left, named, activated) in [
                    (&[into(other), walk][..], new, &[walk][..], old, true),
                    (&[into(other), walk], foreign, &[walk], old, true),
                    (&[into(old), into(other)], new, &[into(other)], old, true),
                    // The second heads the rally for a moment, and goes in its own turn.
                    (&[into(other), into(old)], new, &[], old, true),
                    (&[walk, into(other)], new, &[walk, into(other)], new, false),
                    (&[walk, into(other)], foreign, &[walk, into(other)], old, false),
                    (&[], new, &[], new, false),
                ] {
                    let goal = |other| Target::Garrison {
                        count: 5,
                        upgrade: None,
                        accepting: true,
                        other: Some(other),
                    };
                    let unit = world.unit_mut(index);
                    unit.rally = Rallies::from_goals(rallies).unwrap();
                    unit.goal = Goal { target: goal(old), player: true, attempts: 0 };
                    unit.action = HOLDS;
                    world.queue_swap_from((1, 4), old, new);
                    world.apply_unit_swaps();
                    let after = world.units()[crate::map::index(index)];
                    assert_eq!(after.rally.goals(), left, "{rallies:?}");
                    let Target::Garrison { other: Some(now), .. } = after.goal.target else {
                        panic!("a load goal: {:?}", after.goal)
                    };
                    assert_eq!(now, named, "{rallies:?}");
                    let entered = if activated { action::PREPARE_TO_MOVE } else { HOLDS };
                    assert_eq!(after.action, entered, "{rallies:?}");
                }
            },
        );
    }

    /// A garrison behind a walk that became another player's: the rally names the one killed
    /// still, and a unit trained later goes to where it stood (0062533f), whatever became of the
    /// new one since.
    #[test]
    fn a_rally_into_a_garrison_won_over_leads_to_where_it_stood() {
        use crate::behavior::Point;
        use crate::rally::{Rallies, Rally};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[4].tile_size = 3;
        let mut world = fixture.world(2);
        let trainer = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(trainer).unwrap();
        let old = world.spawn(1, 4, 9.5, 9.5, None).unwrap();
        let place = *world.unit(old).unwrap();
        let corner = crate::physics::waypoint(world.anchor_tile(&place));
        let walk = Rally::Place { tile: (4, 4), point: Point::Centre };
        let inside = Rally::Garrison { container: old, at: None, lost: 0, count: None };
        world.unit_mut(index).rally = Rallies::from_goals(&[walk, inside]).unwrap();
        let at = world.index_of(old).unwrap();
        world.added.ticking = true;
        let _ = world.rebuild_as_new(at, 1, 4);
        let new = world.units()[crate::map::index(at)].id;
        world.unit_mut(at).owner = 2;
        world.queue_swap_from((1, 4), old, new);
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        let bits = (f32::from(corner.0).to_bits(), f32::from(corner.1).to_bits());
        let lost = Rally::Garrison { container: old, at: Some(bits), lost: 3, count: None };
        let holder = *world.unit(trainer).unwrap();
        assert_eq!(holder.rally.goals(), [walk, lost], "on the old one, of three tiles");
        assert_eq!(Rally::from_words(lost.words()), Some(lost), "a save keeps it");
        assert_eq!(world.rally_cloned(holder.rally).goals(), [walk, lost], "and a copy");
        world.unit_mut(at).hit_points = 0;
        world.kill(at);
        let host = world.rally_host(&holder, (old, Some(bits), 3)).unwrap();
        assert_eq!((host.x, host.y, host.held), (place.x, place.y, false), "where it stood");
    }

    /// A site under two builders is rebuilt in a tick and one of them drops its goal before the
    /// tick's end (`CopyFrom` 005ea047, 0060bc04): the new site counts both, then and after,
    /// and still one when the other has left too. The remainder is saved. A rebuild both stay
    /// through leaves none.
    #[test]
    fn a_rebuilt_site_still_counts_a_builder_that_left_the_old_one() {
        for leaves in [true, false] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(2);
            let site = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            let builders = [3.5f32, 9.5].map(|x| {
                let id = world.spawn(1, 2, x, 3.5, None).unwrap();
                let at = world.index_of(id).unwrap();
                let target = Target::build(site, false, 4);
                world.unit_mut(at).goal = Goal { target, player: true, attempts: 0 };
                let _ = world.count_builder(at);
                at
            });
            assert_eq!(world.builders_counted(site), 2, "both at work");
            let index = world.index_of(site).unwrap();
            world.added.ticking = true;
            let _ = world.rebuild_as_new(index, 1, 4);
            let new = world.units()[index as usize].id;
            world.queue_swap_from((1, 4), site, new);
            assert_eq!(world.builders_counted(new), 2, "copied");
            if leaves {
                world.unit_mut(builders[0]).goal = Goal::default();
            }
            world.add_pending_units();
            world.added.ticking = false;
            world.apply_unit_swaps();
            assert_eq!(world.builders_counted(new), 2, "one left: {leaves}");
            let kept = world.unit(new).unwrap().builders_kept;
            assert_eq!(kept, i16::from(leaves), "past the goals");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut second = crate::world::tests::Fixture::new();
            second.classes[4].unit_class = 2;
            let mut loaded = second.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(loaded.unit(new).unwrap().builders_kept, kept, "saved");
            world.unit_mut(builders[1]).goal = Goal::default();
            let first = if leaves { 0 } else { 1 };
            let left = world.builders_counted(new);
            assert_eq!(left, u32::from(leaves) + first, "the other gone too");
        }
    }

    /// A soldier attacks a unit that is replaced: its goal names the old unit until the tick's
    /// end and the new one after.
    #[test]
    fn attackers_follow_a_replaced_unit() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let soldier = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let old = world.spawn(2, 2, 5.5, 5.5, None).unwrap();
        let new = world.spawn(2, 2, 7.5, 5.5, None).unwrap();
        let index = world.index_of(soldier).unwrap();
        let attack =
            |id| Goal { target: Target::Unit { id, tile: (5, 5) }, player: true, attempts: 0 };
        world.units[crate::map::index(index)].goal = attack(old);
        world.queue_unit_swap(old, new);
        assert_eq!(world.unit(soldier).unwrap().goal, attack(old), "until the tick's end");
        world.apply_unit_swaps();
        assert_eq!(world.unit(soldier).unwrap().goal, attack(new), "then the new unit");
    }

    /// The soldier's order keeps the sidesteps it counted when its target is replaced: the goal
    /// is the same object, and `ReplaceUnit` (0060b931) writes its target (`+0x30`) and not its
    /// count (`+0x3c`). In mixed game 1118, tick 22,715, a unit that had stepped aside once
    /// before its target was replaced was blocked again: NeoEE looked for a way round, the port
    /// stepped aside again. A count kept for another target stays.
    #[test]
    fn an_attack_keeps_its_sidesteps_when_its_target_is_replaced() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let soldier = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let old = world.spawn(2, 2, 5.5, 5.5, None).unwrap();
        let new = world.spawn(2, 2, 7.5, 5.5, None).unwrap();
        let at = crate::map::index(world.index_of(soldier).unwrap());
        let target = Target::Unit { id: old, tile: (5, 5) };
        world.units[at].goal = Goal { target, player: true, attempts: 8 };
        world.units[at].sidesteps = (old, 1);
        assert_eq!(world.sidesteps(&world.units[at]), 1, "stepped aside once");
        world.queue_unit_swap(old, new);
        world.apply_unit_swaps();
        let unit = world.units[at];
        assert_eq!(unit.goal.target, Target::Unit { id: new, tile: (5, 5) }, "the new unit");
        assert_eq!((world.sidesteps(&unit), unit.goal.attempts), (1, 8), "the same goal's counts");
        world.units[at].sidesteps = (soldier, 2);
        world.replace_in_goals(&[(old, new)]);
        assert_eq!(world.units[at].sidesteps, (soldier, 2), "another's stays");
    }

    /// A shell in flight at a unit that is replaced goes on to the new one, whoever owns it
    /// (game 92019, tick 10,579: a howitzer's shell strikes the unit its own side's priest had
    /// just converted; mixed game 1, tick 9,008: a stone at a Settlement its owner rebuilt as a
    /// Town Center); the world's own shot and a shot at the ground are left as they are.
    #[test]
    fn a_shot_follows_a_replaced_unit() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        let old = world.spawn(2, 2, 5.5, 5.5, None).unwrap();
        let new = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
        // A rebuild: both units one player's.
        let settlement = world.spawn(2, 4, 8.5, 9.5, None).unwrap();
        let town = world.spawn(2, 4, 3.5, 9.5, None).unwrap();
        let ground = crate::shots::GROUND;
        let shots = [(1, old), (0, old), (1, ground), (1, new), (1, settlement)];
        for (at, (owner, target)) in shots.into_iter().enumerate() {
            world.shots[at].source.owner = owner;
            world.shots[at].target = target;
            world.shots[at].kept.goal_tile = (5, 5);
        }
        world.shot_count = shots.len();
        world.queue_unit_swap(old, new);
        world.queue_unit_swap(settlement, town);
        world.apply_unit_swaps();
        let targets = [0, 1, 2, 3, 4].map(|at: usize| world.shots[at].target);
        assert_eq!(targets, [new, old, ground, new, town]);
        assert_eq!(world.shots[0].kept.goal_tile, (5, 5), "the tile recorded stays");
    }

    /// `EEComputerPlayer::ReplaceUnitsInGroups` (0043d7cc) on a computer player's managers: a
    /// gatherer replaced leaves its list and the new one joins its site's
    /// (`ReplaceGatherers_0048c760`); a wall piece still to build and an explorer are followed
    /// by id (`FUN_004997ee`, `FUN_0047b072`); the held Settlement's replacement ends the hold
    /// (0046d6ad).
    #[test]
    fn a_computer_players_managers_follow_a_replacement() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[2].unit_class = crate::units::CITIZEN_CLASS;
        fixture.classes[3].resource_type = 3;
        let mut world = fixture.world(1);
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let site = world.spawn(0, 3, 24.5, 24.5, None).unwrap();
        let [old, new] = [20.5, 22.5].map(|x| world.spawn(1, 2, x, 20.5, None).unwrap());
        let index = world.index_of(new).unwrap();
        world.units[crate::map::index(index)].goal = Goal {
            target: Target::Gather {
                resource: Some(site),
                storage: None,
                mode: crate::behavior::Mode::default(),
            },
            player: true,
            attempts: 0,
        };
        world.gatherers[1].add(old, 0);
        (world.walls[1].pieces[0], world.walls[1].piece_count) = (old, 1);
        world.computer_state.players[1].as_mut().unwrap().hold_town_for_test(old);
        world.queue_unit_swap(old, new);
        world.apply_unit_swaps();
        let lists = [0u8, 3].map(|l| world.gatherers[1].len(l));
        // The new one was put in the unassigned as it was made (`World::registers`), and the swap
        // only adds it to the site's list (0048a4ec), so it stands in both; the old is in neither.
        assert_eq!(lists, [1, 1], "the new one alone, into the site's list");
        world.gatherers[1].remove(new);
        assert_eq!([0u8, 3].map(|l| world.gatherers[1].len(l)), [0, 0], "the old one is out");
        assert_eq!(world.walls[1].pieces[0], new, "the piece followed");
        let held = world.computer_state.players[1].as_ref().unwrap().held_town_for_test();
        assert_eq!(held, None, "the hold let go");
    }

    /// A citizen beside its storage as a tech rebuilds that building in the same tick, before
    /// the citizen's turn: its goal still reads the dead building, in reach (StorageInRange
    /// 4010) though destroyed (4020), so it adds its load to it (NeoEE, a computer player's game,
    /// tick 18168); at the tick's end the goal names the new building, which stands.
    #[test]
    fn a_storage_rebuilt_this_tick_still_takes_a_load() {
        use crate::behavior::Mode;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[4].inner_collision_sphere = 2.0;
        fixture.classes[5] = fixture.classes[4];
        fixture.classes[5].inner_collision_sphere = 0.25;
        let mut world = fixture.world(1);
        let old = world.spawn(1, 4, 20.0, 20.0, None).unwrap();
        let citizen = world.spawn(1, 2, 22.3, 20.2, None).unwrap();
        let at = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: None, storage: Some(old), mode: Mode::Storage };
        world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
        assert_eq!(world.citizen_condition(at, 4010), Some(true), "beside it");
        assert_eq!(world.citizen_condition(at, 4020), Some(false), "standing");
        world.added.ticking = true;
        world.convert_units(1, 4, 5);
        assert!(world.index_of(old).is_none(), "rebuilt under a new id");
        let dead = world.unit_or_replaced(old).expect("read until the tick's end");
        assert_eq!((dead.id, dead.owner, dead.class, dead.hit_points), (old, 1, 4, 0));
        assert_eq!(world.citizen_condition(at, 4010), Some(true), "the old one's radius");
        assert_eq!(world.citizen_condition(at, 4020), Some(true), "no hit points");
        assert_eq!(world.citizen_condition(at, 4011), Some(true), "still named");
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        assert!(world.unit_or_replaced(old).is_none(), "gone with the tick");
        assert_eq!(world.citizen_condition(at, 4020), Some(false), "the new one stands");
        assert_eq!(world.citizen_condition(at, 4010), Some(false), "by its own radius");
    }

    /// A player that places a foundation adds its waiting units at once (0055f8bb, from
    /// `CreateBuildingFoundation_0062ef8a`), but the swaps wait for the tick's end (00547025):
    /// till then the new unit still stands in for the old one in the lists that name it.
    #[test]
    fn a_unit_added_early_still_waits_for_its_swap() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(2);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.added.ticking = true;
        let old = world.units()[0];
        let complex = world.rebuild_as_new(0, 1, 1);
        world.queue_replaced(&old, 0, true);
        assert!(world.units()[0].rebuilt && world.units()[0].swap_waits, "complex: {complex}");
        world.place_foundation(1);
        assert!(!world.units()[0].rebuilt, "its player's already");
        assert!(world.units()[0].swap_waits, "its swap is not applied");
        world.flush_additions();
        assert!(!world.units()[0].swap_waits, "nothing names the old one now");
        assert!(world.unit_swaps.pairs().is_empty(), "applied");
    }
}
