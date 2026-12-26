//! A computer player's state from the original's saved game (`EEComputerPlayer::Load` 004321de
//! and the managers' loads it calls, then the repair pass `EEComputerPlayer` slot 8, 0043d8ed;
//! `notes/computer_players.md` 1.6).
//!
//! The scenario reader frames every field (`scenario::computer_fields`); this module takes those
//! the port's computer players keep, with the repair pass's fix-ups, and holds them until the
//! computer players first step, which hands them over ([`World::take_loaded_computer`]), as the
//! load's favourites are held (`computer::new_epoch`). The parts the port keeps in the world
//! (the research lists, the resource centers, the expansion timer, the AI toggles) go there at
//! once.
//!
//! What is taken, field by field:
//!
//! - `EEComputerPlayer::Load` (004321de): the first-think flag `+0xef5`, the hit flags `+0xef8`
//!   and `+0xef7`, the plan time `+0xedc` (absolute), the attack time `+0xed8` and the expansion
//!   time `+0xee8` (saved less the clock, the repair pass adds it back), the later-attack flag
//!   `+0xf05`, the fishing flag `+0xefa`, the AI toggles and the island time `+0xef0`
//!   (absolute).
//! - `LoadCivilizationManager_0046d4a7`: the first-update flag `+0x75`, the advance's wait on its
//!   buildings `+0x76`, the advance under way `+0x78`, the epoch timer `+0x58`, the retime mark
//!   `+0x79`, the counts' clock `+0x5c` and their request `+0x74`, activities 0, 4 and 9
//!   (`+0x7a`, `+0x7b`, `+0x7c`), the upgrade holds `+0x50` and `+0x54` (ids) and the timers
//!   `+0x64`, `+0x6c` and `+0x68` (saved less the clock). `RestoreAfterLoad_0046db0e` then adds
//!   the clock to the epoch timer unless it holds the "no epoch" mark (above 4,000,000,000),
//!   where it clears `+0x78` and sets `+0x79` instead, looks the holds up by id (a unit gone is
//!   none) and adds the clock to the three timers.
//! - The resource manager (`CivManagerLoadPart_0048c5b2`): its seven drop-site class lists
//!   (`+0x04`, made again by its first update and not kept by the port; the gatherer deques at
//!   `+0xa4` are not saved), the demand `+0x134` (slots 2 to 6 kept), the targets `+0x150` and
//!   activity 1 (`+0x188`).
//!   Its repair (`FUN_0048c977`) clears `+0x187`, so its first update lists the sites and arms
//!   the timers again (`computer::economy`); the unit manager's repair puts every citizen in
//!   list 0 and the resource manager's files each gatherer in its site's resource's list too
//!   ([`World::repair_loaded_gatherers`]).
//! - The build manager's queues and its timer `+0x144` (`EECPBuildManager::Load_00467d18`,
//!   rebased by `FUN_00468438`) and the unit manager's requests and activity 3
//!   (`EECPUnitManager::Load_0048f8d6`), as the port's one request list ([`with_requests`]).
//! - The research manager's candidates, queues, epoch and activity 2
//!   (`CivManagerLoadPart_00485d95`), the combat manager's activity 8 (`+0x62`,
//!   `LoadCombatManager_004708a1`) and the exploration manager's activity 7 (`+0x2d`) with its
//!   explorers (`+4`, `EECPExplorationManager::Load` 0047afa9).
//!
//! The resource centers, the personnel pool and the wall manager go to the world too
//! (`EECPResourceCenter::Load` 004887b3, rebuilt at the next think; `EECPPersonnel::Load`
//! 00482d0a; `CivManagerLoadPart_00499178`).
//!
//! The defense commander's own words (`LoadMilitaryAid_0047648f`, which `Save` 00477656 writes as
//! they stand and its repair 004766d8 leaves): its next look `+0x38`, activity 6 `+0x48`, the next
//! replenish `+0x3c` and the ships' next top-up `+0x40`. The bonzai timer `+0x44` is not in the
//! file and starts at the constructor's 0.
//!
//! The wonder target pending, the enemy winning by wonders and the next check's time (the combat
//! manager's `+0x60`, `+0x61` and the list at `+0x34`) and the cells its citizens were hit in
//! (the map at `+0x04`) go to the world ([`World::load_combat_marks`]), and so do the tasks a
//! scenario listed for the player ([`World::load_tasks`]).
//!
//! The attack groups with the requests they hold go to the world as well
//! (`computer::groups::load`), and the aid packages ([`World::load_aid`]); the explorers asked
//! for join the personnel's requests ([`World::load_explore_requests`]).
//!
//! Not taken, as no code of the original's reads them once loaded: the unit manager's class
//! pairs `+0x124` with their sum `+0x138`, the resource manager's seven bytes
//! `+0x180..+0x186` (only ever cleared: 0048a014, 0048c962, 0048d3a0), the exploration manager's
//! byte `+0x2c`, the combat manager's tasks at hostile targets (`+0x24`, `computer::tasks`) and
//! the wall manager's `+0x70`, `+0x74`, `+0x7c` and `+0x84` ([`World::loaded_walls`]). Nor the
//! tuning block's copies of the attributes, which the port reads from the attributes.

use super::{
    Computer, NO_REQUESTS, REQUESTS_MAX, Request, STOCKPILE_SLOTS, demand::DEMANDED, explore,
};
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::computer_fields::Computer as Saved;

/// A saved epoch timer above this is the "no epoch" mark (`RestoreAfterLoad_0046db0e`,
/// `cmp 0xee6b2800`).
pub(super) const NO_EPOCH_ABOVE: u32 = 0xee6b_2800;
/// Words one player's held state takes: the flags, nine timers, two holds, the targets, the
/// demand, the explorers' count and first ids, then the requests' count; the requests follow, two
/// words each, as many as wait, then the defense timers and the further explorers.
pub(super) const WORDS: usize = REQUESTS_AT + 1;
/// Where the explorers' words begin.
pub(super) const EXPLORERS_AT: usize = REQUESTS_AT - explore::EXPLORER_WORDS;
const REQUESTS_AT: usize = 1 + TIMERS + 2 + STOCKPILE_SLOTS + DEMANDED + explore::EXPLORER_WORDS;
const TIMERS: usize = 9;
/// The defense commander's timers: its next look, its next replenish and its ships' next top-up.
const DEFENSE_TIMERS: usize = 3;
/// Those timers in a held state saved before [`super::older::DEFENSE_VERSION`], which had none:
/// the look and the ships due, and the replenish not yet drawn.
const UNKEPT_DEFENSE: [u32; DEFENSE_TIMERS] = [0, u32::MAX, 0];
/// What a load counts of the groups: placed, their sub-groups placed and dropped, then why each
/// dropped one was (`computer::groups::load::Placed`).
pub(crate) const GROUP_COUNTS: usize = 3 + super::groups::load::WHYS;
const _: () = assert!(GROUP_COUNTS == 13, "`original::Loaded::groups`");
/// The stockpile slot the demand's first word is for (food).
const FOOD: usize = 2;
const _: () = assert!(FOOD + DEMANDED == STOCKPILE_SLOTS, "the demand runs to the last slot");

/// What a computer player's record in an original saved game gives the port's computer player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Loaded {
    thought: bool,
    hit_building: bool,
    hit_citizen: bool,
    attacked_once: bool,
    updated: bool,
    waiting: bool,
    advancing: bool,
    counted: bool,
    retime: bool,
    activities: u16,
    /// The plan, attack, island, epoch, counts, houses, town, capitol and build timers, in that
    /// order.
    timers: [u32; TIMERS],
    /// The defense commander's look, replenish and ships timers, absolute as the file has them.
    defense: [u32; DEFENSE_TIMERS],
    town: Option<u32>,
    capitol: Option<u32>,
    targets: [u32; STOCKPILE_SLOTS],
    demand: [i32; DEMANDED],
    explorers: explore::Explorers,
    /// The build manager's queues and the unit manager's requests, in the port's one list.
    requests: [Request; REQUESTS_MAX],
    request_count: u16,
}

impl Default for Loaded {
    /// Nothing held: no flag, no timer, no request.
    fn default() -> Loaded {
        Loaded {
            thought: false,
            hit_building: false,
            hit_citizen: false,
            attacked_once: false,
            updated: false,
            waiting: false,
            advancing: false,
            counted: false,
            retime: false,
            activities: 0,
            timers: [0; TIMERS],
            defense: UNKEPT_DEFENSE,
            town: None,
            capitol: None,
            targets: [0; STOCKPILE_SLOTS],
            demand: [0; DEMANDED],
            explorers: explore::Explorers::default(),
            requests: NO_REQUESTS,
            request_count: 0,
        }
    }
}

/// The flags' bits in the first word, in [`Loaded`]'s order; the activities above them.
const FLAG_COUNT: u32 = 9;
const ACTIVITIES_SHIFT: u32 = 16;

impl Loaded {
    /// The explorers the file lists, which a unit the load strands leaves.
    pub(super) fn explorers(&mut self) -> &mut explore::Explorers {
        assert!(self.explorers.units().len() <= explore::EXPLORERS_MAX, "a bounded list");
        &mut self.explorers
    }

    /// The state a saved record gives at game time `now` (the repair pass's clock), before the
    /// holds are looked up; `world` judges the requests' classes.
    pub(super) fn from_saved(saved: &Saved<'_>, now: u32, world: &World<'_>) -> Loaded {
        let civilization = &saved.civilization;
        let (flags_e, flags_f) = (civilization.flags_e, civilization.flags_f);
        // `+0x58`: rebased unless it holds the "no epoch" mark, which asks for a new time.
        let saved_epoch = civilization.word_e;
        let no_epoch = saved_epoch > NO_EPOCH_ABOVE;
        let epoch_ms = if no_epoch { saved_epoch } else { saved_epoch.wrapping_add(now) };
        let activity = |on: u8, bit: u16| if on != 0 { 1u16 << bit } else { 0 };
        let activities = activity(flags_f[1], 0)
            | activity(civilization.flags_a[8], 1)
            | activity(civilization.flag_c, 2)
            | activity(civilization.flag_d, 3)
            | activity(flags_f[2], 4)
            | activity(saved.combat.aid_flag, 6)
            | activity(saved.exploration_flags[1], 7)
            | activity(saved.combat.flags[1], 8)
            | activity(civilization.flag_h, 9);
        let mut demand = [0i32; DEMANDED];
        demand.copy_from_slice(&civilization.signed_a[FOOD..]);
        let mut explorers = explore::Explorers::default();
        // As many as there is room for: a file with more is refused (`crate::load_room`).
        saved.explored.iter().for_each(|id| explorers.push(id));
        let loaded = Loaded {
            thought: saved.flags[3] != 0,
            hit_building: saved.flags[1] != 0,
            hit_citizen: saved.flags[2] != 0,
            attacked_once: saved.closing_flag != 0,
            updated: flags_e[0] != 0,
            waiting: flags_e[1] != 0,
            advancing: flags_e[3] != 0 && !no_epoch,
            counted: flags_f[0] != 0,
            retime: civilization.flag_e != 0 || no_epoch,
            activities,
            timers: [
                saved.word_edc,
                saved.word_ed8.wrapping_add(now),
                saved.closing[ISLAND_WORD],
                epoch_ms,
                civilization.word_f,
                civilization.words_f[2].wrapping_add(now),
                civilization.words_f[1].wrapping_add(now),
                civilization.words_h[1].wrapping_add(now),
                civilization.place_word.wrapping_add(now),
            ],
            defense: [saved.combat.aid_word, saved.combat.aid_tail, saved.combat.aid_last],
            town: hold(civilization.words_f[0]),
            capitol: hold(civilization.words_h[0]),
            targets: civilization.words_a,
            demand,
            explorers,
            requests: NO_REQUESTS,
            request_count: 0,
        };
        let loaded = with_requests(loaded, civilization, world);
        assert_eq!(loaded.explorers, explorers, "the file's");
        assert!(!(no_epoch && loaded.advancing), "the mark ends an advance");
        loaded
    }

    /// Its fields as words, for the save and the checksum.
    fn words(&self) -> [u32; WORDS] {
        let mut words = [0u32; WORDS];
        let flags = [
            self.thought,
            self.hit_building,
            self.hit_citizen,
            self.attacked_once,
            self.updated,
            self.waiting,
            self.advancing,
            self.counted,
            self.retime,
        ];
        let bits = flags.iter().rev().fold(0u32, |bits, flag| bits << 1 | u32::from(*flag));
        words[0] = bits | u32::from(self.activities) << ACTIVITIES_SHIFT;
        words[1..=TIMERS].copy_from_slice(&self.timers);
        words[TIMERS + 1] = self.town.unwrap_or(u32::MAX);
        words[TIMERS + 2] = self.capitol.unwrap_or(u32::MAX);
        let targets_at = TIMERS + 3;
        let demand_at = targets_at + STOCKPILE_SLOTS;
        words[targets_at..demand_at].copy_from_slice(&self.targets);
        for (word, demand) in words[demand_at..].iter_mut().zip(self.demand) {
            *word = u32::from_ne_bytes(demand.to_ne_bytes());
        }
        let explorers_at = demand_at + DEMANDED;
        words[explorers_at..REQUESTS_AT].copy_from_slice(&self.explorers.words());
        words[REQUESTS_AT] = u32::from(self.request_count);
        assert!(bits >> FLAG_COUNT == 0, "nine flags");
        assert_eq!(explorers_at + explore::EXPLORER_WORDS, REQUESTS_AT, "every word placed");
        words
    }

    /// Hands `visit` its words, then its requests', two each, then the defense timers and the
    /// explorers past the fixed words'.
    fn visit(&self, visit: &mut dyn FnMut(u32)) {
        self.words().into_iter().for_each(&mut *visit);
        for request in &self.requests[..usize::from(self.request_count)] {
            visit(request.word());
            visit(request.spot_word());
        }
        self.defense.into_iter().chain(self.explorers.further().iter().copied()).for_each(visit);
        assert!(usize::from(self.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(self.activities >> 10 == 0, "ten activities");
    }

    /// The state from the words [`Loaded::visit`] gives, read by `next`; `None` for a flag, an
    /// activity or a count no load makes, or words that run out. An `older` save's has no
    /// defense timers. It is read into `self`, as [`Computer::read`] is.
    fn read(&mut self, next: &mut dyn FnMut() -> Option<u32>, older: bool) -> Option<()> {
        let mut words = [0u32; WORDS];
        for word in &mut words {
            *word = next()?;
        }
        let bits = words[0] & 0xffff;
        let activities = u16::try_from(words[0] >> ACTIVITIES_SHIFT).expect("shifted");
        let explorers_at = TIMERS + 3 + STOCKPILE_SLOTS + DEMANDED;
        if bits >> FLAG_COUNT != 0 || activities >> 10 != 0 || activities >> 5 & 1 != 0 {
            return None;
        }
        let request_count = Computer::read_requests(words[REQUESTS_AT], next, &mut self.requests)?;
        let mut defense = UNKEPT_DEFENSE;
        if !older {
            for timer in &mut defense {
                *timer = next()?;
            }
        }
        let explorers = explore::Explorers::read(&words[explorers_at..REQUESTS_AT], next)?;
        let flag = |bit: u32| bits >> bit & 1 == 1;
        let hold = |word: u32| (word != u32::MAX).then_some(word);
        let targets_at = TIMERS + 3;
        let demand_at = targets_at + STOCKPILE_SLOTS;
        let mut demand = [0i32; DEMANDED];
        for (value, word) in demand.iter_mut().zip(&words[demand_at..]) {
            *value = i32::from_ne_bytes(word.to_ne_bytes());
        }
        /// Sets every field named; one left out does not compile.
        macro_rules! set_all {
            ($($field:ident: $value:expr),+ $(,)?) => {{
                let Loaded { requests: _, $($field: _),+ } = self;
                $(self.$field = $value;)+
            }};
        }
        set_all! {
            thought: flag(0),
            hit_building: flag(1),
            hit_citizen: flag(2),
            attacked_once: flag(3),
            updated: flag(4),
            waiting: flag(5),
            advancing: flag(6),
            counted: flag(7),
            retime: flag(8),
            activities: activities,
            timers: words[1..=TIMERS].try_into().expect("the timers' words"),
            defense: defense,
            town: hold(words[TIMERS + 1]),
            capitol: hold(words[TIMERS + 2]),
            targets: words[targets_at..demand_at].try_into().expect("the targets' words"),
            demand: demand,
            explorers: explorers,
            request_count: request_count,
        }
        assert_eq!(self.words()[..], words[..], "the same words back");
        assert_eq!(self.explorers, explorers, "the same explorers");
        Some(())
    }

    /// Puts the held state over a fresh computer player, as the original's load leaves its
    /// fields over the constructor's.
    pub(super) fn apply(&self, computer: &mut Computer) {
        let [plan, attack, island, epoch, counts, houses, town_ms, capitol_ms, build] = self.timers;
        (computer.thought, computer.attacked_once) = (self.thought, self.attacked_once);
        (computer.hit_building, computer.hit_citizen) = (self.hit_building, self.hit_citizen);
        (computer.updated, computer.waiting) = (self.updated, self.waiting);
        (computer.advancing, computer.counted) = (self.advancing, self.counted);
        // Before the first update (`+0x75` clear) the port's first-update branch times the epoch
        // for the constructor's `+0x79` (`computer::economy`), which the file still holds then:
        // the mark is that branch's, so it is not set twice.
        computer.retime = self.retime && self.updated;
        // The file holds `+0xef6` clear, whatever it was (0043ded9), so the first think times the
        // plan again.
        computer.replan = true;
        computer.activities = self.activities;
        (computer.plan_ms, computer.attack_ms, computer.island_ms) = (plan, attack, island);
        (computer.epoch_ms, computer.counts_ms, computer.houses_ms) = (epoch, counts, houses);
        computer.upgrades.town_ms = town_ms;
        computer.upgrades.capitol_ms = capitol_ms;
        (computer.upgrades.town, computer.upgrades.capitol) = (self.town, self.capitol);
        computer.targets = self.targets;
        computer.demand = self.demand;
        (computer.requests, computer.request_count) = (self.requests, self.request_count);
        computer.build_ms = build;
        (computer.defense_ms, computer.replenish_ms) = (self.defense[0], self.defense[1]);
        computer.ships_ms = self.defense[2];
        computer.explorers = self.explorers;
        assert_eq!(computer.activities, self.activities, "the file's activities");
        assert_eq!(computer.explorers.units(), self.explorers.units(), "the file's explorers");
    }
}

/// The tech id a class with no tech holds (`class+0x4e0`'s stand-in in
/// `EECPUnitManager::Load_0048f8d6`).
const NO_TECH: i32 = 100_000;
/// The most sub-groups the packages a load drops release.
const RELEASED_MAX: usize = super::aid::PACKAGES_MAX * super::aid::PACKAGE_IDS_MAX;
/// The unit manager's load keeps a request asking for fewer than this.
const COUNT_LIMIT: u32 = 300;

/// The build manager's fourteen queues (`EECPBuildManager::Load_00467d18`: each entry a type
/// then its tile, `FUN_00417198`, which `computer_fields` frames as a spot's tile and word) and
/// the unit manager's fourteen request lists (`EECPUnitManager::Load_0048f8d6`: a type, a
/// count, the area and the town; kept when the type is a class with a tech and the count under
/// 300), epoch by epoch, into the port's one request list (`computer::build`): the buildings
/// first, then the units, which keeps each queue's and each list's order. Nothing joins the
/// demand: the file's demand is its own. A building stays in the queue it was in, whatever its
/// type's own is (`EECPBuildManager::Load` 00467d18): the campaigns' files still ask for the old
/// Palisade walls, a type the table no longer has, and each stands in turn before what can be
/// built. A unit of a type nothing makes is not kept; a request past [`REQUESTS_MAX`] stops the
/// load (`crate::load_room` refuses such a file).
fn with_requests(
    mut loaded: Loaded,
    civilization: &scenario::computer_fields::CivilizationManager<'_>,
    world: &World<'_>,
) -> Loaded {
    let mut count = 0usize;
    let mut file = |request: Request| {
        crate::room::push("requests of a file", &mut loaded.requests, &mut count, request);
    };
    let known = |class: &u16| usize::from(*class) < world.rules.classes.len();
    for (queue, epoch) in civilization.places.iter().zip(0u8..) {
        for entry in queue.iter() {
            let ([class, x], y) = (entry.tile, entry.word);
            let Some(class) = u16::try_from(class).ok().filter(known) else { continue };
            let own = super::build::class_epoch(world, class) == Some(epoch);
            let spot = match (u16::try_from(x), u16::try_from(y)) {
                (Ok(x), Ok(y)) => (x, y),
                _ => (0, 0),
            };
            let list = if own { 0 } else { epoch + 1 };
            assert!(list <= crate::techs::EPOCH_COUNT, "the file has a queue an epoch");
            file(Request { class, count: 1, building: true, spot, list });
        }
    }
    for list in &civilization.classes {
        for entry in list.iter() {
            let kind = usize::try_from(entry.class).ok().and_then(|c| world.rules.classes.get(c));
            let made = kind.is_some_and(|k| k.present && k.tech_id != NO_TECH);
            let Some(class) = u16::try_from(entry.class).ok().filter(|_| made) else { continue };
            if entry.word >= COUNT_LIMIT {
                continue;
            }
            let asked = u16::try_from(entry.word).expect("under the limit");
            let town = super::build::town_word(u32::try_from(entry.signed).unwrap_or(0));
            file(Request {
                class,
                count: asked,
                building: false,
                spot: (town, entry.half),
                list: 0,
            });
        }
    }
    loaded.request_count = u16::try_from(count).expect("bounded");
    assert!(usize::from(loaded.request_count) <= REQUESTS_MAX, "a bounded list");
    assert!(loaded.requests[count..].iter().all(|r| *r == Request::default()), "none past it");
    loaded
}

impl World<'_> {
    /// The explorers asked for (`+0x18`, `EECPExplorationManager::Load` 0047afa9): the personnel
    /// requests by id, which its repair looks up (`RepairPointers` 0047b157, a request not found
    /// dropped): each one's first slot (its class, and the unit in it, a body too, or -1 for
    /// none), its place in the personnel's list and when it lapses (`+0x34`). The personnel's
    /// repair (`RepairPointers` 004820f0) erases a slot whose unit the save lacks, and the
    /// explorers' next update (0047b395) drops a request with no slot: it is not kept here. So
    /// does the personnel's own (0048379f) one whose unit an earlier request holds.
    /// One for a class no kind takes is not kept **[port]**; a file with more than there is room
    /// for is refused (`crate::load_room`).
    pub(super) fn load_explore_requests(&mut self, slot: u8, saved: &Saved<'_>) {
        let mut count = 0usize;
        for id in saved.exploration_list.iter() {
            let key = i32::from_ne_bytes(id.to_ne_bytes());
            let found =
                (0u16..).zip(saved.combat.requests.iter()).find(|(_, request)| request.key == key);
            let Some((sequence, request)) = found else { continue };
            let Some(item) = request.items.iter().next() else { continue };
            let [unit, class, _] = item.words;
            let Some(class) = u16::try_from(class).ok().filter(|c| *c != 0) else { continue };
            if explore::kind_of(self, class).is_none() {
                continue;
            }
            if unit != u32::MAX && !self.found_by_id(unit) {
                continue;
            }
            let mut earlier = saved.combat.requests.iter().take(usize::from(sequence));
            if unit != u32::MAX && earlier.any(|r| r.items.iter().any(|i| i.words[0] == unit)) {
                continue;
            }
            let unit = if unit == u32::MAX { 0 } else { unit };
            let until_ms = request.tail[1];
            let asked = super::personnel::ExploreRequest { class, sequence, unit, until_ms };
            let pool = &mut self.personnel[usize::from(slot)];
            assert!(pool.ask_explorer(asked), "a file with more is refused");
            count += 1;
        }
        assert!(count <= super::personnel::EXPLORE_REQUESTS_LOADED_MAX, "a bounded list");
        assert!(slot != 0, "the world explores nothing");
    }
}

/// Citizens one player's repair looks at (port-only bound: twice what its lists can hold).
const CITIZENS_MAX: usize = 2 * super::gatherers::LISTED_MAX;

impl super::Computers<'_> {
    /// Puts each held state over its fresh computer player as the first step starts them;
    /// returns a bit per player that had one.
    pub(super) fn hand_over_loaded(world: &mut World<'_>) -> u32 {
        let mut handed = 0u32;
        for slot in 1..PLAYER_COUNT_MAX {
            let held = world.take_loaded_computer(slot);
            if let (Some(computer), Some(held)) =
                (world.computer_state.players[slot].as_mut(), held)
            {
                held.apply(computer);
                handed |= 1 << slot;
                // The population target `+0xccc` is not in the file: it is the constructor's 0
                // until the player's first think, so a unit it finishes before then waits its five
                // seconds (`UpdateProduction_00624df8`, slot 31). An inactive player's slot 31
                // works it out by itself: its own cap stands for it **[port]**.
                let player = u8::try_from(slot).expect("a player slot");
                if world.ai_toggle(player, crate::world::AI_ACTIVE) {
                    world.set_population_target(player, Some(0));
                }
            }
        }
        assert!(world.computer_state.loaded.iter().all(Option::is_none), "every one taken");
        assert!(handed & 1 == 0, "the world is no computer player");
        handed
    }

    /// The gatherer lists' repair for each player in `players` (a bit each), once the unit
    /// managers' records are built ([`World::repair_loaded_gatherers`]).
    #[inline(never)]
    pub(super) fn repair_loaded(&self, world: &mut World<'_>, players: u32) {
        for player in (1u8..).take(PLAYER_COUNT_MAX - 1) {
            if players >> player & 1 == 0 {
                continue;
            }
            let mut citizens = [0u32; CITIZENS_MAX];
            let mut count = 0;
            for unit in self.filed_citizens(world, player) {
                crate::room::push("citizens of a player", &mut citizens, &mut count, unit.id);
            }
            world.repair_loaded_gatherers(player, &citizens[..count]);
            // `+0xf04`: the resource centers the file gave are rebuilt at the player's next think
            // (`Computers::rebuild_centers`), as the repair pass marks every one.
            world.computer_state.rebuild[usize::from(player)] = true;
            // The drop-off distance the hooks measure with, which the port keeps with the centers:
            // this player's own, as its file gives it (`+0xe10`, `computer::file_tuning`).
            let distance = self.tuned(world, player).drop_distance();
            let distance = u8::try_from(distance).expect("a bounded distance");
            world.centers[usize::from(player)].distance = distance;
        }
        assert!(players & 1 == 0, "the world is no computer player");
        assert!(world.computer_state.loaded.iter().all(Option::is_none), "handed over");
    }
}

/// The closing word that holds the island time `+0xef0` (the 29th of 32, after the sea and air
/// favourites: `EEComputerPlayer::Save` 0043ded9).
const ISLAND_WORD: usize = 28;
const _: () = assert!(ISLAND_WORD < 32, "a closing word");

/// A saved hold: an id, or -1 for none.
fn hold(word: u32) -> Option<u32> {
    let id = (word != u32::MAX).then_some(word);
    assert!(id.is_none_or(|id| id != u32::MAX), "an id");
    id
}

/// Hands `visit` every slot's held state in words, a presence word before each, for the save
/// and the checksum.
pub(crate) fn visit_loaded(
    loaded: &[Option<Loaded>; PLAYER_COUNT_MAX],
    visit: &mut dyn FnMut(u32),
) {
    for slot in loaded {
        visit(u32::from(slot.is_some()));
        if let Some(held) = slot {
            held.visit(visit);
        }
    }
    assert!(loaded[0].is_none(), "the world is no computer player");
    assert!(!loaded.is_empty(), "a slot a player");
}

/// How many words [`visit_loaded`] gives.
pub(crate) fn loaded_word_count(loaded: &[Option<Loaded>; PLAYER_COUNT_MAX]) -> usize {
    let further = |h: &Loaded| 2 * usize::from(h.request_count) + h.explorers.further().len();
    let held = loaded.iter().flatten();
    let own: usize = held.map(|h| WORDS + DEFENSE_TIMERS + further(h)).sum();
    assert!(loaded[0].is_none(), "the world is no computer player");
    let most = WORDS + 2 * REQUESTS_MAX + DEFENSE_TIMERS + explore::EXPLORERS_MAX;
    assert!(own <= PLAYER_COUNT_MAX * most, "bounded");
    PLAYER_COUNT_MAX + own
}

/// Every slot's held state.
pub(crate) type Held = [Option<Loaded>; PLAYER_COUNT_MAX];

/// Reads the words [`visit_loaded`] gives from `next` into `into`, or only checks them without
/// it: a bit a slot that holds a state, or `None` for a presence word or a state no load makes,
/// state in the world's own slot, or words that run out. A save `older` than
/// [`super::older::DEFENSE_VERSION`] holds no defense timers.
pub(crate) fn read_loaded(
    next: &mut dyn FnMut() -> Option<u32>,
    older: bool,
    mut into: Option<&mut Held>,
) -> Option<u32> {
    let mut present = 0u32;
    for slot in 0..PLAYER_COUNT_MAX {
        let into = into.as_deref_mut().map(|held| &mut held[slot]);
        present |= u32::from(read_slot(next, older, into)?) << slot;
    }
    if present & 1 == 1 {
        return None;
    }
    let kept = into.map(|held| held.iter().filter(|state| state.is_some()).count());
    assert!(kept.is_none_or(|kept| kept == present.count_ones() as usize), "each state read");
    Some(present)
}

/// One slot's presence word and state, read in place in `into`; whether there is one.
fn read_slot(
    next: &mut dyn FnMut() -> Option<u32>,
    older: bool,
    into: Option<&mut Option<Loaded>>,
) -> Option<bool> {
    let present = match next()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    match into {
        Some(into) if present => into.insert(Loaded::default()).read(next, older)?,
        Some(into) => *into = None,
        None if present => check_slot(next, older)?,
        None => {}
    }
    Some(present)
}

/// Reads one state's words only to check them. Apart, so that the one copy this takes is on the
/// stack for no longer.
#[inline(never)]
fn check_slot(next: &mut dyn FnMut() -> Option<u32>, older: bool) -> Option<()> {
    let mut checked = Loaded::default();
    checked.read(next, older)?;
    assert!(usize::from(checked.request_count) <= REQUESTS_MAX, "a bounded list");
    Some(())
}

impl World<'_> {
    /// Each computer player's state from the players chunk `chunk` of an original saved game,
    /// once every unit is placed (the repair pass looks the holds up by id): what the port
    /// keeps in the world at once, the rest held for the computer players' first step. A
    /// player whose record is not a computer player's, who is not in the game, or whose seat a
    /// person takes (`crate::seated`: the copy that replaces it keeps no AI) is passed over.
    pub(crate) fn load_computers(
        &mut self,
        chunk: &scenario::players_fields::Chunk<'_>,
    ) -> (u32, [u32; GROUP_COUNTS]) {
        let now = self.now_milliseconds();
        let mut loaded = 0u32;
        let mut groups = [0u32; GROUP_COUNTS];
        for (slot, player) in (0u8..).zip(chunk.players.iter()) {
            let Some(saved) = player.computer.as_ref() else { continue };
            if slot == 0 || usize::from(slot) >= PLAYER_COUNT_MAX || self.player(slot).is_none() {
                continue;
            }
            if self.seated >> slot & 1 == 1 {
                continue;
            }
            let mut held = Loaded::from_saved(saved, now, self);
            self.find_holds(&mut held);
            self.computer_state.loaded[usize::from(slot)] = Some(held);
            self.load_resource_manager(slot, saved, now);
            self.load_toggles(slot, saved);
            self.research[usize::from(slot)] = self.loaded_research(saved);
            self.walls[usize::from(slot)] = self.loaded_walls(saved, now);
            // The personnel's pool (`EECPPersonnel::Load` 00482d0a's multimap) and the combat
            // manager's sub-group counter (`+0x5c`, `LoadCombatManager_004708a1`).
            let combat = &saved.combat;
            self.personnel[usize::from(slot)] =
                super::personnel::Pool::loaded(combat.pairs.iter(), combat.words[1]);
            // The units no group took (`+0x1c`, the load's last list), which the restart offers
            // again (`computer_restart`) and the record writes back: of any length, its dead
            // left out where they do not fit ([`World::pend`]).
            for id in combat.personnel.iter().filter(|id| *id != 0) {
                self.pend(slot, id);
            }
            // The attack groups and the requests their sub-groups hold (`computer::groups::load`).
            let placed = self.load_groups(slot, combat);
            self.load_explore_requests(slot, saved);
            self.load_aid(slot, combat);
            self.load_combat_marks(slot, combat);
            self.load_tasks(slot, &combat.tasks);
            groups[0] += placed.groups;
            groups[1] += placed.subs;
            groups[2] += placed.dropped;
            for (total, count) in groups[3..].iter_mut().zip(placed.why) {
                *total += count;
            }
            loaded += 1;
        }
        assert!(self.computer_state.loaded[0].is_none(), "the world is no computer player");
        assert!(loaded as usize <= PLAYER_COUNT_MAX, "a player a slot");
        (loaded, groups)
    }

    /// The parts kept in the world: the gatherer lists empty, as the save has none (the deques
    /// at `+0xa4` are not written; the seven lists `CivManagerLoadPart_0048c5b2` reads go to
    /// `+0x04`, `0x10` apart: the drop-site classes by resource type, which its first update
    /// lists again, 0048d2b9, and the port does not keep), the fishing flag (`+0xefa`), the
    /// resource centers and the expansion time (`+0xee8`, rebased). The lists' first update is
    /// still to run (`+0x187` cleared): the repair fills them ([`World::repair_loaded_gatherers`]).
    fn load_resource_manager(&mut self, slot: u8, saved: &Saved<'_>, now: u32) {
        let mut gatherers = super::gatherers::Gatherers::default();
        gatherers.fishing = saved.tuning.byte_efa != 0;
        self.gatherers[usize::from(slot)] = gatherers;
        let mut centers = self.loaded_centers(saved);
        centers.expansion_ms = saved.tuning.tail[EXPANSION_WORD].wrapping_add(now);
        self.centers[usize::from(slot)] = centers;
        assert!(!self.gatherers[usize::from(slot)].built, "its first update to come");
        assert!(slot != 0, "the world gathers nothing");
    }

    /// The resource centers as the file lists them (`EECPResourceCenter::Load` 004887b3, a
    /// count then each center): its sites by id (`+0x08`; the save writes those whose `+0x2b`
    /// is set), the drop site's id (`+0x14`, -1 for none) and the enabled byte (`+0x18`). A
    /// site keeps its resource type with it, as the port's centers do (`computer::centers`),
    /// 0xff for one no longer in the world. The drop-off distance is set at
    /// the first step, and the next think rebuilds them (`Computers::rebuild_centers`). A file
    /// with more of either than fit is refused (`crate::load_room`).
    pub(super) fn loaded_centers(&self, saved: &Saved<'_>) -> super::centers::Centers {
        use super::centers::{CENTERS_MAX, Center, Centers};
        let mut centers = Centers::default();
        for saved_center in saved.groups.iter() {
            let mut center = Center {
                drop: hold(saved_center.word).unwrap_or(0),
                enabled: saved_center.flag != 0,
                ..Center::default()
            };
            for id in saved_center.units.iter().filter(|id| id >> 24 == 0) {
                let kind = self.unit(id).map_or(i32::from(u8::MAX), |u| self.resource_type_of(u));
                assert!(center.push(id, kind), "a file with more sites is refused");
            }
            assert!(centers.push(center), "a file with more centers is refused");
        }
        assert!(usize::from(centers.count) <= CENTERS_MAX, "a bounded list");
        assert!(centers.distance == 0, "set at the first step");
        centers
    }

    /// The research manager's lists (`CivManagerLoadPart_00485d95`): the candidates in their
    /// shuffled order (the vector at `+0x04`, which the rebuild `FUN_00485c17` fills and the
    /// save `FUN_00486808` writes first), then the fourteen
    /// epochs' queues (`+0x18`, `0x10` apart), each a tech kept when it is in the tree and makes
    /// no object (the node's `+0x7c`), into the port's candidates and its one queue walked by
    /// epoch; and the epoch they were built for (`+0x114`, -1 unbuilt). Its timer `+0x110` is
    /// not taken: the first update after a load arms it again (`+0x118`, which is not saved,
    /// `Update` 00486a74). A file with more of
    /// either than fit is refused (`crate::load_room`).
    pub(super) fn loaded_research(&self, saved: &Saved<'_>) -> super::research::Research {
        use super::research::{CANDIDATES_MAX, QUEUED_MAX, Research, UNBUILT};
        let civilization = &saved.civilization;
        let techs = self.rules.techs;
        let position = |id: i32| {
            let at = techs.binary_search_by_key(&id, |t| t.id).ok()?;
            u16::try_from(at).ok().filter(|_| techs[at].object < 0)
        };
        let mut research = Research::default();
        for at in civilization.list_c.iter().filter_map(position) {
            let held = usize::from(research.count);
            research.candidates[crate::room::place("a file's techs", held, CANDIDATES_MAX)] = at;
            research.count += 1;
        }
        for queue in &civilization.lists_c {
            for at in queue.iter().filter_map(position) {
                let held = usize::from(research.queued);
                research.queue[crate::room::place("a file's techs queued", held, QUEUED_MAX)] = at;
                research.queued += 1;
            }
        }
        let epoch = u8::try_from(civilization.signed_c).ok();
        research.epoch = epoch.filter(|e| *e < crate::techs::EPOCH_COUNT).unwrap_or(UNBUILT);
        assert!(usize::from(research.count) <= CANDIDATES_MAX, "a bounded list");
        assert!(usize::from(research.queued) <= QUEUED_MAX, "a bounded queue");
        research
    }

    /// The buildings held to be filled (`+0x50`, `+0x54`), looked up as the civilization
    /// manager's repair does (0046dbd4 to 0046dc3c): one the save has no unit for is none, and
    /// one destroyed stays held, for the next upgrade timer to let its citizens go (0046e5c3).
    fn find_holds(&self, held: &mut Loaded) {
        held.town = held.town.filter(|id| self.found_by_id(*id));
        held.capitol = held.capitol.filter(|id| self.found_by_id(*id));
        assert!(held.town.is_none_or(|id| self.unit(id).is_some()), "in the table");
        assert!(held.capitol.is_none_or(|id| self.unit(id).is_some()), "in the table");
    }

    /// Whether the repair after a load finds unit `id` (`LookUpObjectById_0053b889`): any unit on
    /// its player's list, a body that waits for its deletion too.
    fn found_by_id(&self, id: u32) -> bool {
        let found = self.unit(id).is_some_and(|unit| !unit.deleted);
        assert!(!found || self.index_of(id).is_some(), "in the table");
        assert!(!found || id != u32::MAX, "an id no unit has");
        found
    }

    /// The wall manager's part (`CivManagerLoadPart_00499178`, the destinations read in the
    /// disassembly at 004991e2..00499272) with its repair (`FUN_004998a7`): the pairs of a
    /// building and a hostile player (`+0x04`), kept when the save holds the building and the player
    /// is one; the pieces still to build (`+0x14`), by id, kept when the save holds the unit,
    /// both looked up by id alone ([`World::found_by_id`]); the last
    /// gate's tile (`+0x44`), the line laid (`+0x60`, `+0x68`) and the timer `+0x78`, saved less
    /// the clock and rebased. The floats `+0x70` and `+0x74` and the word
    /// `+0x7c` are not kept, as only the constructor, the load and the save touch them; nor the
    /// byte `+0x84`, set only while `BuildWallLine` runs (00497d5d to 00497dba) and so 0 in every
    /// save **[sure]**. A file with more of either than fit is refused
    /// (`crate::load_room`).
    pub(super) fn loaded_walls(&self, saved: &Saved<'_>, now: u32) -> super::walls::Walls {
        use super::walls::{PAIRS_MAX, PIECES_MAX, Pair, Walls};
        let civilization = &saved.civilization;
        let tile =
            |[x, y]: [i32; 2]| (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
        let mut walls = Walls {
            next_ms: civilization.tail_g.wrapping_add(now),
            gate: tile(civilization.tiles_g[0]),
            line: [tile(civilization.tiles_g[1]), tile(civilization.tiles_g[2])],
            ..Walls::default()
        };
        for [building, enemy] in civilization.pairs_g.iter() {
            let enemy = u8::try_from(enemy).ok().filter(|p| self.player(*p).is_some());
            if let Some(enemy) = enemy.filter(|_| self.found_by_id(building)) {
                let at = crate::room::place("a file's walls", walls.count.into(), PAIRS_MAX);
                walls.pairs[at] = Pair { building, enemy };
                walls.count += 1;
            }
        }
        for id in civilization.list_g.iter().filter(|id| self.found_by_id(*id)) {
            let held = usize::from(walls.piece_count);
            walls.pieces[crate::room::place("a file's wall pieces", held, PIECES_MAX)] = id;
            walls.piece_count += 1;
        }
        assert!(usize::from(walls.count) <= PAIRS_MAX, "a bounded list");
        assert!(usize::from(walls.piece_count) <= PIECES_MAX, "a bounded list");
        walls
    }

    /// The military aid packages (`LoadMilitaryAid_0047648f`, each present one by
    /// `LoadMilitaryAidPackage_00480d08`): the sub-groups sent (`+4`, by id, those the load
    /// kept), the town's tile (`+0x14`), the ally (`+0x20`), the threat (`+0x24`), the mode
    /// (`+0x2c`, 1 threatened), the re-send time (`+0x30`), the player defended against
    /// (`+0x38`), the expiry (`+0x34`) and the town's id (`+0x28`, read at 00480d08 as saved).
    /// The towns the load rebuilt took new ids past the file's counter (`crate::world_options`),
    /// so the repair (`EECPMilitaryAidPackage::ResolveAfterLoad_00481200`) gives each package the
    /// id of its ally's town nearest its tile (`FindNearestOwnTown` 0055691a, which takes the
    /// tile's own first). The players are repaired in slot order, each making its own towns and
    /// then repairing its packages (0043d8ed: 0055a091, 00471980), so an ally in a later slot has
    /// no town yet. The repair (004766d8) walks the packages from the last: one whose ally has no
    /// town is dropped, and one whose town has a package already gives that one its sub-groups,
    /// from its last, and goes too. A package that goes releases its own sub-groups as it is
    /// deleted (`ReleaseGroups` 00481248, from its destructor 0047a632), those it gave away among
    /// them: task mode 0, no task. A world whose towns are not listed keeps no ids (0) and finds
    /// a package's town by its centre. The list at `+0x14` is the sub-groups of the packages
    /// `Save` (00477656) left out, their town having no building: the repair gives each it finds
    /// task mode 1, leaves its task and empties the list, before it deletes the packages that go.
    /// The commander's own words go to the held state ([`Loaded`]). A file with
    /// more packages or ids than fit is refused (`crate::load_room`).
    fn load_aid(&mut self, slot: u8, combat: &scenario::computer_fields::CombatManager<'_>) {
        let (packages, released) = self.loaded_packages(slot, combat);
        self.aid[usize::from(slot)] = packages;
        let released = released.into_iter().take_while(|id| *id != 0).map(|id| (id, 0));
        for (id, mode) in combat.aid_units.iter().map(|id| (id, 1)).chain(released) {
            let Some((group, place)) = super::groups::find_sub(self, slot, id) else { continue };
            let sub = self.groups.head_mut((slot, group, place)).expect("a sub-group found");
            (sub.mode, sub.active) = (mode, false);
        }
        assert!(slot != 0, "the world sends no aid");
        assert!(usize::from(slot) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// The packages [`World::load_aid`] puts in the world, by their towns' ids as the map keeps
    /// them, and the sub-groups those that go release, 0 after the last.
    pub(super) fn loaded_packages(
        &self,
        slot: u8,
        combat: &scenario::computer_fields::CombatManager<'_>,
    ) -> ([super::aid::Package; super::aid::PACKAGES_MAX], [u32; RELEASED_MAX]) {
        use super::aid::{PACKAGES_MAX, Package};
        let kept = |world: &World<'_>, id: u32| {
            id != 0 && world.groups.views(slot).any(|(_, s)| s.id == id)
        };
        #[allow(clippy::large_stack_arrays, reason = "one player's packages, once a load")]
        let mut packages = [Package::default(); PACKAGES_MAX];
        let mut count = 0usize;
        for saved in combat.packages.iter() {
            let Some((ids, words)) = saved.package else { continue };
            let [x, y, ally, threat, _, mode, next, enemy, expiry] = words;
            let to_player =
                |word: u32| u8::try_from(word).ok().filter(|p| usize::from(*p) < PLAYER_COUNT_MAX);
            let (Some(ally), Some(enemy)) = (to_player(ally), to_player(enemy)) else { continue };
            let threat = f32::from_bits(threat);
            if ally == 0 || !threat.is_finite() {
                continue;
            }
            let town = (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
            let tile = (i32::from(town.0), i32::from(town.1));
            // An ally in a later slot has no town yet when this repair runs.
            let made = self.towns_listed() && ally <= slot;
            let town_id =
                if made { super::towns::nearest_own_town_id(self, ally, tile) } else { 0 };
            let mut package = Package {
                ally,
                town,
                town_id,
                threat,
                threatened: mode == 1,
                next_ms: next,
                expiry_ms: expiry,
                enemy,
                ..Package::default()
            };
            ids.iter().filter(|id| kept(self, *id)).for_each(|id| package.push(id));
            crate::room::push("a file's aid", &mut packages, &mut count, package);
        }
        assert!(count <= PACKAGES_MAX, "a bounded map");
        assert!(slot != 0, "the world sends no aid");
        #[allow(clippy::large_stack_arrays, reason = "as many as the packages list")]
        let mut released = [0u32; RELEASED_MAX];
        if !self.towns_listed() {
            return (packages, released);
        }
        let mut dropped = 0usize;
        for at in (0..count).rev() {
            let package = packages[at];
            let holder = packages[at + 1..count]
                .iter_mut()
                .find(|p| p.ally != 0 && p.town_id == package.town_id);
            if package.town_id == 0 || holder.is_some() {
                for id in package.listed() {
                    (released[dropped], dropped) = (*id, dropped + 1);
                }
                if let Some(holder) = holder.filter(|_| package.town_id != 0) {
                    package.listed().iter().rev().for_each(|id| holder.push(*id));
                }
                packages[at] = Package::default();
            }
        }
        // By town id, the empty places last.
        packages.sort_unstable_by_key(|p| (p.ally == 0, p.town_id));
        assert!(packages.windows(2).all(|p| p[0].ally != 0 || p[1].ally == 0), "no gaps");
        (packages, released)
    }

    /// The combat manager's marks (`LoadCombatManager_004708a1`): a wonder target pending
    /// (`+0x60`), an enemy team holding the wonders to win (`+0x61`), the next check's time (the
    /// list at `+0x34`, of which `CheckEnemyWonders_00472120` reads the front, absolute) and the
    /// cells its citizens were hit in with their counts (the map at `+0x04`, each a cell then its
    /// count), which its repair (00471980) leaves as they are.
    fn load_combat_marks(
        &mut self,
        slot: u8,
        combat: &scenario::computer_fields::CombatManager<'_>,
    ) {
        let flags = &mut self.combat.wonders.flags[usize::from(slot)];
        (flags.pending, flags.winning) = (combat.flags[0] != 0, combat.flag != 0);
        flags.check_ms = combat.list_a.iter().next();
        self.combat.hits.load_cells(slot, combat.list_b.iter());
        assert!(slot != 0, "the world answers no attack");
        assert!(combat.flag == 0 || self.combat.wonders.flags[usize::from(slot)].winning, "kept");
    }

    /// The AI toggles as the file has them (`notes/computer_players.md` 6.2): Active (`+0xef9`)
    /// among the player's own words, the others among the tuning block's nine bytes, which
    /// `EEComputerPlayer::Save` writes as `+0xefc`, `+0xefb`, `+0xf00`, `+0xefe`, `+0xefd`,
    /// `+0xeff`, `+0xf01`, `+0xef4`, `+0xf02` (`+0xefe` and `+0xf01` are no toggle the port
    /// keeps).
    fn load_toggles(&mut self, slot: u8, saved: &Saved<'_>) {
        use crate::world::{
            AI_ACTIVE, AI_ATTACK, AI_BUILD, AI_CHEAT, AI_DEFEND, AI_EXPLORE, AI_GATHER, AI_IGNORE,
        };
        let flags = saved.tuning.flags;
        let toggles = [
            (AI_ACTIVE, saved.active),
            (AI_BUILD, flags[0]),
            (AI_CHEAT, flags[1]),
            (AI_DEFEND, flags[2]),
            (AI_EXPLORE, flags[4]),
            (AI_GATHER, flags[5]),
            (AI_ATTACK, flags[7]),
            (AI_IGNORE, flags[8]),
        ];
        for (bit, byte) in toggles {
            self.set_ai_toggle(slot, bit, byte != 0);
        }
        assert_eq!(self.ai_toggle(slot, AI_ACTIVE), saved.active != 0, "the file's Active");
        assert_eq!(self.ai_toggle(slot, AI_IGNORE), flags[8] != 0, "the file's Ignore");
    }

    /// The held state of computer player `slot`, taken for its first step.
    pub(super) fn take_loaded_computer(&mut self, slot: usize) -> Option<Loaded> {
        assert!(slot < PLAYER_COUNT_MAX, "a slot");
        let held = self.computer_state.loaded[slot].take();
        assert!(self.computer_state.loaded[slot].is_none(), "taken");
        held
    }

    /// The gatherer lists' repair after a load, once the unit manager's records are built
    /// (`RestoreAfterLoad_0046db0e` runs the unit manager's before the resource manager's).
    /// The unit manager's (`FUN_0048ffa8`), with the Active toggle on, registers every unit of
    /// the player's list (`RegisterAllPlayerUnits` 0048fab5), and each one with hit points
    /// leaves every list and, building nothing, goes to list 0 (`OnUnitCreated_0048b344`); the
    /// resource manager's (`FUN_0048c977`) then files each of the unit manager's citizens
    /// `citizens` (`CollectCitizens` 0048f725) whose order is a gather with a site in the list of
    /// the site's resource unless it is there (`FUN_0048a4ec`). Returns the citizens filed.
    pub(super) fn repair_loaded_gatherers(&mut self, player: u8, citizens: &[u32]) -> u32 {
        use super::gatherers::{CITIZEN_CLASS, FISHING_BOAT_CLASS, LISTS};
        let slot = usize::from(player);
        let mut gatherers = self.gatherers[slot];
        if self.ai_toggle(player, crate::world::AI_ACTIVE) {
            for index in self.owner_list(player) {
                let unit = &self.units()[crate::map::index(index)];
                let class = self.class_of(unit).unit_class;
                if unit.hit_points > 0 && (class == CITIZEN_CLASS || class == FISHING_BOAT_CLASS) {
                    gatherers.remove(unit.id);
                    if unit.build_count == 0 {
                        gatherers.add(unit.id, 0);
                    }
                }
            }
        }
        let mut filed = 0u32;
        for id in citizens.iter().copied() {
            let Some(unit) = self.unit(id) else { continue };
            // Its order goal (`+0x1ec`), a gather with a site: the port's old unscripted
            // gather order never stood in the game, so no citizen was filed before.
            let target = match unit.order_goal().target {
                crate::behavior::Target::Gather { resource: Some(resource), .. } => resource,
                _ => continue,
            };
            let Some(site) = self.unit(target) else { continue };
            let kind = self.resource_type_of(site);
            let Some(list) = u8::try_from(kind).ok().filter(|k| *k < LISTS) else { continue };
            gatherers.add(id, list);
            filed += 1;
        }
        self.gatherers[slot] = gatherers;
        assert!(filed as usize <= citizens.len(), "a citizen once");
        assert!(player != 0, "the world gathers nothing");
        filed
    }
}

/// The tuning block's word that holds the expansion time `+0xee8` less the clock: the 16th of
/// its 31 closing words (`EEComputerPlayer::Save` 0043ded9 writes the difficulty `+0xba4`, ten
/// attribute copies, `+0xdf8`, `+0xe08`, `+0xe0c`, then `+0xee8 - now`).
pub(super) const EXPANSION_WORD: usize = 15;
const _: () = assert!(EXPANSION_WORD < 31, "a closing word of the tuning block");

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    extern crate std;
    use scenario::computer_fields::ClassEntry;
    use scenario::persist::{Field, List};

    /// A record's fields land where the loads put them, the relative timers rebased by the
    /// repair pass's clock: the epoch timer unless it holds the "no epoch" mark, which ends an
    /// advance and asks for a new time instead (`RestoreAfterLoad_0046db0e`).
    #[test]
    fn a_record_gives_the_loads_fields() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].tech_id = NO_TECH;
        let world = fixture.world(2);
        let mut buffer = [0u8; 16];
        let entries = [
            ClassEntry { class: 1, word: 3, half: 7, signed: 9 },
            ClassEntry { class: 2, word: 1, half: 0, signed: 0 },
            ClassEntry { class: 1, word: 300, half: 0, signed: 0 },
            ClassEntry { class: 1, word: 400 - 100 - 1, half: 0, signed: -1 },
        ];
        let mut entry_bytes = [0u8; 4 * 14];
        let classes = List::encode(&entries, &mut entry_bytes).unwrap();
        let explored = List::encode(&[7, 8, 9, 10], &mut buffer).unwrap();
        let mut saved = Saved::blank();
        (saved.flags, saved.word_edc, saved.word_ed8) = ([0, 1, 0, 1], 90_000, 5000);
        saved.closing[ISLAND_WORD] = 123_456;
        (saved.closing_flag, saved.explored) = (1, explored);
        (saved.exploration_flags, saved.combat.flags) = ([0, 1], [0, 1]);
        (saved.combat.aid_word, saved.combat.aid_flag) = (104_000, 1);
        (saved.combat.aid_tail, saved.combat.aid_last) = (700_000, 110_000);
        let civilization = &mut saved.civilization;
        (civilization.flags_e, civilization.word_e) = ([1, 0, 0, 1], 60_000);
        (civilization.flags_f, civilization.flag_h) = ([1, 1, 0], 1);
        (civilization.word_f, civilization.words_f) = (40_000, [0x0100_0005, 1000, 2000]);
        civilization.words_h = [u32::MAX, 3000];
        civilization.signed_a = [0, 0, 10, -20, 30, 40, 50];
        civilization.words_a = [0, 0, 1, 2, 3, 4, 5];
        civilization.flags_a[8] = 1;
        (civilization.place_word, civilization.classes[3]) = (500, classes);
        let held = Loaded::from_saved(&saved, 100_000, &world);
        assert!(held.thought && held.hit_building && !held.hit_citizen && held.attacked_once);
        assert!(held.updated && held.advancing && held.counted && !held.retime);
        assert_eq!(held.activities, 0b11_1100_0011, "the flags' bits");
        assert_eq!(held.defense, [104_000, 700_000, 110_000], "as the file has them");
        let timers =
            [90_000, 105_000, 123_456, 160_000, 40_000, 102_000, 101_000, 103_000, 100_500];
        assert_eq!(held.timers, timers, "rebased where saved less the clock");
        assert_eq!((held.town, held.capitol), (Some(0x0100_0005), None), "ids, -1 none");
        assert_eq!(held.demand, [10, -20, 30, 40, 50], "slots 2 to 6");
        assert_eq!(held.targets, [0, 0, 1, 2, 3, 4, 5], "every slot");
        assert_eq!(held.explorers.units(), &[7, 8, 9, 10], "every one");
        let asked = |r: &Request| (r.class, r.count, r.building, r.spot);
        let requests: std::vec::Vec<_> = held.requests[..2].iter().map(asked).collect();
        assert_eq!(requests, [(1, 3, false, (9, 7)), (1, 299, false, (0, 0))], "kept");
        assert_eq!(held.request_count, 2, "no tech, and 300, dropped");
        saved.civilization.word_e = 0xffff_0000;
        let held = Loaded::from_saved(&saved, 100_000, &world);
        assert!(held.retime && !held.advancing, "the mark asks for a new time");
        assert_eq!(held.timers[3], 0xffff_0000, "the mark kept");
    }

    /// A building stays in the queue the file has it in, one of a type the table no longer makes
    /// too (`EECPBuildManager::Load` 00467d18, the Trojan War's old walls): the queue's turn is
    /// spent on it. One in its type's own queue is as one queued in play. Its words bring it
    /// back, and no queue past the last is read.
    #[test]
    fn a_file_s_buildings_keep_their_queues() {
        use scenario::computer_fields::Spot;
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2] = crate::classes::Class::default();
        let world = fixture.world(2);
        assert_eq!(crate::computer::build::class_epoch(&world, 2), None, "nothing makes it");
        let own = crate::computer::build::class_epoch(&world, 4).expect("a tech makes it");
        let entry = |class: i32| Spot { tile: [class, 5], word: 6 };
        let (mut first, mut second) = ([0u8; 24], [0u8; 12]);
        let mut saved = Saved::blank();
        let places = &mut saved.civilization.places;
        places[usize::from(own)] = List::encode(&[entry(4), entry(2)], &mut first).unwrap();
        places[usize::from(own) + 1] = List::encode(&[entry(4)], &mut second).unwrap();
        let held = Loaded::from_saved(&saved, 0, &world);
        let requests = &held.requests[..usize::from(held.request_count)];
        let queued: std::vec::Vec<_> =
            requests.iter().map(|r| (r.class, r.list, r.queue(&world))).collect();
        let here = own + 1;
        assert_eq!(queued, [(4, 0, Some(own)), (2, here, Some(own)), (4, here + 1, Some(here))]);
        let mut words: std::vec::Vec<_> =
            requests.iter().flat_map(|r| [r.word(), r.spot_word()]).collect();
        let read = |words: &[u32]| {
            let mut left = words.iter().copied();
            let mut read: std::boxed::Box<[Request; REQUESTS_MAX]> =
                std::vec![Request::NONE; REQUESTS_MAX].try_into().expect("as long");
            Computer::read_requests(3, &mut || left.next(), &mut read).map(|count| (count, read))
        };
        let (count, back) = read(&words).expect("a list");
        assert_eq!((count, &back[..3]), (3, requests), "as they were");
        words[2] |= 0x7f << 24;
        assert!(read(&words).is_none(), "no such queue");
    }

    /// The combat manager's marks come back from the file (`LoadCombatManager_004708a1`): the
    /// wonder target pending, the enemy winning, the front check time, and the cells hit with
    /// their counts; the sub-groups of a package left out of the file take mode 1 and leave
    /// their task (004766d8), and an id no sub-group has is passed over.
    #[test]
    fn a_record_gives_the_combat_marks() {
        use crate::computer::groups::{Head, SubGroup};
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let member = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        for (place, id) in [(0, 7), (1, 8)] {
            let head = Head { id, mode: 2, active: true, ..Head::EMPTY };
            world.groups.put((1, 0, place), &SubGroup::asking(head, &[member], &[]));
        }
        let (mut times, mut cells, mut left) = ([0u8; 8], [0u8; 36], [0u8; 8]);
        let mut saved = Saved::blank();
        let combat = &mut saved.combat;
        (combat.flags, combat.flag) = ([1, 0], 1);
        combat.list_a = List::encode(&[250_000, 400_000], &mut times).unwrap();
        let hit = [[3, 4, 20], [56, 0, 1], [300, 1, 5]];
        combat.list_b = List::encode(&hit, &mut cells).unwrap();
        combat.aid_units = List::encode(&[8, 99], &mut left).unwrap();
        world.load_aid(1, &saved.combat);
        world.load_combat_marks(1, &saved.combat);
        let flags = world.combat.wonders.flags[1];
        assert!(flags.pending && flags.winning, "both marks");
        assert_eq!(flags.check_ms, Some(250_000), "the front of the list");
        let cells = world.combat.hits.cells(1).iter().map(|c| (c.x, c.y, c.count));
        assert!(cells.eq([(3, 4, 20), (56, 0, 1)]), "as the file has them");
        let task = |place| {
            let head = world.groups.view((1, 0, place)).head;
            (head.mode, head.active)
        };
        assert_eq!(task(0), (2, true), "not listed");
        assert_eq!(task(1), (1, false), "its package was left out");
        world.load_combat_marks(1, &Saved::blank().combat);
        assert!(!world.combat.wonders.flags[1].pending, "a file with none clears them");
        assert_eq!(world.combat.hits.cells(1).len(), 0, "and the cells");
    }

    /// A package comes back for the town nearest its tile, by the id the load gave it, whatever id
    /// the file names (00481200); of two packages for one town the earlier in the file gives the
    /// later its sub-groups, from its last, and goes; one whose ally has no town yet, being in a
    /// later slot, goes too, though the ally has one after the load. The sub-groups both listed
    /// have no task and task mode 0 (004766d8).
    #[test]
    fn packages_find_their_towns_again() {
        use crate::computer::groups::{Head, SubGroup};
        use scenario::computer_fields::Package as SavedPackage;
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.players = 4;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.options.town_counter = 8;
        for (owner, x) in [(2u8, 40.5f32), (2, 100.5), (1, 70.5), (3, 20.5)] {
            world.spawn(owner, 4, x, 64.5, None).unwrap();
        }
        world.load_towns();
        let member = world.spawn(2, 1, 60.5, 66.5, None).unwrap();
        for (place, id) in (0..).zip(1u32..=5) {
            let head = Head { id, mode: 2, active: true, ..Head::EMPTY };
            world.groups.put((2, 0, place), &SubGroup::asking(head, &[member], &[]));
        }
        let mut rooms = [[0u8; 8]; 4];
        let mut rooms = rooms.iter_mut();
        // The tile's x, the ally, the id the file names and the sub-groups.
        let files: [(u32, u32, u32, &[u32]); 4] =
            [(98, 2, 2, &[1, 5]), (100, 2, 1, &[2]), (70, 1, 77, &[3]), (20, 3, 3, &[4])];
        let packages = files.map(|(x, ally, town, listed)| {
            let room = &mut rooms.next().unwrap()[..listed.len() * 4];
            let units = List::encode(listed, room).unwrap();
            let words = [x, 64, ally, 0, town, 0, 0, 3, 9_000];
            SavedPackage { present: 1, package: Some((units, words)) }
        });
        let mut room = [0u8; 256];
        let length = packages.len() * 45 + 4;
        let mut saved = Saved::blank();
        saved.combat.packages = List::encode(&packages, &mut room[..length]).unwrap();
        world.load_aid(2, &saved.combat);
        let at = |x: i32, player: u8| {
            crate::computer::towns::nearest_own_town_id(&world, player, (x, 64))
        };
        let expected = [(at(100, 2), 2, [2, 5, 1]), (at(70, 1), 1, [3, 0, 0])];
        assert!(expected.iter().all(|e| e.0 > 8), "ids after the file's");
        assert!(at(20, 3) > 8, "the later ally has its town now");
        let mut expected = expected;
        expected.sort_unstable();
        let held = world.aid[2].iter().filter(|p| p.ally != 0);
        let listed = |p: &crate::computer::aid::Package| [p.ids[0], p.ids[1], p.ids[2]];
        assert!(held.map(|p| (p.town_id, p.ally, listed(p))).eq(expected), "by town id");
        let task = [0, 1, 2, 3, 4].map(|place| {
            let head = world.groups.view((2, 0, place)).head;
            (head.active, head.mode)
        });
        let (kept, left) = ((true, 2), (false, 0));
        assert_eq!(task, [left, kept, kept, left, left], "of those that went");
    }

    /// A held state goes to words and back, and a flag or count no load makes is refused.
    #[test]
    fn held_state_round_trips() {
        let held = Loaded {
            thought: true,
            retime: true,
            activities: 0b10_1001_0111,
            timers: [1, 2, 3, 4, 5, 6, 7, 8, 9],
            defense: [10, 11, 12],
            town: Some(0x0100_0004),
            capitol: None,
            targets: [0, 0, 3, 4, 5, 6, 7],
            demand: [-1, 2, 3, 4, 5],
            explorers: explore::Explorers::kept(&[9, 10, 11, 12, 13]),
            ..Loaded::default()
        };
        #[allow(clippy::large_stack_arrays, reason = "a test's copy of the records")]
        let mut all = [None; PLAYER_COUNT_MAX];
        all[3] = Some(held);
        let mut words = std::vec::Vec::new();
        visit_loaded(&all, &mut |word| words.push(word));
        assert_eq!(words.len(), loaded_word_count(&all), "every word counted");
        let read = |words: &[u32]| {
            let mut words = words.iter().copied();
            #[allow(clippy::large_stack_arrays, reason = "a test's copy of the records")]
            let mut held = [None; PLAYER_COUNT_MAX];
            let present = read_loaded(&mut || words.next(), false, Some(&mut held))?;
            assert_eq!(present, 1 << 3, "one slot's");
            Some(held)
        };
        assert_eq!(read(&words), Some(all), "back");
        let mut bad = words.clone();
        bad[3 + 1] |= 1 << (5 + ACTIVITIES_SHIFT);
        assert_eq!(read(&bad), None, "activity 5 has no flag");
        let mut bad = std::vec![1];
        bad.extend(&words[4..]);
        bad.extend([0; PLAYER_COUNT_MAX]);
        assert_eq!(read(&bad), None, "the world holds none");
    }

    /// A building held to be filled that was destroyed before the save is held after the load
    /// (0046db0e looks it up by id alone), so that the next upgrade timer lets its citizens go;
    /// one the save has no unit for is not.
    #[test]
    fn a_held_building_s_body_is_held_after_a_load() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let body = world.spawn(1, 4, 4.5, 4.5, None).unwrap();
        let index = world.index_of(body).unwrap();
        world.remove_as(index, crate::units::Killed::Gone);
        assert!(!world.unit(body).unwrap().alive, "a body");
        let mut held = Loaded { town: Some(body), capitol: Some(0x0100_0999), ..Loaded::default() };
        world.find_holds(&mut held);
        assert_eq!((held.town, held.capitol), (Some(body), None), "the body held");
        (held.town, held.capitol) = (None, Some(body));
        world.find_holds(&mut held);
        assert_eq!((held.town, held.capitol), (None, Some(body)), "a Town Center's too");
    }

    /// The wall manager's lists come back by id alone (004998a7, which calls 0053b889 and asks no
    /// hit points): a piece destroyed off the last line is still one to build while the save
    /// holds its body, so no new line is planned; an id the save has no unit for goes.
    #[test]
    fn a_wall_piece_s_body_is_still_to_build() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let [body, living] = [4.5, 6.5].map(|x| world.spawn(1, 4, x, 4.5, None).unwrap());
        let index = world.index_of(body).unwrap();
        world.remove_as(index, crate::units::Killed::Gone);
        assert!(!world.unit(body).unwrap().alive, "a body");
        let gone = 0x0100_0999;
        let (mut pairs, mut pieces) = ([0u8; 24], [0u8; 12]);
        let mut saved = Saved::blank();
        let listed = [[body, 2], [gone, 2], [living, 2]];
        saved.civilization.pairs_g = List::encode(&listed, &mut pairs).unwrap();
        saved.civilization.list_g = List::encode(&[body, gone, living], &mut pieces).unwrap();
        let walls = world.loaded_walls(&saved, 0);
        assert_eq!(walls.pieces[..usize::from(walls.piece_count)], [body, living], "found");
        let paired = walls.pairs[..usize::from(walls.count)].iter().map(|p| p.building);
        assert!(paired.eq([body, living]), "a body's pair too");
    }

    /// A computer player loaded from one of the original's files has its base at its first living
    /// unit that is not a building, not at a body before it, which would set it at a game's
    /// start; a player with no living unit but buildings takes the body's. A saved game whose
    /// computer's first unit was dead at (63, 71) and its second alive at (85, 64) sent its
    /// citizen after another goat than NeoEE did.
    #[test]
    fn a_loaded_base_is_at_the_first_living_unit() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        for player in [1u8, 2] {
            let body = world.spawn(player, 2, 30.5, 32.5, None).unwrap();
            world.spawn(player, 4, 36.5, 36.5, None).unwrap();
            if player == 1 {
                world.spawn(player, 2, 34.5, 32.5, None).unwrap();
            }
            world.lay_loaded_dead(body);
            world.computer_state.loaded[usize::from(player)] = Some(Loaded::default());
            world.ai_toggles[usize::from(player)] |= crate::world::AI_ACTIVE;
        }
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let base = |player: u8| computers.computer(&world, player).base;
        assert_eq!((base(1), base(2)), ((34, 32), (30, 32)));
        assert!(world.base_set(1) && world.base_set(2), "both set");
    }

    /// A computer player loaded from one of the original's files stands before its units move in
    /// the first tick: it is asked for its kit first, plays its slot (slot 29 answers no), and
    /// its population target is the constructor's 0, so a building with room under the player's
    /// own cap may not place a finished unit yet. A player whose Active toggle is off keeps its
    /// own cap. Port saves of random maps 311 and 312, resumed in NeoEE, parted at ticks 7 and 2.
    /// Its cost reduction is lent by then too (`AdjustCost` 00430fbd): a citizen lost in the
    /// first tick adds its reduced cost to the demand. A NeoEE save of a rich game parted at
    /// tick 162 with 150 food asked for that NeoEE's player never was.
    #[test]
    fn a_loaded_player_stands_before_its_units_move() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        use crate::participants::Asked;
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.set_population_limit(100);
        world.computer_state.loaded[1] = Some(Loaded::default());
        world.computer_state.loaded[2] = Some(Loaded::default());
        world.ai_toggles[1] |= crate::world::AI_ACTIVE;
        world.ai_toggles[2] &= !crate::world::AI_ACTIVE;
        let own = world.population_cap(1);
        assert!(own > Some(0) && world.is_human(1), "nobody plays it yet");
        assert!(world.computer_stands(1), "though it stands");
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
        let mut asked = std::vec::Vec::new();
        let mut lent = std::vec::Vec::new();
        world.step_with(&mut |w| {
            computers.step(w);
            asked.push((w.asked(), w.is_human(1), w.population_cap(1), w.population_cap(2)));
            lent.push(w.computer_state.cost_reduction[1].is_some());
        });
        assert!(lent.iter().all(|l| *l), "its costs are reduced from the first ask on");
        assert_eq!(asked[0], (Asked::Kit, false, Some(0), own), "before anything moves");
        assert_eq!(asked.last().map(|a| a.0), Some(Asked::Pass), "then the tick's pass");
    }

    /// A held state with two requests, and the words [`Loaded::visit`] gives of it.
    pub(in crate::computer) fn held_state() -> (Loaded, std::vec::Vec<u32>) {
        let mut held = Loaded {
            retime: true,
            timers: [1, 2, 3, 4, 5, 6, 7, 8, 9],
            explorers: explore::Explorers::kept(&[9, 10]),
            ..Loaded::default()
        };
        held.requests[0] = Request { class: 4, count: 1, building: true, spot: (3, 5), list: 0 };
        held.requests[1] = Request { class: 2, count: 250, building: false, spot: (0, 7), list: 0 };
        held.request_count = 2;
        let mut words = std::vec::Vec::new();
        held.visit(&mut |word| words.push(word));
        let end = WORDS + 4;
        assert_eq!(words[end..], UNKEPT_DEFENSE, "two requests' words, then the defense timers");
        (held, words)
    }
}
