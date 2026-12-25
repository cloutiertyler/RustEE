//! The active list: the units the physics tick updates, in the order they joined
//! (`notes/units.md` 2, `notes/parity.md` 5.2).
//!
//! The original keeps a deque of active units (`world+0xadc`) and two pending queues. A unit
//! asks to join when it is placed on the map and to leave when it goes off it (aboard a
//! transport); the requests wait until the start of the next physics tick
//! (`FlushPendingUnitQueues_0053066a`), which first appends every pending joiner to the back in
//! request order and then erases every pending leaver. So the list never changes while the
//! tick walks it, back to front, and a unit that leaves and comes back goes to the back.
//!
//! The port numbers every request to join from one counter, which projectiles share
//! ([`crate::shots`]): the list's order is the order of those stamps. Units are linked through
//! their `behind` and `ahead` fields in stamp order as they ask, and a stamp above the last
//! flush's marks a unit still waiting to join; units asking to leave are unlinked at the next
//! flush.

//!
//! A unit the original builds during a tick has no id until the tick's end: `CreateUnit`
//! (0061eb9d) and `CreateUnitAtTile` (0061ed60) push it on its owner's pending vector
//! (`player+0x14`, `FUN_0055ff2e`), and `ActivateUnit` refuses a unit whose id (`+0x24`) is
//! still the −1 that `RTSUnit::Reset` (00628cdd) gave it. Projectiles are made the same way
//! (`FUN_00623a53` calls the projectile class's `CreateUnit`, slot 13). At the tick's end
//! (`EEPhysics_cpp_00545c8f`), after the world's queued placements, every player in index order
//! adds its pending units in the order it made them (`RTSPlayer::AddPendingUnits` 0055f8bb →
//! `EEPlayer::AddUnit` 005549d1), which gives each its id and asks for its activation
//! (`FUN_00530896`), so it joins at the next tick's flush; `AddUnit` also, through its slot 48
//! (`OnBuildingCompleted` 0055c315), adds a building to its owner's towns (`crate::town_list`),
//! queues an animal for its herd (`crate::births`) and a blocking unit's sectors
//! (`crate::subsectors`).
//!
//! The port gives ids at once, but every unit placed and every projectile launched while a tick
//! runs (its commands included) waits here for the tick's end ([`World::defer_add`],
//! [`World::defer_shot`]): trained units, foundations, a trigger's or a calamity's units, calves,
//! converted units and a gate's parts. So two players' units made in one tick join grouped by
//! player, and a unit or projectile a command makes joins a tick after the command, as the
//! original's do. A waiting projectile is stamped [`WAITING`]; the waiting ones are always the
//! last in flight, and the tick's end gives them their stamps and puts them back in stamp order.
//! The rest of `AddUnit` waits with them: the owner's list and what it has researched for the class
//! (`crate::owner_lists`), what keeps the player in (`crate::keep_alive`), the towns, herds, sectors
//! and the computer player's hooks. What the port counts afresh rather than keeps (the
//! population, the limited kind, the techs a building opens) leaves out a unit still waiting
//! ([`World::waits_to_be_added`], `World::population_added`), so it too starts at the tick's end.

use crate::world::{PLAYER_COUNT_MAX, World};

/// No neighbour in the list.
pub(crate) const NONE: u32 = u32::MAX;

/// The PathPoint object (0xdf), which `ActivateUnit` (00530896) and `DeactivateUnit`
/// (00530913) refuse and the start's rebuild (00530989) leaves off.
const PATH_POINT: u16 = crate::units::ALWAYS_COMPLEX;

/// The stamp of a projectile launched this tick that waits for the tick's end to have one.
pub(crate) const WAITING: u32 = u32::MAX;

/// The most units added at one tick's end, made or rebuilt: every one a tick may rebuild
/// ([`crate::unit_swaps::SWAPS_MAX`]) and as many made. Past it the game stops.
const UNITS_ADDED_MAX: usize = 2 * crate::unit_swaps::SWAPS_MAX;
/// The added list: the units, and every projectile in flight, which always fit.
const ADDED_MAX: usize = UNITS_ADDED_MAX + crate::shots::SHOTS_MAX;
/// Marks an entry of the added list as a projectile: its owner in the low byte, its place among
/// the waiting projectiles in the next two.
const SHOT_ENTRY: u32 = 1 << 31;
/// Marks an entry of the added list as a unit rebuilt as a new one (`crate::rebuilt`): its slot
/// in the low bits.
const REBUILT_ENTRY: u32 = 1 << 30;

const _: () = assert!(crate::units::UNIT_COUNT_MAX < REBUILT_ENTRY, "a slot below the mark");

const _: () = assert!(crate::shots::SHOTS_MAX <= 1 << 16, "a waiting place fits its bits");
const _: () = assert!(PLAYER_COUNT_MAX <= 256, "an owner fits a byte");

/// The units and projectiles made this tick that their owners add at its end (`player+0x14`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Added {
    /// Whether a tick is running: only then does the tick's end come.
    pub(crate) ticking: bool,
    /// Unit indices, and [`SHOT_ENTRY`]s, in the order they were made.
    entries: [u32; ADDED_MAX],
    pub(crate) count: u32,
    /// How many of the entries are units, and how many projectiles.
    units: u32,
    pub(crate) shots: u32,
}

impl Added {
    #[allow(clippy::large_stack_arrays, reason = "built once, in the caller's tables")]
    pub(crate) const EMPTY: Self =
        Self { ticking: false, entries: [0; ADDED_MAX], count: 0, units: 0, shots: 0 };

    /// What decides later play (`crate::world::fields`): the entries waiting, and whether a
    /// tick runs. Between ticks there is nothing.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Added { ticking, entries, count, units, shots } = self;
        let waiting = &entries[..crate::map::index(*count)];
        assert_eq!(units + shots, *count, "units and projectiles");
        assert!(waiting.len() <= ADDED_MAX, "a bounded list");
        (ticking, waiting, units, shots)
    }
}

/// Past every owner's rank in [`World::order_start_list`].
const SEATS: u8 = 17;
const _: () = assert!(SEATS as usize >= PLAYER_COUNT_MAX, "past every slot");

impl World<'_> {
    /// Unit `index` asks to join the active list at the start of the next tick. A unit already
    /// on it, or already waiting, keeps its place (`FUN_00530896`).
    /// A path point (object 0xdf) never joins: `ActivateUnit` refuses it.
    pub(crate) fn request_join(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit in the table");
        let unit = &self.units[crate::map::index(index)];
        if unit.activation != 0 || unit.class == PATH_POINT {
            return;
        }
        let stamp = self.next_activation();
        let back = self.active_back;
        let unit = &mut self.units[crate::map::index(index)];
        (unit.activation, unit.behind, unit.ahead) = (stamp, back, NONE);
        if back != NONE {
            assert!(self.units[crate::map::index(back)].activation < stamp, "stamps ascend");
            self.units[crate::map::index(back)].ahead = index;
        }
        self.active_back = index;
        assert_eq!(self.units[crate::map::index(index)].activation, stamp);
    }

    /// Whether unit `index`, placed on the map, asks to join: an inert class's unit
    /// (`class+0x614`) only once its hit points are gone (`EEPlayer::AddUnit` 005549d1, and the
    /// first tile `FUN_00616f9d` gives it), so a standing house, wall or prop is never updated;
    /// its hit points falling to nothing (`FUN_00616f30`) or its kill
    /// (`EEComplexUnit::Kill` 005ed43f) asks for it, so that it plays out its death. A simple
    /// unit (a tree, a mine, a rock, a building's debris) never joins: all three ask only for
    /// the complex unit (`+0x30`), which it has none of. Nor does a unit with one before it in
    /// a chain (`+0x1cc`, which `AddUnit`, the first tile and the start's rebuild all ask to be
    /// clear): of a gate only the head is updated, never its doors or posts; the doors take
    /// its action as it enters one (`World::gate_entered`).
    pub(crate) fn joins_when_placed(&self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit in the table");
        let unit = &self.units[crate::map::index(index)];
        let inert = self.class_of(unit).inert;
        assert!(!unit.held, "placed on the map");
        crate::units::is_complex(self.class_of(unit), unit.class)
            && (!inert || unit.hit_points == 0 || !unit.alive)
            && unit.container == 0
    }

    /// Unit `index` asks to leave the active list at the start of the next tick
    /// (`FUN_00530913`); a unit on no list has nothing to leave.
    pub(crate) fn request_leave(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit in the table");
        let unit = &mut self.units[crate::map::index(index)];
        if unit.activation == 0 || unit.leaving {
            return;
        }
        unit.leaving = true;
        self.rosters.mark(crate::rosters::Mark::Leaving, index);
        self.leaving_count += 1;
        assert!(self.leaving_count <= self.unit_count, "each unit leaves once");
    }

    /// Unit `index`, just made, waits for the tick's end to ask to join, to wait for a herd,
    /// to queue its sectors and to join its computer player's personnel, when a tick is running
    /// (see the module's note). Returns whether it waits; a unit made between ticks does it now. One made off the map waits only for the personnel.
    pub(crate) fn defer_add(&mut self, index: u32) -> bool {
        let added = &mut self.added;
        if !added.ticking {
            return false;
        }
        crate::room::place("units made in a tick", added.units as usize, UNITS_ADDED_MAX);
        assert!(crate::map::index(added.count) < ADDED_MAX, "the units leave the shots room");
        added.entries[crate::map::index(added.count)] = index;
        added.count += 1;
        added.units += 1;
        assert!(index < self.unit_count && index & SHOT_ENTRY == 0, "a unit in the table");
        assert_eq!(self.units[crate::map::index(index)].activation, 0, "not yet asking");
        // It sees from its `AddUnit` on (`crate::sight`).
        self.units[crate::map::index(index)].sight_waits = crate::sight::NEWBORN;
        true
    }

    /// The stamp for a projectile of `owner`'s about to be added at the back of the shots in
    /// flight: [`WAITING`] while a tick runs, its owner adding it at the tick's end; between
    /// ticks, the next stamp now.
    pub(crate) fn defer_shot(&mut self, owner: u8) -> u32 {
        assert!(self.shot_count < crate::shots::SHOTS_MAX, "the caller found room");
        let added = &mut self.added;
        if !added.ticking {
            return self.next_activation();
        }
        let place = added.shots;
        assert!(crate::map::index(place) < crate::shots::SHOTS_MAX, "one per shot in flight");
        assert!(crate::map::index(added.count) < ADDED_MAX, "the shots always fit");
        added.entries[crate::map::index(added.count)] = SHOT_ENTRY | place << 8 | u32::from(owner);
        added.count += 1;
        added.shots += 1;
        WAITING
    }

    /// The units made this tick that wait for its end to be added, in the order they were made
    /// (the players' pending vectors, `player+0x14`).
    pub(crate) fn pending_units(&self) -> impl Iterator<Item = u32> + '_ {
        let count = crate::map::index(self.added.count);
        assert!(count <= ADDED_MAX, "within the vector");
        assert!(self.added.units + self.added.shots == self.added.count, "units and shots");
        let entries = self.added.entries[..count].iter().copied();
        entries.filter(|entry| entry & (SHOT_ENTRY | REBUILT_ENTRY) == 0)
    }

    /// The units made or rebuilt this tick that wait for its end to be added, each once.
    pub(crate) fn units_to_add(&self) -> impl Iterator<Item = u32> + '_ {
        let count = crate::map::index(self.added.count);
        assert!(count <= ADDED_MAX, "within the vector");
        assert!(self.added.units <= self.added.count, "a part of the vector");
        assert!(self.added.units + self.added.shots == self.added.count, "units and shots");
        let entries = &self.added.entries[..count];
        let unit = |entry: u32| (entry & SHOT_ENTRY == 0).then_some(entry & !REBUILT_ENTRY);
        entries.iter().enumerate().filter_map(move |(at, entry)| {
            let index = unit(*entry)?;
            let before = entries[..at].iter().any(|earlier| unit(*earlier) == Some(index));
            (!before).then_some(index)
        })
    }

    /// Whether unit `index` was made or rebuilt this tick and waits for its end to be added:
    /// until then its player's counts (`OnUnitGained` 0055c315, from `AddUnit` 005549d1) are
    /// without it, and its list (`player+0x450`), which a change of a class's sight walks, lacks it.
    pub(crate) fn waits_to_be_added(&self, index: u32) -> bool {
        let count = crate::map::index(self.added.count);
        assert!(count <= ADDED_MAX, "within the vector");
        assert!(index < self.unit_count, "a unit in the table");
        let entries = self.added.entries[..count].iter();
        entries.into_iter().any(|e| e & SHOT_ENTRY == 0 && e & !REBUILT_ENTRY == index)
    }

    /// Every unit made or rebuilt this tick that waits for its end, once for each time it was:
    /// one trained and then converted is named twice, as the original has made two units. One
    /// made off the map (a trigger's, `World::spawn_made_off_map`) waits only to join its
    /// owner's list (`crate::owner_lists`), and comes last.
    #[cfg(test)]
    pub(crate) fn waiting_units(&self) -> impl Iterator<Item = u32> + '_ {
        let count = crate::map::index(self.added.count);
        assert!(count <= ADDED_MAX, "within the vector");
        assert!(self.added.ticking || count == 0, "nothing waits between ticks");
        let entries = &self.added.entries[..count];
        let off_map = self.owner_lists.made_pending().filter(move |index| {
            self.units[crate::map::index(*index)].held && !entries.contains(index)
        });
        let placed = entries.iter().filter(|entry| *entry & SHOT_ENTRY == 0);
        placed.map(|entry| entry & !REBUILT_ENTRY).chain(off_map)
    }

    /// Unit `index`, rebuilt as a new one while a tick runs, waits for the tick's end to move
    /// on the list, in its place among the units made (`crate::rebuilt`). Returns whether it
    /// waits; between ticks it moves now.
    pub(crate) fn defer_rebuilt(&mut self, index: u32) -> bool {
        let added = &mut self.added;
        if !added.ticking {
            return false;
        }
        crate::room::place("units made in a tick", added.units as usize, UNITS_ADDED_MAX);
        assert!(crate::map::index(added.count) < ADDED_MAX, "the units leave the shots room");
        added.entries[crate::map::index(added.count)] = REBUILT_ENTRY | index;
        added.count += 1;
        added.units += 1;
        assert!(index < self.unit_count, "a unit in the table");
        assert!(index & (SHOT_ENTRY | REBUILT_ENTRY) == 0, "a slot below the marks");
        true
    }

    /// Takes unit `index` off the list at once, wherever it stands, joined or waiting, asking
    /// to leave or not: a rebuilt unit's old self leaving as its new self joins
    /// (`crate::rebuilt`). A unit on no list is left alone.
    pub(crate) fn take_off_active(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        if unit.activation == 0 {
            return;
        }
        if unit.behind != NONE {
            self.units[crate::map::index(unit.behind)].ahead = unit.ahead;
        }
        if unit.ahead == NONE {
            assert_eq!(self.active_back, index, "the last unit is the back");
            self.active_back = unit.behind;
        } else {
            self.units[crate::map::index(unit.ahead)].behind = unit.behind;
        }
        if unit.activation <= self.joined {
            self.active_count -= 1;
        }
        if unit.leaving {
            self.leaving_count -= 1;
        }
        let gone = &mut self.units[crate::map::index(index)];
        (gone.activation, gone.behind, gone.ahead, gone.leaving) = (0, 0, 0, false);
        assert!(self.active_count <= self.unit_count, "each unit once");
        assert!(self.active_back != index, "off the back");
    }

    /// How many of the shots in flight have joined or wait for the next flush: the rest, at
    /// the back, wait for the tick's end.
    pub(crate) fn stamped_shots(&self) -> usize {
        let waiting = crate::map::index(self.added.shots);
        assert!(waiting <= self.shot_count, "the waiting shots are in flight");
        let stamped = self.shot_count - waiting;
        assert!(waiting == 0 || self.shots[stamped].activation == WAITING, "at the back");
        stamped
    }

    /// The tick's end (`EEPhysics_cpp_00545c8f`): every player in index order adds the units
    /// and projectiles it made this tick, in the order it made them
    /// (`RTSPlayer::AddPendingUnits` 0055f8bb), and `EEPlayer::AddUnit` (005549d1) asks for
    /// each standing one's activation, then, through slot 48 (`OnBuildingCompleted` 0055c315),
    /// adds a building to its towns, queues an animal for a herd and a blocking unit's sectors
    /// for the upkeep, after its delay. The maker is the
    /// owner a unit's id names, a projectile's launcher's owner. A unit killed or taken off the
    /// map since leaves at the same flush it would join, so it is not asked; one off the map,
    /// made there or taken since, is still its computer player's to use. The projectiles,
    /// stamped now, go back in stamp order.
    pub(crate) fn add_pending_units(&mut self) {
        // `AddUnit` puts each on its owner's list too (`crate::owner_lists`).
        self.list_pending();
        if self.added.count == 0 {
            return;
        }
        for player in 0..PLAYER_COUNT_MAX {
            self.add_waiting_of(player);
        }
        // A building that joined its town above may have made the town's patrol points, whose
        // units go on the same vector; the loop reads its length each time round
        // (`AddPendingUnits` 0055f8bb), so they are listed in this pass too, after the rest.
        self.list_pending();
        (self.added.count, self.added.units, self.added.shots) = (0, 0, 0);
        assert_eq!(self.stamped_shots(), self.shot_count, "every shot stamped");
    }

    /// The end of `CreateBuildingFoundation_0062ef8a` (0062ef8a), which waits for no tick's end:
    /// `player` adds the units it has waiting (its slot 1, `RTSPlayer::AddPendingUnits`
    /// 0055f8bb), the foundation last, and the world then places every unit waiting
    /// (`RTSWorld::FlushQueuedPlacements` 0053b8ac). So the foundation stands on its tiles at
    /// once and finds the units there as its contacts: they are pushed off it from the tick its
    /// order runs in, not from the next.
    ///
    /// `CreateObjectUnits_005acd49`, a trigger's create effect, ends the same way for each unit it
    /// makes (`crate::triggers::effects`).
    pub(crate) fn place_foundation(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player");
        self.list_pending_of(usize::from(player));
        self.add_waiting_of(usize::from(player));
        // As at the tick's end: the patrol points a building's town made.
        self.list_pending_of(usize::from(player));
        self.place_queued_units();
        assert!(self.unit_list.waiting().next().is_none(), "every unit placed");
    }

    /// `player`'s part of the units and projectiles waiting, taken off the vector as they are
    /// added; the others go on waiting, the projectiles still at the back.
    fn add_waiting_of(&mut self, player: usize) {
        let count = self.added.count;
        assert!(crate::map::index(count) <= ADDED_MAX, "within the vector");
        let first_waiting = self.stamped_shots();
        let (mut kept, mut shots_kept) = (0u32, 0u32);
        for slot in 0..count {
            let mut entry = self.added.entries[crate::map::index(slot)];
            let owner = if entry & SHOT_ENTRY != 0 {
                entry & 0xff
            } else {
                self.units[crate::map::index(entry & !REBUILT_ENTRY)].id >> 24
            };
            if crate::map::index(owner) != player {
                if entry & SHOT_ENTRY != 0 {
                    entry = SHOT_ENTRY | shots_kept << 8 | owner;
                    shots_kept += 1;
                }
                self.added.entries[crate::map::index(kept)] = entry;
                kept += 1;
                continue;
            }
            if entry & SHOT_ENTRY != 0 {
                let at = first_waiting + crate::map::index(entry >> 8 & 0xffff);
                assert_eq!(self.shots[at].activation, WAITING, "stamped once");
                self.shots[at].activation = self.next_activation();
                self.computer_gained_shot(at);
            } else if entry & REBUILT_ENTRY != 0 {
                let index = entry & !REBUILT_ENTRY;
                self.rebuilt_joins(index);
                self.rebuilt_added(index);
            } else {
                self.add_waiting_unit(entry);
            }
        }
        assert_eq!(self.added.count, count, "adding a unit makes none that joins");
        (self.added.count, self.added.units, self.added.shots) =
            (kept, kept - shots_kept, shots_kept);
        self.sort_new_shots(first_waiting);
        assert!(kept <= count, "only taken off");
    }

    /// Unit `index`, made while the tick runs, as its owner adds it (`EEPlayer::AddUnit`
    /// 005549d1 past its listing, [`World::add_pending_units`]).
    fn add_waiting_unit(&mut self, index: u32) {
        self.sees_when_added(index);
        let unit = self.units[crate::map::index(index)];
        // `AddUnit` counts a unit that keeps its player in (`crate::keep_alive`), held or not, and
        // dead or not: it asks nothing of the unit's hit points (005549d1..00554ad2), so a unit
        // killed in the tick that made it, taken off by its `OnUnitKilled`, is counted back here.
        self.keeper_added(index);
        if !unit.alive {
            // Killed in the tick that made it, it joins all the same, an inert one too, for its
            // hit points are gone (00554a07): so its body plays out its death.
            if !unit.held && !unit.deleted && self.joins_when_placed(index) {
                self.request_join(index);
            }
            return;
        }
        // Off the map (`+0x1c` at -10000) it is not activated, but slot 48 runs for it as for
        // any other: a new airplane, inside its Airport, joins the personnel here.
        if unit.held {
            self.rally_to_held(unit.owner, unit.id);
            self.personnel_gained(index);
            return;
        }
        if self.joins_when_placed(index) {
            self.request_join(index);
        }
        // `OnBuildingCompleted` (0055c315, slot 48 from `AddUnit`): a building joins its owner's
        // towns as it is added, but not a foundation still to begin (unit slot 22, `+0x345`),
        // which only its finishing brings in (`OnUnitGained`).
        let waiting = crate::sight::waiting_to_begin(&unit);
        if !waiting {
            self.town_gained(index);
        }
        // An animal joins a herd in this same call (`AssignAnimalToHerd` 00554bfd at 0055c361),
        // so its draws come before those of the units added after it, a later player's among
        // them; and the sectors under a blocking unit or gate are queued with the upkeep's delay
        // (`FUN_004288a7(unit, 0)`, slot 48's own call, under the same test).
        self.join_added_animal(index);
        if !waiting {
            self.queue_sub_sectors(index, false);
        }
        // Then a computer player's override (0043f702) sends a citizen to the building its
        // civilization manager holds (`ChooseRally` 0046e0b9), clearing the goals its birth gave
        // it, and hands a mobile fighter to its personnel (`FUN_00471f29`,
        // `crate::computer::personnel`).
        self.rally_to_held(unit.owner, unit.id);
        self.personnel_gained(index);
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "the same unit");
    }

    /// Puts the shots from `first` on, just stamped, in stamp order, as the walk of the active
    /// list reads them (an insertion sort: a tick launches few, mostly in order already).
    fn sort_new_shots(&mut self, first: usize) {
        assert!(first <= self.shot_count, "within the shots in flight");
        for at in first + 1..self.shot_count {
            let shot = self.shots[at];
            let mut to = at;
            while to > first && self.shots[to - 1].activation > shot.activation {
                self.shots[to] = self.shots[to - 1];
                to -= 1;
            }
            self.shots[to] = shot;
        }
        let new = &self.shots[first..self.shot_count];
        assert!(
            new.windows(2).all(|w| w[0].activation < w[1].activation || w[1].activation == WAITING),
            "in stamp order, those still waiting last"
        );
    }

    /// The next stamp in the list's order, for a unit or a projectile.
    pub(crate) fn next_activation(&mut self) -> u32 {
        assert!(self.activations < u32::MAX - 1, "games end long before the stamps run out");
        self.activations += 1;
        assert!(self.activations > self.joined, "a new stamp waits for the next flush");
        self.activations
    }

    /// The start of a physics tick, and the end of a trigger's object to area effect
    /// (`crate::triggers::to_area`): every unit and projectile waiting joins, then every unit
    /// asking to leave does.
    pub(crate) fn flush_activations(&mut self) {
        let joined_before = self.joined;
        self.joined = self.activations;
        assert!(self.joined >= joined_before, "stamps only grow");
        // The joiners are at the back, behind the last flush's stamp.
        let mut at = self.active_back;
        for _ in 0..self.unit_count {
            if at == NONE || self.units[crate::map::index(at)].activation <= joined_before {
                break;
            }
            self.active_count += 1;
            at = self.units[crate::map::index(at)].behind;
        }
        if self.leaving_count > 0 {
            let mut at = 0;
            while let Some(index) = self.marked_from(crate::rosters::Mark::Leaving, at) {
                at = index + 1;
                self.unlink(index);
                self.rosters.unmark(crate::rosters::Mark::Leaving, index);
            }
        }
        assert_eq!(self.leaving_count, 0, "every leaver left");
        assert!(self.active_count <= self.unit_count, "each unit once");
    }

    /// Orders the list as the original's game start leaves it (`notes/parity.md` 7.13).
    /// `EEWorld::SetUpGame` rebuilds the active deque (`FUN_00530989`) by walking the world's
    /// complex-unit list from its head, and the load linked each unit into that list
    /// (`EEWorld::RelistUnitsAfterRestore_005313d6`, `RTSUnit::Link`) before the first unit whose
    /// tile x (the footprint's low tile, `+0x1c`) is not below its own. So the list runs by tile
    /// x, and within a column the unit added last comes first; the tick walks it back to front.
    /// Units are restamped in that order, the stamps after every one given so far. Held units
    /// keep their place. The rebuild leaves off what never asked to join: path points (object
    /// 0xdf), an inert class's units with hit points left (`class+0x614`, `+0x3c`), those with a
    /// unit before them in a chain (`+0x1cc`: a gate's doors and posts), and the simple units,
    /// which are not on that list.
    pub(crate) fn order_start_list(&mut self) {
        self.order_start_list_with(&[]);
    }

    /// [`World::order_start_list`] with the projectiles a file held (`crate::shot_entries`),
    /// which are complex units of the original's, on the list as the others: `made` gives each
    /// one's id and its place among the units as the file was read, the number of units placed
    /// before it, sorted by id. Each goes by its tile x and owner as a unit does, after the units
    /// placed before it and before those placed after; the shots and remains are then kept in
    /// their new stamps' order.
    pub(crate) fn order_start_list_with(&mut self, made: &[(u32, u32)]) {
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let class = self.class_of(&unit);
            let off = unit.class == PATH_POINT
                || !crate::units::is_complex(class, unit.class)
                || (class.inert && unit.hit_points > 0)
                || unit.container != 0;
            if off && unit.activation != 0 && !unit.held {
                self.units[crate::map::index(index)].activation = 0;
                self.units[crate::map::index(index)].leaving = false;
            }
            // An inert class's body a file held (a wall falling as it was saved) was placed
            // standing and never asked to join: the rebuild lists it, so it goes on falling.
            if !off && !unit.held && !unit.alive && unit.corpse > 0 && unit.activation == 0 {
                self.units[crate::map::index(index)].activation = self.next_activation();
            }
        }
        self.relink();
        let first = self.activations;
        let mut ordered = 0u32;
        let total = self.unit_count as usize + self.shot_count + self.remains_count;
        // The shots' columns, found once: a shot's tile is worked out from its flight.
        let mut columns = [0i32; crate::shots::SHOTS_MAX];
        for (column, shot) in columns.iter_mut().zip(&self.shots[..self.shot_count]) {
            *column = self.shot_tile(shot).0;
        }
        for _ in 0..total {
            // The tile x, the owner's rank, the place made and what it is.
            let mut best: Option<(i32, u8, u64, Listed)> = None;
            let mut offer = |key: i32, rank: u8, place: u64, listed: Listed| {
                if best.is_none_or(|(k, r, p, _)| {
                    key < k || (key == k && (rank > r || (rank == r && place > p)))
                }) {
                    best = Some((key, rank, place, listed));
                }
            };
            for index in 0..self.unit_count {
                let unit = &self.units[crate::map::index(index)];
                if unit.activation == 0 || unit.activation > first || unit.held || unit.leaving {
                    continue;
                }
                let key = crate::original::tile_of(self, unit, true).0;
                // Later units go first within a column. `CreatePlayers_0052f327` queues them
                // player by player from the world, each player's in the order made (a file's
                // table already stands so, a generated map's in the order the script placed
                // them), and a seat a person took places its units after every other's
                // (`crate::seated`).
                let rank = self.start_rank(unit.owner);
                offer(key, rank, u64::from(index) << 32 | u64::from(u32::MAX), Listed::Unit(index));
            }
            for (at, shot) in self.shots[..self.shot_count].iter().enumerate() {
                let Some(place) = loaded_place(made, shot.id, shot.activation, first) else {
                    continue;
                };
                let key = columns[at];
                offer(key, self.start_rank(shot.source.owner), place, Listed::Shot(at));
            }
            for (at, remains) in self.remains[..self.remains_count].iter().enumerate() {
                let Some(place) = loaded_place(made, remains.id, remains.activation, first) else {
                    continue;
                };
                let key = remains.tile.0;
                offer(key, self.start_rank(remains.owner), place, Listed::Remains(at));
            }
            let Some((_, _, _, listed)) = best else { break };
            let stamp = self.next_activation();
            match listed {
                Listed::Unit(index) => self.units[crate::map::index(index)].activation = stamp,
                Listed::Shot(at) => self.shots[at].activation = stamp,
                Listed::Remains(at) => self.remains[at].activation = stamp,
            }
            ordered += 1;
        }
        self.relink();
        self.shots[..self.shot_count].sort_unstable_by_key(|shot| shot.activation);
        self.remains[..self.remains_count].sort_unstable_by_key(|remains| remains.activation);
        assert!(ordered as usize <= total, "each unit once");
        assert!(self.list_holds(), "the list follows the new stamps");
    }

    /// The rank a unit of `owner`'s takes within a column of the start's list: its owner, after
    /// every other's for a seat a person took ([`World::order_start_list`]).
    fn start_rank(&self, owner: u8) -> u8 {
        let late = if self.replaced >> owner & 1 == 1 { SEATS } else { 0 };
        let rank = owner + late;
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(rank >= owner, "after its own place");
        rank
    }

    /// Takes unit `index` off the list.
    fn unlink(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.leaving && unit.activation != 0, "a listed unit asking to leave");
        assert!(unit.activation <= self.joined, "a flushed leaver has joined");
        if unit.behind != NONE {
            self.units[crate::map::index(unit.behind)].ahead = unit.ahead;
        }
        if unit.ahead == NONE {
            assert_eq!(self.active_back, index, "the last unit is the back");
            self.active_back = unit.behind;
        } else {
            self.units[crate::map::index(unit.ahead)].behind = unit.behind;
        }
        let gone = &mut self.units[crate::map::index(index)];
        // Its links go back to a new unit's: nothing reads them off the list, and a save keeps
        // only the stamps.
        (gone.activation, gone.behind, gone.ahead, gone.leaving) = (0, 0, 0, false);
        self.active_count -= 1;
        self.leaving_count -= 1;
    }

    /// Rebuilds the list's links and counts from the units' stamps, as a loaded save needs: each
    /// unit with a stamp goes in after the last with a smaller one.
    pub(crate) fn relink(&mut self) {
        (self.active_back, self.active_count, self.leaving_count) = (NONE, 0, 0);
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            if unit.activation == 0 {
                // Off the list, its links are 0, as a new unit's and a leaver's (`World::unlink`).
                let off = &mut self.units[crate::map::index(index)];
                (off.behind, off.ahead) = (0, 0);
                continue;
            }
            let (mut at, mut ahead) = (self.active_back, NONE);
            for _ in 0..self.unit_count {
                if at == NONE || self.units[crate::map::index(at)].activation <= unit.activation {
                    break;
                }
                (ahead, at) = (at, self.units[crate::map::index(at)].behind);
            }
            (
                self.units[crate::map::index(index)].behind,
                self.units[crate::map::index(index)].ahead,
            ) = (at, ahead);
            if at != NONE {
                self.units[crate::map::index(at)].ahead = index;
            }
            if ahead == NONE {
                self.active_back = index;
            } else {
                self.units[crate::map::index(ahead)].behind = index;
            }
            self.active_count += u32::from(unit.activation <= self.joined);
            self.leaving_count += u32::from(unit.leaving);
        }
        assert!(self.active_count <= self.unit_count, "each unit once");
        let back = self.active_back;
        assert!(back == NONE || self.units[crate::map::index(back)].ahead == NONE, "the back");
        assert!(self.leaving_count <= self.unit_count, "each unit once");
    }

    /// Whether unit `index` is on the active list this tick (joined, whether or not it asked to
    /// leave since).
    pub(crate) fn active(&self, index: u32) -> bool {
        let stamp = self.units[crate::map::index(index)].activation;
        assert!(stamp <= self.activations, "a stamp given out");
        assert!(self.joined <= self.activations, "only given stamps have joined");
        stamp != 0 && stamp <= self.joined
    }

    /// The units on the active list now, back to front, as indices.
    pub fn active_units(&self) -> ActiveUnits<'_, '_> {
        let mut at = self.active_back;
        // Skip the units still waiting to join.
        for _ in 0..self.unit_count {
            if at == NONE || self.active(at) {
                break;
            }
            at = self.units[crate::map::index(at)].behind;
        }
        assert!(at == NONE || self.active(at));
        assert!(self.active_count <= self.unit_count, "each unit once");
        ActiveUnits { world: self, at, left: self.unit_count }
    }

    /// Checks the list against the units' stamps, back to front: every listed unit stamped, no
    /// stamp above the one behind it ahead, links both ways, and every stamped unit listed.
    pub(crate) fn list_holds(&self) -> bool {
        let mut at = self.active_back;
        let (mut seen, mut stamp) = (0u32, u32::MAX);
        for _ in 0..=self.unit_count {
            if at == NONE {
                break;
            }
            let Some(unit) =
                self.units[..crate::map::index(self.unit_count)].get(crate::map::index(at))
            else {
                return false;
            };
            let ahead_ok = unit.ahead == NONE
                || self.units.get(crate::map::index(unit.ahead)).is_some_and(|u| u.behind == at);
            if unit.activation == 0 || unit.activation > stamp || !ahead_ok {
                return false;
            }
            (seen, stamp, at) = (seen + 1, unit.activation, unit.behind);
        }
        let listed = self.units().iter().filter(|u| u.activation != 0).count();
        assert!(seen <= self.unit_count, "the walk is bounded by the table");
        assert!(self.active_count <= self.unit_count, "each unit counted once");
        at == NONE && crate::map::index(seen) == listed && stamp > 0
    }
}

/// The active units, back to front (see [`World::active_units`]).
#[derive(Debug)]
pub struct ActiveUnits<'w, 'a> {
    world: &'w World<'a>,
    at: u32,
    left: u32,
}

impl Iterator for ActiveUnits<'_, '_> {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        if self.at == NONE || self.left == 0 {
            return None;
        }
        let index = self.at;
        self.at = self.world.units[crate::map::index(index)].behind;
        self.left -= 1;
        assert!(self.left < self.world.unit_count, "bounded by the table");
        assert!(self.world.active(index), "only joined units are listed this far forward");
        Some(index)
    }
}

/// What [`World::order_start_list_with`] stamps: a unit by its index, a shot or remains by its
/// place in its table.
#[derive(Clone, Copy)]
enum Listed {
    Unit(u32),
    Shot(usize),
    Remains(usize),
}

/// The place made of the loaded projectile `id`, stamped `activation`, among the units of the
/// start's list: after the units placed before it in the file and in the file's order among
/// projectiles (its stamp); `None` for one the file did not hold, or stamped since `first`.
fn loaded_place(made: &[(u32, u32)], id: u32, activation: u32, first: u32) -> Option<u64> {
    if activation == 0 || activation > first {
        return None;
    }
    let at = made.binary_search_by_key(&id, |(made_id, _)| *made_id).ok()?;
    let after = made[at].1;
    let place = u64::from(after) << 32 | u64::from(activation);
    assert!(activation < u32::MAX, "below a unit's own place");
    assert_eq!(made[at].0, id, "the projectile's own");
    Some(place)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Units join at the next tick's start in the order they were placed, and a unit that
    /// leaves and comes back goes to the back: the tick walks the back first. Checked on the
    /// list after each flush, against the stamps.
    #[test]
    fn a_returning_unit_goes_to_the_back() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        for x in [3.5, 5.5, 7.5] {
            world.spawn(1, 1, x, 3.5, None).unwrap();
        }
        assert_eq!(world.active_units().count(), 0, "nobody joins before a tick");
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [2, 1, 0], "back to front");
        world.request_leave(1);
        world.request_leave(1);
        assert_eq!(world.active_units().count(), 3, "the list holds until the next tick");
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [2, 0], "the leaver left");
        world.request_join(1);
        world.request_join(1);
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [1, 2, 0], "back at the back");
        assert_eq!(world.active_count, 3);
        assert!(world.list_holds());
    }

    /// A unit asking to join and to leave in one tick ends off the list, as the original joins
    /// before it leaves; one already on the list asking to join again keeps its place.
    #[test]
    fn joins_apply_before_leaves() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        world.request_leave(0);
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [1], "joined, then left");
        world.request_join(1);
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [1]);
        assert!(world.list_holds());
    }

    /// A unit killed with no body once its turn is over is deleted at that tick's end and off the
    /// list at the next flush, before anybody's turn (0061637d), as one killed before its turn is.
    #[test]
    fn a_deleted_unit_leaves_before_the_next_turns() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        for x in [3.5, 7.5] {
            world.spawn(1, 1, x, 3.5, None).unwrap();
        }
        world.step();
        world.remove_as(0, crate::units::Killed::Gone);
        assert_eq!(world.active_units().count(), 2, "listed until the flush");
        world.delete_queued();
        assert!(world.units()[0].deleted, "nothing was left of it");
        world.flush_activations();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [1], "gone before the turns");
        assert_eq!(world.active_count, 1, "and from the push scale's count");
        assert!(world.list_holds());
    }

    /// The list survives a save: links rebuilt from the stamps give the same order, and the
    /// two worlds run on to the same checksums.
    #[test]
    fn the_list_is_saved() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        for x in [3.5, 5.5, 7.5] {
            world.spawn(1, 1, x, 3.5, None).unwrap();
        }
        world.step();
        world.request_leave(0);
        world.step();
        world.request_join(0);
        world.request_leave(2);
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = Fixture::new();
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &world);
        for _ in 0..3 {
            world.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &world);
        }
        let order = world.active_units().collect::<Vec<_>>();
        assert_eq!(order, [0, 1], "the leaver left, the returner at the back");
        assert_eq!(loaded.active_units().collect::<Vec<_>>(), order);
    }

    /// An inert class's unit (`class+0x614`) placed on the map does not join, between ticks or
    /// at a tick's end (`EEPlayer::AddUnit` 005549d1), nor does the start's rebuild list it
    /// (00530989); its kill joins it at the back (`EEComplexUnit::Kill` 005ed43f), so that its
    /// body decays on the ticks the list gives it.
    #[test]
    fn inert_units_join_when_killed() {
        let mut fixture = Fixture::new();
        fixture.classes[1].inert = true;
        let mut world = fixture.world(1);
        world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        world.added.ticking = true;
        world.spawn(1, 1, 7.5, 3.5, None).unwrap();
        world.add_pending_units();
        world.added.ticking = false;
        world.order_start_list();
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [0], "only the live class");
        world.units[1].hit_points = 0;
        world.kill(1);
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [1, 0], "the killed at the back");
        assert!(!world.active(2), "the standing inert unit stays off");
        assert!(world.list_holds());
    }

    /// An inert unit whose body a file held never asked to join, for the load placed it standing:
    /// the start's rebuild (00530989) lists it all the same, by its hit points, and it goes on
    /// falling (seen in NeoEE: three wall pieces of a saved game sank on its first tick).
    #[test]
    fn a_loaded_inert_body_is_listed_at_the_start() {
        let mut fixture = Fixture::new();
        fixture.classes[1].inert = true;
        let mut world = fixture.world(1);
        for x in [3.5, 5.5] {
            world.spawn(1, 1, x, 3.5, None).unwrap();
        }
        let body = &mut world.units[1];
        (body.alive, body.hit_points) = (false, 0);
        (body.corpse, body.action) = (crate::death::BODY, crate::death::DYING);
        assert_eq!(world.units[1].activation, 0, "placed standing");
        world.order_start_list();
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [1], "the body alone");
        assert!(world.list_holds());
    }

    /// An inert unit made or rebuilt in a tick and killed in the same tick asks to join only at
    /// the tick's end, as its player adds it: `ActivateUnit` (00530896) refuses a unit with no
    /// id yet, and `AddUnit` (005549d1) takes an inert one whose hit points are gone. So it joins
    /// behind a unit that asked during the tick after the kill.
    #[test]
    fn an_inert_unit_killed_as_it_is_made_joins_at_the_ticks_end() {
        for rebuilt in [false, true] {
            let mut fixture = Fixture::new();
            (fixture.classes[1].inert, fixture.classes[2].inert) = (true, true);
            let mut world = fixture.world(2);
            world.spawn(1, 1, 5.5, 3.5, None).unwrap();
            world.added.ticking = true;
            let killed = if rebuilt {
                world.convert_units(1, 1, 2);
                0
            } else {
                world.spawn(1, 1, 7.5, 3.5, None).unwrap();
                1
            };
            world.units[killed].hit_points = 0;
            world.kill(u32::try_from(killed).unwrap());
            assert_eq!(world.units()[killed].activation, 0, "not at the kill: {rebuilt}");
            world.add_pending_units();
            world.added.ticking = false;
            assert_ne!(world.units()[killed].activation, 0, "as it is added: {rebuilt}");
            assert!(world.list_holds());
        }
    }

    /// Units made while a tick runs wait for its end, where every player in index order adds
    /// its own in the order it made them (`RTSPlayer::AddPendingUnits` 0055f8bb): player 2's
    /// unit, made first, joins after player 1's, so the walk, back to front, takes it first.
    /// Before the tick's end neither is asking; a unit placed between ticks asks at once.
    #[test]
    fn units_made_in_a_tick_join_grouped_by_player() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        world.spawn(1, 1, 7.5, 3.5, None).unwrap();
        assert_ne!(world.units()[0].activation, 0, "between ticks, at once");
        world.step();
        world.added.ticking = true;
        world.spawn(2, 1, 3.5, 3.5, None).unwrap();
        world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        assert!(world.units()[1..].iter().all(|u| u.activation == 0), "waiting");
        world.add_pending_units();
        world.added.ticking = false;
        assert!(world.units()[2].activation < world.units()[1].activation, "player 1 first");
        world.step();
        assert_eq!(world.active_units().collect::<Vec<_>>(), [1, 2, 0], "player 2's at the back");
        assert!(world.list_holds());
    }

    /// Projectiles launched while a tick runs wait at the back of the shots in flight, stamped
    /// `WAITING`, and are not walked; at the tick's end they take their stamps by owner, in
    /// index order, each owner's units and shots in the order made, and go back in stamp
    /// order.
    #[test]
    fn shots_made_in_a_tick_are_stamped_at_its_end() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        world.step();
        world.added.ticking = true;
        let launch = |world: &mut crate::world::World<'_>, owner: u8| {
            let activation = world.defer_shot(owner);
            let source = crate::shots::Source { owner, ..Default::default() };
            let at = world.shot_count;
            world.shots[at] = crate::shots::Shot { source, activation, ..Default::default() };
            world.shot_count += 1;
        };
        launch(&mut world, 2);
        world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        launch(&mut world, 1);
        assert!(world.shots[..2].iter().all(|s| s.activation == super::WAITING), "waiting");
        assert_eq!(world.stamped_shots(), 0, "none walked");
        world.add_pending_units();
        world.added.ticking = false;
        let (unit, shots) = (world.units()[0].activation, &world.shots[..2]);
        assert_eq!(shots[0].source.owner, 1, "player 1's shot, put first");
        assert_eq!(shots[0].activation, unit + 1, "after player 1's unit, made before it");
        assert_eq!(shots[1].activation, unit + 2, "then player 2's, though launched first");
        assert_eq!(world.stamped_shots(), 2, "all stamped");
    }
}
