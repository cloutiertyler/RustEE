//! Computer players (`EEComputerPlayer` and its managers; `notes/computer_players.md`).
//!
//! Like the triggers, the computer players are stepped after the world each tick, on every
//! peer, and draw from the world's synchronized generator, so they are part of the lockstep
//! state. They give orders through the same functions the commands reach (`FUN_005e8908`,
//! `FUN_0062ef8a`, goal pushes), not through command messages, as the original does.
//!
//! What runs, in the original's structure:
//!
//! - The scheduler (`FUN_0042f395`): at most one computer player thinks per tick, round robin,
//!   each about once per second of game time (`1000 / count` ms apart).
//! - The plan (`FUN_0042f912`, every attribute 68 seconds): the activities whose stockpile
//!   thresholds hold go to two lists by the war state; the second is shuffled and appended to
//!   the first, and only the first attribute 66 + 1 run.
//! - The economy (`EECPCivilizationManager`): citizens wanted are attribute 3 of the population
//!   limit; requests for units and buildings add their cost to an outstanding demand per
//!   resource, and every 5 s the citizens are split among the resources by that demand and
//!   every 10 s idle or surplus gatherers are sent to the nearest site (at most 6 to a site).
//! - Buildings (`EECPBuildManager`, `computer/build.rs`): a queue per epoch, at most one
//!   placement every 3 s at a site found by type; a unit request without a producer queues the
//!   producer; about every 30 s sixteen building types are kept at their desired numbers and the
//!   military minimum; every 59 s a House while the town's morale density is under 1.
//! - Epochs (`AttemptEpochAdvance`): while something waits for a later epoch (the Time Machine
//!   asked for at the first update always does) or a human is ahead, after a random 50 to 70
//!   minutes on medium the next epoch is queued as research once its buildings stand (the
//!   cheapest missing ones are asked for); the delay doubles when the best human is behind and
//!   halves when ahead, a human's advance can bring it sooner (the catch-up), and a computer
//!   player never leads the best human by more than an epoch. Only humans count.
//! - Attacks (`FUN_0043dd2f`, `FUN_0046f4ff`): the first after a random 20 to 40 minutes on
//!   medium, later ones every 14 to 17, held to attribute 19's bounds; when due the launcher
//!   runs whatever the plan and re-times the attack. A group of idle fighters sized against
//!   the enemy (humans, or with a tenth's chance the computers) goes
//!   for the chosen enemy, split into sea, land and air sub-groups that
//!   rally (land and sea), each take one of the enemy's regions, march on it, fight what they meet and fall back on their own intervals, each unit on its
//!   own second (`computer/groups.rs`). Every 30 s the
//!   personnel manager asks for soldiers. Priests, prophets and heroes join an attack by
//!   chance (`computer/casters.rs`, `FUN_0049400d`).
//! - Population (`FUN_0042f7a5`, `computer/population.rs`): every 60 s the population target,
//!   which stands for the player's population cap, follows the largest human population.
//! - Defense (`EECPDefenseCommander`, `computer/defense.rs`): with activity 6 on, at most every
//!   30 s, it re-sends its aid packages, keeps a defence group at each of its own towns and
//!   sends one to an ally's threatened town (`computer/aid.rs`); when the replenish timer
//!   (attributes 89, then 88) is due, one draw
//!   picks a raid on a random hostile player or a guard for the base against enemies within
//!   the difficulty's radius.
//! - Intelligence (`EECPIntelligence`, `computer/intelligence.rs`): a file on every player,
//!   kept in the world, refreshed at most every 30 s unless forced.
//! - The unit selector (`EECPUnitSelector`, `computer/selector.rs`): each batch of soldiers is
//!   split into air (from epoch 9), sea and land by drawn shares, filled with counter picks and
//!   the air and sea favorites, and the land places left go to the land soldier.
//! - Research (`EECPResearchManager`, `computer/research.rs`): every 100 s a gather-rate
//!   upgrade, else the first tech of the candidates shuffled in place, is queued when each cost
//!   is below the stock, and queued research starts on an idle building.
//! - Expansion (`computer/expansion.rs`): mineral clusters are resource centers, those near the
//!   base enabled at first and one more each attribute 97 seconds; a miner far from a drop
//!   site plants a Settlement.
//! - Walls (`EECPWallManager`, `computer/walls.rs`): from epoch 2, a wall line square to the
//!   route toward each enemy, with a gate in its middle.
//!
//! Simplifications, each marked: in a game without a population limit, the economy plans
//! against 75 (the land soldier is the player's land favorite, drawn from its epoch's land
//! classes as the original draws it, else the roster's first available kind). The war state the plan reads is every player's own
//! (`crate::war`), moved by attack goals, contact, hits and the think's cool-down.

use crate::participants::Asked;
use crate::world::{PLAYER_COUNT_MAX, STOCKPILE_SLOTS, World};

/// Attributes in `dbcpbehavior` (ids up to 123).
pub const ATTRIBUTE_COUNT: usize = 128;
/// Outstanding requests a computer player keeps (port-only bound; the original's lists grow).
/// The most in the user's saved games is 463, for one player of a ten-player game after 100
/// minutes, and played on it grew by some 50 every 7 minutes (requests nothing takes back), so
/// this is room for two days of that game. Past it the game stops.
pub const REQUESTS_MAX: usize = 24_576;
/// The population a computer player plans against in a game without a population limit.
const POPULATION_LIMIT: f32 = 75.0;

/// One `dbcpbehavior` attribute's three values (`FUN_004d070e`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Attribute {
    pub first: i32,
    pub second: i32,
    pub third: f32,
}

/// Reads `dbcpbehavior` into `attributes`, by id (`FUN_004d070e` keeps records with id > 0).
pub fn load_attributes(
    table: &[u8],
    attributes: &mut [Attribute; ATTRIBUTE_COUNT],
) -> Result<u32, db::Error> {
    use db::generated::dbcpbehavior::{RECORD_BYTES, Row};
    let table = db::Table::parse(table, RECORD_BYTES)?;
    let mut loaded = 0u32;
    for position in 0..table.count() {
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        let Some(slot) = usize::try_from(row.id())
            .ok()
            .filter(|id| *id > 0)
            .and_then(|id| attributes.get_mut(id))
        else {
            continue;
        };
        *slot = Attribute {
            first: row.first_default(),
            second: row.second_default(),
            third: row.third_default(),
        };
        loaded += 1;
    }
    assert!(crate::map::index(loaded) <= ATTRIBUTE_COUNT);
    assert!(loaded <= table.count());
    Ok(loaded)
}

impl World<'_> {
    /// Sets the retaliation range from `attributes` as the table loader leaves it
    /// (`FUN_004d070e`): attribute 48's float squared in place, in `f32`.
    pub fn set_retaliation_range(&mut self, attributes: &[Attribute; ATTRIBUTE_COUNT]) {
        let range = attributes[RETALIATION_ATTRIBUTE].third;
        let squared = range * range;
        self.retaliation_range_squared = squared;
        assert!(squared >= 0.0 || squared.is_nan(), "a square");
        assert!(self.retaliation_range_squared.to_bits() == squared.to_bits(), "kept");
    }
}

/// The retaliation range's attribute (`FUN_004d070e` squares its float as it loads).
const RETALIATION_ATTRIBUTE: usize = 48;
const _: () = assert!(RETALIATION_ATTRIBUTE < ATTRIBUTE_COUNT);

/// The classes a computer player builds with, found by the caller (by `dbobjects` name).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    pub citizen: u16,
    pub town_center: u16,
    pub house: Option<u16>,
    pub barracks: Option<u16>,
    /// Soldiers to train, preferred first.
    pub soldiers: [Option<u16>; 4],
}

impl Roster {
    /// The roster from `dbobjects`, each class found by its record's name. A citizen and a town
    /// center are required; the rest are used when present.
    pub fn named(objects: &[u8]) -> Result<Roster, &'static str> {
        use db::generated::dbobjects::{RECORD_BYTES, Row};
        let table =
            db::Table::parse(objects, RECORD_BYTES).map_err(|_| "dbobjects is malformed")?;
        let named = |name: &str| {
            (0..table.count())
                .find(|p| {
                    table.record(*p).and_then(Row::new).is_some_and(|r| r.name() == name.as_bytes())
                })
                .and_then(|p| u16::try_from(p).ok())
        };
        let roster = Roster {
            citizen: named("Citizen").ok_or("no Citizen")?,
            town_center: named("b  Town Center").ok_or("no Town Center")?,
            house: named("b  House"),
            barracks: named("b  Barracks"),
            soldiers: [
                named("Inf06 - LongSword"),
                named("Inf04 - Short Sword"),
                named("Inf02 - Spearman"),
                named("Inf01 - Clubman"),
            ],
        };
        assert!(roster.citizen != roster.town_center, "two different classes");
        assert!(u32::from(roster.town_center) < table.count(), "found in the table");
        Ok(roster)
    }
}

/// What a computer player's hit hook records (`EEComputerPlayer` slot 33, 0043163c), kept in
/// the world as a mailbox the computer player empties each tick (`Computers::take_hits`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    /// Whether any hit landed since the mailbox was emptied, and when the last did (`+0xee0`).
    pub(crate) taken: bool,
    pub(crate) at_ms: u32,
    /// A building was hit (`+0xef8`, class slot 21), or a citizen or fishing boat (`+0xef7`,
    /// unit class 6 or 22).
    pub(crate) building: bool,
    pub(crate) citizen: bool,
}

/// The unit classes whose hits set the citizen flag (`+0xef7`): fishing boats and citizens.
const CITIZEN_CLASSES: [i32; 2] = [0x16, 6];
/// Attributes 67, 96, 101, 107 and 121 are read by id.
const _: () = assert!(ATTRIBUTE_COUNT > 121, "the attributes read by id fit");

impl World<'_> {
    /// The owner's hit hook (slot 33): on every hit a unit takes, before its hit points fall
    /// (006173xx calls `owner->slot33(attacker's player, damage, unit)`). The base
    /// (`EEPlayer::OnUnitLost` 00557147) puts the owner at war when an attacking player not the
    /// world, not the owner, whom the owner is at war with struck (`+0xa28 = 2`, `crate::war`),
    /// and tallies the `damage` by attacking player (`+0xa70`, [`World::tally_damage`]).
    /// `named` is the attacking player the caller passed, else the attacker's own.
    pub(crate) fn note_hit(
        &mut self,
        index: u32,
        (attacker, named): (u32, Option<u8>),
        damage: u32,
    ) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "only the living are hit");
        let own = self.unit(attacker).map_or(attacker >> 24, |a| u32::from(a.owner));
        let by = named.map_or(own, u32::from);
        let by = u8::try_from(by).ok().filter(|b| usize::from(*b) < PLAYER_COUNT_MAX);
        let class = self.class_of(&unit);
        let building = crate::units::is_building(class);
        let citizen = CITIZEN_CLASSES.contains(&class.unit_class);
        let enemy = by.is_some_and(|b| b != 0 && b != unit.owner && self.at_war(unit.owner, b));
        let now = self.now_milliseconds();
        let hit = &mut self.computer_state.hits[usize::from(unit.owner)];
        hit.taken = true;
        hit.at_ms = now;
        hit.building |= building;
        hit.citizen |= citizen;
        if let Some(by) = by {
            self.tally_damage(unit.owner, by, damage);
        }
        if enemy {
            self.set_war_state(unit.owner, crate::war::AT_WAR);
        }
        assert!(self.computer_state.hits[usize::from(unit.owner)].taken, "noted");
        assert!(!enemy || by.is_some_and(|b| b != unit.owner), "another player struck");
    }
}

/// Difficulty (`+0xba4`): 0 easy, 1 medium, 2 hard. Only a scenario's trigger writes any other
/// number there (`variables::difficulty_of`), which most readers take for medium or for hard, by
/// which of the two they test for last, and a few for none of the three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
    Other,
}

/// The attribute of the population limit's share by difficulty (`+0xdf0` to `+0xdf8`).
const LIMIT_SHARE: usize = 98;

/// The most units one request asks for (port-only bound; the original's count is a word).
const ASKED_COUNT_MAX: u16 = 0x7fff;

/// Where a building's word keeps its queue, over its count, which is one.
const LIST_SHIFT: u32 = 24;

/// A request for units or a building, waiting until it can be paid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Request {
    class: u16,
    count: u16,
    building: bool,
    /// The tile a building entry keeps (`QueueBuildingAt` 00468189: the entry's second and third
    /// words), `(0, 0)` for none: `PlaceBuilding` (0046580a) takes a spot only when both are
    /// non-zero. A unit request keeps its town and area there (`RequestUnits` 0048fb70's third
    /// and fourth words), 0 for none.
    spot: (u16, u16),
    /// The queue a building entry stands in when that is not its class's own: a file's queue, less
    /// one, and 0 for its class's ([`Request::queue`]).
    list: u8,
}

/// A list of no requests.
static NO_REQUESTS: [Request; REQUESTS_MAX] = [Request::NONE; REQUESTS_MAX];

impl Request {
    /// An empty place of the list.
    const NONE: Request = Request { class: 0, count: 0, building: false, spot: (0, 0), list: 0 };

    /// The building queue it stands in, an epoch: the one a file had it in, else its class's.
    fn queue(&self, world: &World<'_>) -> Option<u8> {
        assert!(self.list <= crate::techs::EPOCH_COUNT, "one of the queues");
        assert!(self.list == 0 || self.building, "only buildings keep theirs");
        self.list.checked_sub(1).or_else(|| build::class_epoch(world, self.class))
    }

    /// Its class, count and building flag as one word, for the save and the checksum.
    fn word(&self) -> u32 {
        assert!(self.list == 0 || self.building && self.count <= 0xff, "a building in a queue");
        let word = u32::from(self.class)
            | u32::from(self.count) << 16
            | u32::from(self.list) << LIST_SHIFT
            | u32::from(self.building) << 31;
        assert!(self.count <= ASKED_COUNT_MAX, "fifteen bits");
        assert_eq!(word & 0xffff, u32::from(self.class), "the class first");
        word
    }

    /// Its spot as one word, x low.
    fn spot_word(&self) -> u32 {
        let word = u32::from(self.spot.0) | u32::from(self.spot.1) << 16;
        assert_eq!(word & 0xffff, u32::from(self.spot.0), "x low");
        assert_eq!(word >> 16, u32::from(self.spot.1), "y high");
        word
    }
}

/// One computer player's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Computer {
    player: u8,
    thought: bool,
    /// Activities on (bit per activity, `FUN_0042f912`).
    activities: u16,
    plan_ms: u32,
    gather_targets_ms: u32,
    assign_ms: u32,
    build_ms: u32,
    counts_ms: u32,
    houses_ms: u32,
    /// When the civilization manager next repairs (`+0x60`, every 31 s; 0 at first, so the
    /// first think repairs).
    repair_ms: u32,
    personnel_ms: u32,
    attack_ms: u32,
    /// When the defense commander next looks, and next replenishes (`u32::MAX` until armed).
    pub(crate) defense_ms: u32,
    pub(crate) replenish_ms: u32,
    /// The defence commander's bonzai timer (`+0x44`, `computer::bonzai`), 0 until its first
    /// look arms it.
    bonzai_ms: u32,
    /// When the attack commander next clears its finished groups away (`+0x24`,
    /// `computer::groups`).
    sweep_ms: u32,
    /// When the defense commander next tops up its ships (`+0x40`, every attribute 118
    /// minutes; 0 at first, so the first look with activity 6 tops up: `ReplenishShips` 004779fa).
    ships_ms: u32,
    epoch_ms: u32,
    /// The highest epoch another player had at the last think, for the catch-up.
    seen_epoch: u8,
    /// The land favorite (`+0xba8`), and the epoch it was drawn in (`u8::MAX` before the first).
    favorite: Option<u16>,
    favorite_epoch: u8,
    /// The sea and air favorites (`+0xbac`, `+0xbb0`), drawn with the land one.
    sea_favorite: Option<u16>,
    air_favorite: Option<u16>,
    /// When the exploration manager next looks, and the explorers it keeps
    /// (`computer::explore`).
    explore_ms: u32,
    explorers: explore::Explorers,
    /// When the research manager next looks (`SetNextRandomResearchTime`).
    research_ms: u32,
    /// When the population target is next recomputed (`+0xee4`, every 60 s).
    population_ms: u32,
    attacked_once: bool,
    /// Gatherers wanted per resource type (`T`, `+0x150`).
    targets: [u32; STOCKPILE_SLOTS],
    /// The resource manager's demand for food to iron (`+0x134`, `computer::demand`).
    demand: [i32; demand::DEMANDED],
    requests: [Request; REQUESTS_MAX],
    request_count: u16,
    base: (u32, u32),
    /// When its units were last hit (`+0xee0`), and whether a building (`+0xef8`) or a citizen
    /// (`+0xef7`) was hit since the war last cooled down (slot 33, 0043163c).
    hit_ms: u32,
    hit_building: bool,
    hit_citizen: bool,
    /// When island expansion is next due (`SetNextIslandExpansionTime` 0043deb4, `+0xef0`;
    /// `computer::island`).
    island_ms: u32,
    /// When the build manager next tends its unfinished sites (`+0x140`, every 120 s; 0 at
    /// first, so the first expiry only arms it: `Update` 00468540).
    tend_ms: u32,
    /// The civilization manager's flags (`EECPCivilizationManager`): its first update done
    /// (`+0x75`), an epoch advance under way (`+0x78`) and the advance waiting on its
    /// buildings (`+0x76`; `computer::build`).
    updated: bool,
    advancing: bool,
    waiting: bool,
    /// The building counts ran at the last think (`+0x74`).
    counted: bool,
    /// The plan is to be timed again at the next think: the byte `+0xef6` clear, as a save
    /// leaves it (`crate::saving`).
    replan: bool,
    /// How many of the sites the mailbox holds ([`State::refiled`]) this think's queue has already
    /// taken in (`site_handoff::catch_up`); 0 outside a think, so it is never saved.
    refiled_taken: u8,
    /// The resource center the build manager's military search starts from (`+0x13c`).
    military_cursor: u16,
    /// The unit manager's units in training (`EECPUnitManager+0x13c`): raised by what each
    /// request trains (`TrainRequest` 0049014f), lowered by each unit the player gains
    /// (004905df, while above 0) and by each unit lost in a fallen producer's queue
    /// (`RequeueDeadUnit` 00490866, with no floor). The population room is the cap less it.
    in_training: i32,
    /// The town center and capitol upgrades (`computer::upgrades`).
    upgrades: Upgrades,
    /// When the build manager next looks for an Airport site for the transport
    /// (`TryPreferredTypeRequests` 0046d0ef, `+0x70`): 0 until the first search, which sets it
    /// the player's slot times 17 s past 120 s on; every 120 s after.
    airport_ms: u32,
    /// The research manager's mark that the epoch is to be timed again (`+0x79`), set when a
    /// queued epoch's producers have records but no units (`StartQueuedResearch` 004865d3);
    /// the next update times it (`SetNextEpochAdvanceTime` 0046de8c).
    retime: bool,
}

/// The next attack's time of a saved computer player: one that had not thought yet was saved with
/// the time as far off as can be before 2026-12-25, where the original's constructor has 0.
fn untimed_attack(thought: bool, saved_ms: u32) -> u32 {
    let unset = !thought && saved_ms == u32::MAX;
    let attack_ms = if unset { 0 } else { saved_ms };
    assert!(thought || attack_ms != u32::MAX, "no attack so far off before the first think");
    assert!(unset || attack_ms == saved_ms, "every other as saved");
    attack_ms
}

impl Computer {
    /// A computer player as its constructor leaves it, based at `base`.
    #[allow(clippy::large_stack_arrays, reason = "as the players are made, before the first tick")]
    const fn new(player: u8, base: (u32, u32)) -> Computer {
        assert!((player as usize) < PLAYER_COUNT_MAX, "a player slot");
        Computer {
            player,
            thought: false,
            activities: 0,
            plan_ms: 0,
            gather_targets_ms: 0,
            assign_ms: 0,
            build_ms: 0,
            counts_ms: 0,
            houses_ms: 0,
            repair_ms: 0,
            personnel_ms: 0,
            // The constructor's (`+0xed8`, 00431697).
            attack_ms: 0,
            defense_ms: 0,
            replenish_ms: u32::MAX,
            ships_ms: 0,
            airport_ms: 0,
            bonzai_ms: 0,
            sweep_ms: 0,
            retime: false,
            epoch_ms: u32::MAX,
            seen_epoch: 0,
            favorite: None,
            favorite_epoch: u8::MAX,
            sea_favorite: None,
            air_favorite: None,
            explore_ms: 0,
            explorers: explore::Explorers::NONE,
            research_ms: u32::MAX,
            population_ms: 0,
            attacked_once: false,
            targets: [0; STOCKPILE_SLOTS],
            demand: [0; demand::DEMANDED],
            requests: [Request::NONE; REQUESTS_MAX],
            request_count: 0,
            base,
            hit_ms: 0,
            hit_building: false,
            hit_citizen: false,
            island_ms: 0,
            tend_ms: 0,
            updated: false,
            advancing: false,
            waiting: false,
            counted: false,
            replan: false,
            refiled_taken: 0,
            military_cursor: 0,
            in_training: 0,
            upgrades: Upgrades::NONE,
        }
    }

    /// The room a think's state is held in, before the first (`World::spare`).
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    pub(crate) const BLANK: Computer = Computer::new(0, (0, 0));

    /// Takes over `other`'s state, copying the requests it has and not the room for more: a
    /// think holds its state apart from the world and puts it back, two copies a think. Past the
    /// last request the list holds none, here as there.
    pub(crate) fn take_over(&mut self, other: &Computer) {
        /// Copies every field named; one left out does not compile.
        macro_rules! copy_all {
            ($($field:ident),+ $(,)?) => {{
                let Computer { requests: _, $($field),+ } = other;
                $(self.$field = *$field;)+
            }};
        }
        let (before, now) = (usize::from(self.request_count), usize::from(other.request_count));
        self.requests[..now].copy_from_slice(&other.requests[..now]);
        if now < before {
            self.requests[now..before].fill(Request::NONE);
        }
        copy_all!(
            player,
            thought,
            activities,
            plan_ms,
            gather_targets_ms,
            assign_ms,
            build_ms,
            counts_ms,
            houses_ms,
            repair_ms,
            personnel_ms,
            attack_ms,
            defense_ms,
            replenish_ms,
            bonzai_ms,
            sweep_ms,
            ships_ms,
            epoch_ms,
            seen_epoch,
            favorite,
            favorite_epoch,
            sea_favorite,
            air_favorite,
            explore_ms,
            explorers,
            research_ms,
            population_ms,
            attacked_once,
            targets,
            demand,
            request_count,
            base,
            hit_ms,
            hit_building,
            hit_citizen,
            island_ms,
            tend_ms,
            updated,
            advancing,
            waiting,
            counted,
            replan,
            refiled_taken,
            military_cursor,
            in_training,
            upgrades,
            airport_ms,
            retime,
        );
        assert!(self.request_count == other.request_count, "as many requests");
        assert!(self.requests.get(now).is_none_or(|r| *r == Request::NONE), "none past them");
    }

    /// Files `request` at place `at` of the queue. The game stops when the queue is full: a
    /// building left out would be built in the original's game and not here.
    fn file(&mut self, at: usize, request: Request) {
        let count = usize::from(self.request_count);
        crate::room::place("requests of a computer player", count, REQUESTS_MAX);
        assert!(at <= count, "a place of the queue");
        self.requests.copy_within(at..count, at + 1);
        self.requests[at] = request;
        self.request_count += 1;
        assert!(self.requests[at] == request, "at its place");
    }

    /// The game was saved (`crate::saving`): the plan is timed again at the next think
    /// (`EEComputerPlayer::Save` 0043ded9 clears `+0xef6`), and the building counts taken to
    /// have just run (`EECPCivilizationManager::Save_0046dc72` sets `+0x74`).
    pub(crate) fn saved(&mut self) {
        (self.replan, self.counted) = (true, true);
        assert!(self.player != 0, "the world is no computer player");
        assert!(usize::from(self.request_count) <= REQUESTS_MAX, "a bounded list");
    }

    /// Whether the player's slot 30 (`EEComputerPlayer` 00431401) gives its citizens the wide
    /// allowance: its civilization manager holds a Settlement (`+0x50`) or has armed its
    /// Capitol timer (`+0x68`), which it does at its first update with the Build toggle on
    /// (`crate::can_build`).
    pub(crate) fn citizen_allowance(&self) -> bool {
        let wide = self.upgrades.town.is_some() || self.upgrades.capitol_ms != 0;
        assert!(self.player != 0, "the world is no computer player");
        wide
    }
}

/// The civilization manager's upgrades: when it next looks to upgrade a Settlement and a Town
/// Center (`+0x64` and `+0x68`, attributes 99 and 100 in minutes; 0 at first, so the first
/// expiry only arms them), and the building each holds while it fills (`+0x50`, `+0x54`), by id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Upgrades {
    town_ms: u32,
    capitol_ms: u32,
    town: Option<u32>,
    capitol: Option<u32>,
}

impl Upgrades {
    /// As the constructor leaves them.
    const NONE: Upgrades = Upgrades { town_ms: 0, capitol_ms: 0, town: None, capitol: None };

    /// The upgrades from their timers and their two held words (`u32::MAX` for none).
    fn from_words((town_ms, capitol_ms): (u32, u32), held: &[u32]) -> Upgrades {
        assert_eq!(held.len(), 2, "a word for each hold");
        let id = |word: u32| (word != u32::MAX).then_some(word);
        let upgrades = Upgrades { town_ms, capitol_ms, town: id(held[0]), capitol: id(held[1]) };
        assert!(upgrades.town.is_none_or(|t| t != u32::MAX), "an id");
        upgrades
    }
}

/// The timers a computer player keeps, and where each part of its words begins.
const TIMERS: usize = 24;
const TIMERS_AT: usize = 5;
const EXPLORER_AT: usize = TIMERS_AT + TIMERS;
const TARGETS_AT: usize = EXPLORER_AT + explore::EXPLORER_WORDS;
const BASE_AT: usize = TARGETS_AT + STOCKPILE_SLOTS;
const TRAINING_AT: usize = BASE_AT + 2;
const HELD_AT: usize = TRAINING_AT + 1;
const DEMAND_AT: usize = HELD_AT + 2;
/// Words one computer player's state takes in a save and in the checksum, before its requests:
/// two words each, as many as wait.
const COMPUTER_WORDS: usize = DEMAND_AT + demand::DEMANDED;
/// Words the world's hit mailboxes, lent cost reductions and catch-up bounds take: six per slot.
pub(crate) const LENT_WORDS: usize = 6 * PLAYER_COUNT_MAX;
const _: () = assert!(REQUESTS_MAX <= 0xffff, "a count fits a half word");
const _: () = assert!(COMPUTER_WORDS == 50, "the save's layout moves only with VERSION");

impl Computer {
    /// Its timers, in the order the save and the checksum take them.
    fn timers(&self) -> [u32; TIMERS] {
        let timers = [
            self.plan_ms,
            self.gather_targets_ms,
            self.assign_ms,
            self.build_ms,
            self.counts_ms,
            self.houses_ms,
            self.repair_ms,
            self.personnel_ms,
            self.attack_ms,
            self.defense_ms,
            self.replenish_ms,
            self.epoch_ms,
            self.explore_ms,
            self.research_ms,
            self.population_ms,
            self.hit_ms,
            self.island_ms,
            self.tend_ms,
            self.upgrades.town_ms,
            self.upgrades.capitol_ms,
            self.ships_ms,
            self.airport_ms,
            self.bonzai_ms,
            self.sweep_ms,
        ];
        assert_eq!(timers[0], self.plan_ms, "the plan first");
        assert_eq!(timers[TIMERS - 1], self.sweep_ms, "the commander's clean-up last");
        timers
    }

    /// Its whole state as words, for the save and the checksum.
    fn words(&self) -> [u32; COMPUTER_WORDS] {
        let mut words = [0u32; COMPUTER_WORDS];
        words[0] = u32::from(self.player)
            | u32::from(self.thought) << 8
            | u32::from(self.attacked_once) << 24;
        words[1] = u32::from(self.activities) | u32::from(self.request_count) << 16;
        words[2] = u32::from(self.seen_epoch)
            | u32::from(self.favorite_epoch) << 8
            | u32::from(self.hit_building) << 16
            | u32::from(self.hit_citizen) << 17
            | u32::from(self.replan) << 18
            | u32::from(self.updated) << 19
            | u32::from(self.advancing) << 20
            | u32::from(self.waiting) << 21
            | u32::from(self.counted) << 22
            | u32::from(self.retime) << 23;
        let favorite = |f: Option<u16>| u32::from(f.unwrap_or(u16::MAX));
        words[3] = favorite(self.favorite) | favorite(self.sea_favorite) << 16;
        words[4] = favorite(self.air_favorite) | u32::from(self.military_cursor) << 16;
        words[TIMERS_AT..EXPLORER_AT].copy_from_slice(&self.timers());
        words[EXPLORER_AT..TARGETS_AT].copy_from_slice(&self.explorers.words());
        words[TARGETS_AT..BASE_AT].copy_from_slice(&self.targets);
        words[BASE_AT..TRAINING_AT].copy_from_slice(&[self.base.0, self.base.1]);
        words[TRAINING_AT] = u32::from_ne_bytes(self.in_training.to_ne_bytes());
        words[HELD_AT] = self.upgrades.town.unwrap_or(u32::MAX);
        words[HELD_AT + 1] = self.upgrades.capitol.unwrap_or(u32::MAX);
        for (demand, word) in self.demand.iter().zip(&mut words[DEMAND_AT..]) {
            *word = u32::from_ne_bytes(demand.to_ne_bytes());
        }
        assert!(usize::from(self.request_count) <= REQUESTS_MAX, "a bounded request list");
        assert_eq!(words[0] >> 16 & 0xff, 0, "a byte left clear");
        words
    }

    /// The requests waiting, in their order.
    fn live_requests(&self) -> &[Request] {
        let live = &self.requests[..usize::from(self.request_count)];
        assert!(live.len() <= REQUESTS_MAX, "a bounded list");
        assert_eq!(live.len(), usize::from(self.request_count), "every one waiting");
        live
    }

    /// Hands `visit` its words, then its waiting requests', two each, then the explorers past the
    /// fixed words'.
    fn visit(&self, visit: &mut dyn FnMut(u32)) {
        self.words().into_iter().for_each(&mut *visit);
        for request in self.live_requests() {
            visit(request.word());
            visit(request.spot_word());
        }
        self.explorers.further().iter().for_each(|unit| visit(*unit));
        assert!(self.player != 0, "the world is no computer player");
        assert!(usize::from(self.request_count) <= REQUESTS_MAX, "a bounded list");
    }

    /// How many words [`Computer::visit`] gives.
    fn word_count(&self) -> usize {
        let further = self.explorers.further().len();
        let count = COMPUTER_WORDS + 2 * self.live_requests().len() + further;
        assert!(count >= COMPUTER_WORDS, "its own at least");
        assert!(count <= COMPUTER_WORDS + 2 * REQUESTS_MAX + explore::EXPLORERS_MAX, "bounded");
        count
    }

    /// One request from its two words.
    fn request_from_words(word: u32, spot: u32) -> Request {
        let building = word >> 31 == 1;
        // A building's word has its queue over its count.
        let (most, list) = if building { (0xff, word >> LIST_SHIFT & 0x7f) } else { (0x7fff, 0) };
        let half = |shift: u32| u16::try_from(spot >> shift & 0xffff).expect("masked");
        let request = Request {
            class: u16::try_from(word & 0xffff).expect("masked"),
            count: u16::try_from(word >> 16 & most).expect("masked"),
            building,
            spot: (half(0), half(16)),
            list: u8::try_from(list).expect("masked"),
        };
        assert!(request.list <= crate::techs::EPOCH_COUNT, "a queue there is, as its reader asks");
        assert_eq!(request.word(), word, "the same word back");
        assert_eq!(request.spot_word(), spot, "the same spot back");
        request
    }

    /// Reads `count` requests from `next` into `requests`, with nothing past them; their number,
    /// or `None` for more than a list holds or words that run out. In place: the room for them
    /// all is a third of a megabyte, too much to pass about on a main thread's stack.
    fn read_requests(
        count: u32,
        next: &mut dyn FnMut() -> Option<u32>,
        requests: &mut [Request; REQUESTS_MAX],
    ) -> Option<u16> {
        for request in requests.get_mut(..crate::map::index(count))? {
            let (word, spot) = (next()?, next()?);
            // A building in no queue.
            if word >> 31 == 1 && word >> LIST_SHIFT & 0x7f > u32::from(crate::techs::EPOCH_COUNT) {
                return None;
            }
            *request = Self::request_from_words(word, spot);
        }
        assert!(crate::map::index(count) <= REQUESTS_MAX, "checked");
        requests[crate::map::index(count)..].fill(Request::NONE);
        u16::try_from(count).ok()
    }

    /// Whether the counts and the cursor in a computer player's words are within their lists.
    fn bounded(words: &[u32]) -> bool {
        let requests = words[1] >> 16;
        let cursor = words[4] >> 16;
        let bounded =
            requests as usize <= REQUESTS_MAX && cursor as usize <= expansion::CENTERS_MAX;
        assert!(words.len() == COMPUTER_WORDS, "one computer player's words");
        assert!(!bounded || cursor as usize <= expansion::CENTERS_MAX, "a center or the base");
        bounded
    }

    /// A computer player from the words [`Computer::visit`] gives, read by `next`, in slot
    /// `slot`; `None` for a count, a flag or a state no game makes, or words that run out. It is
    /// read into `self`, whose state before is lost, in part too when the words are refused.
    fn read(&mut self, next: &mut dyn FnMut() -> Option<u32>, slot: u8) -> Option<()> {
        let mut words = [0u32; COMPUTER_WORDS];
        for word in &mut words {
            *word = next()?;
        }
        let byte = |word: u32, shift: u32| u8::try_from(word >> shift & 0xff).expect("masked");
        let (player, thought, unused, attacked) =
            (byte(words[0], 0), byte(words[0], 8), byte(words[0], 16), byte(words[0], 24));
        let activities = u16::try_from(words[1] & 0xffff).expect("masked");
        let flags = words[2] >> 16;
        let military_cursor = u16::try_from(words[4] >> 16).expect("shifted");
        let flags_known = flags <= 0xff;
        let known = player == slot && thought <= 1 && unused == 0 && attacked <= 1 && flags_known;
        if !known || !Self::bounded(&words) {
            return None;
        }
        let request_count = Self::read_requests(words[1] >> 16, next, &mut self.requests)?;
        let explorers = explore::Explorers::read(&words[EXPLORER_AT..TARGETS_AT], next)?;
        let mut demand = [0i32; demand::DEMANDED];
        for (value, word) in demand.iter_mut().zip(&words[DEMAND_AT..]) {
            *value = i32::from_ne_bytes(word.to_ne_bytes());
        }
        let favorite = |word: u32| {
            let class = u16::try_from(word & 0xffff).expect("masked");
            (class != u16::MAX).then_some(class)
        };
        let timer = |at: usize| words[TIMERS_AT + at];
        let targets: [u32; STOCKPILE_SLOTS] = words[TARGETS_AT..BASE_AT].try_into().ok()?;
        /// Sets every field named; one left out does not compile.
        macro_rules! set_all {
            ($($field:ident: $value:expr),+ $(,)?) => {{
                let Computer { requests: _, $($field: _),+ } = self;
                $(self.$field = $value;)+
            }};
        }
        set_all! {
            player: player,
            thought: thought == 1,
            activities: activities,
            plan_ms: timer(0),
            gather_targets_ms: timer(1),
            assign_ms: timer(2),
            build_ms: timer(3),
            counts_ms: timer(4),
            houses_ms: timer(5),
            repair_ms: timer(6),
            personnel_ms: timer(7),
            attack_ms: untimed_attack(thought == 1, timer(8)),
            defense_ms: timer(9),
            replenish_ms: timer(10),
            epoch_ms: timer(11),
            seen_epoch: byte(words[2], 0),
            favorite: favorite(words[3]),
            favorite_epoch: byte(words[2], 8),
            sea_favorite: favorite(words[3] >> 16),
            air_favorite: favorite(words[4]),
            explore_ms: timer(12),
            explorers: explorers,
            research_ms: timer(13),
            population_ms: timer(14),
            attacked_once: attacked == 1,
            targets: targets,
            demand: demand,
            request_count: request_count,
            base: (words[BASE_AT], words[BASE_AT + 1]),
            hit_ms: timer(15),
            hit_building: flags & 1 == 1,
            hit_citizen: flags >> 1 & 1 == 1,
            island_ms: timer(16),
            tend_ms: timer(17),
            updated: flags >> 3 & 1 == 1,
            advancing: flags >> 4 & 1 == 1,
            waiting: flags >> 5 & 1 == 1,
            counted: flags >> 6 & 1 == 1,
            replan: flags >> 2 & 1 == 1,
            military_cursor: military_cursor,
            in_training: i32::from_ne_bytes(words[TRAINING_AT].to_ne_bytes()),
            upgrades: Upgrades::from_words((timer(18), timer(19)), &words[HELD_AT..DEMAND_AT]),
            ships_ms: timer(20),
            airport_ms: timer(21),
            bonzai_ms: timer(22),
            sweep_ms: timer(23),
            retime: flags >> 7 & 1 == 1,
            refiled_taken: 0,
        }
        assert_eq!(self.words()[..], words[..], "the same words back");
        assert_eq!(self.player, slot, "in its own slot");
        Some(())
    }
}

/// The computer players' changing state, kept in the world so a save carries it and the
/// world's checksum covers it, as the original saves each `EEComputerPlayer` with the players
/// (`EEComputerPlayer::Save` 0043ded9). Until the computer players first step it is not
/// started, and [`Computers`] holds their starting state, so a world saved before the first
/// step (a restart's) starts them afresh.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct State {
    pub(crate) started: bool,
    /// The scheduler (`FUN_0042f395`): the slot that thought last, and when the next thinks.
    pub(crate) cursor: u8,
    pub(crate) next_ms: u32,
    pub(crate) players: [Option<Computer>; PLAYER_COUNT_MAX],
    /// The hits each player's units took since its computer player last looked
    /// (`EEComputerPlayer` slot 33, 0043163c): a mailbox the computer players empty each tick.
    pub(crate) hits: [Hit; PLAYER_COUNT_MAX],
    /// Each computer player's unit cost reduction (`GetUnitCostReduction` 0043106b), which the
    /// world's cost hook applies under the Cheat toggle (`AdjustCost` 00430fbd); `None` for a
    /// player no computer plays. Lent each tick from the attributes, and saved, because the
    /// units' update reads it before the computer players next step.
    pub(crate) cost_reduction: [Option<crate::scalar::X87>; PLAYER_COUNT_MAX],
    /// Each computer player's catch-up bounds in milliseconds (`ScheduleEpochCatchUp` 00431533:
    /// attribute 102's minutes, the top scaled for the difficulty), which a human's epoch draws
    /// between inside the research (`computer::new_epoch`); lent each tick, and saved.
    pub(crate) catch_up: [Option<(u32, u32)>; PLAYER_COUNT_MAX],
    /// A bit per computer player that completed epoch 9 during this tick's units
    /// (`computer::epoch_attack`): a mailbox the computer players empty in the same tick, so it
    /// is never saved.
    pub(crate) epoch_attacks: u32,
    /// The favorites each computer player drew while its file loaded (`computer::new_epoch`),
    /// until the first step hands them over.
    pub(crate) drawn: [Option<new_epoch::Drawn>; PLAYER_COUNT_MAX],
    /// The defense commander's timers each computer player `CreateGame` made was constructed
    /// with (`crate::create_game::Constructed`), until the first step hands them over.
    pub(crate) constructed: [Option<crate::create_game::Constructed>; PLAYER_COUNT_MAX],
    /// The sites builders lost while their own player was thinking (`computer::site_handoff`),
    /// and those taken away (`computer::abandoned`), for the held state's queue: a mailbox the
    /// think reads before it queues a building or asks what is queued, and empties at its end, so
    /// it is never saved.
    pub(crate) refiled: site_handoff::Mailbox,
    /// What each computer player's record in an original saved game gave (`computer::loaded`),
    /// until the first step hands it over.
    pub(crate) loaded: [Option<loaded::Loaded>; PLAYER_COUNT_MAX],
    /// Each computer player's rebuild flag (`+0xf04`): set for every one a load brings back
    /// (`EEComputerPlayer::Update` 0043d8ed, the post-load pass), and taken by its next think,
    /// which rebuilds its resource centers (`RebuildResourceCenters` 0043fb96). Every load sets
    /// it, so it is never saved.
    pub(crate) rebuild: [bool; PLAYER_COUNT_MAX],
}

impl State {
    /// As a new world has it, in place, for the whole of it is 1.6 MB and a game is made and
    /// loaded on a main thread's stack.
    pub(crate) fn reset(&mut self) {
        let State {
            started,
            cursor,
            next_ms,
            players,
            hits,
            cost_reduction,
            catch_up,
            epoch_attacks,
            drawn,
            constructed,
            refiled,
            loaded,
            rebuild,
        } = self;
        (*started, *cursor, *next_ms, *epoch_attacks) = (false, 0, 0, 0);
        players.iter_mut().for_each(|player| *player = None);
        hits.fill(Hit::default());
        cost_reduction.fill(None);
        catch_up.fill(None);
        drawn.fill(None);
        constructed.fill(None);
        *refiled = site_handoff::Mailbox::default();
        loaded.iter_mut().for_each(|held| *held = None);
        rebuild.fill(false);
        assert!(!self.started && self.players.iter().all(Option::is_none), "nobody plays");
        assert!(self.loaded.iter().all(Option::is_none), "nothing is held");
    }
}

impl State {
    /// Hands `visit` its words in order, for the checksum and the save: the scheduler's two,
    /// then per slot a presence word and the computer player's ([`Computer::visit`]).
    pub(crate) fn visit(&self, visit: &mut dyn FnMut(u32)) {
        visit(u32::from(self.started) | u32::from(self.cursor) << 8);
        visit(self.next_ms);
        for computer in &self.players {
            visit(u32::from(computer.is_some()));
            if let Some(computer) = computer {
                computer.visit(visit);
            }
        }
        assert!(usize::from(self.cursor) < PLAYER_COUNT_MAX, "a slot");
        assert!(self.started || self.players.iter().all(Option::is_none), "empty until started");
    }

    /// How many words [`State::visit`] gives.
    pub(crate) fn word_count(&self) -> usize {
        let own: usize = self.players.iter().flatten().map(Computer::word_count).sum();
        assert!(self.started || own == 0, "empty until started");
        assert!(own >= COMPUTER_WORDS * self.players.iter().flatten().count(), "each whole");
        2 + PLAYER_COUNT_MAX + own
    }

    /// Reads the words [`State::visit`] gives from `next`; `None` for a slot, a flag or a
    /// computer player no game makes, or words that run out. With `into`, that state's scheduler
    /// and players become what is read, the rest of it left alone; without, the words are only
    /// checked. One player at a time: all sixteen together are megabytes.
    pub(crate) fn read(
        next: &mut dyn FnMut() -> Option<u32>,
        mut into: Option<&mut State>,
    ) -> Option<Present> {
        let header = [next()?, next()?];
        let (started, cursor) = (header[0] & 0xff, header[0] >> 8);
        if started > 1 || usize::try_from(cursor).ok()? >= PLAYER_COUNT_MAX {
            return None;
        }
        let mut present = Present { started: started == 1, slots: 0 };
        for slot in 0..u8::try_from(PLAYER_COUNT_MAX).expect("a few") {
            let into = into.as_deref_mut().map(|state| &mut state.players[usize::from(slot)]);
            present.slots |= u32::from(Self::read_player(next, slot, into)?) << slot;
        }
        if !present.started && (present.slots != 0 || header != [0, 0]) {
            return None;
        }
        if let Some(state) = into {
            state.started = present.started;
            (state.cursor, state.next_ms) = (u8::try_from(cursor).expect("checked"), header[1]);
            let held = state.players.iter().filter(|player| player.is_some()).count();
            assert_eq!(held, present.slots.count_ones() as usize, "each player read");
        }
        assert!(present.slots & 1 == 0, "the world is no computer player");
        assert!(present.started || header[1] == 0, "nothing before the start");
        Some(present)
    }

    /// Slot `slot`'s presence word and its computer player, read in place in `into`; whether
    /// there is one.
    fn read_player(
        next: &mut dyn FnMut() -> Option<u32>,
        slot: u8,
        into: Option<&mut Option<Computer>>,
    ) -> Option<bool> {
        let present = match next()? {
            0 => false,
            1 if slot != 0 => true,
            _ => return None,
        };
        match into {
            Some(into) if present => into.insert(Computer::BLANK).read(next, slot)?,
            Some(into) => *into = None,
            None if present => Self::check_player(next, slot)?,
            None => {}
        }
        assert!(!present || slot != 0, "the world is no computer player");
        Some(present)
    }

    /// Reads slot `slot`'s computer player's words only to check them. Apart, so that the one
    /// copy this takes is on the stack for no longer.
    #[inline(never)]
    fn check_player(next: &mut dyn FnMut() -> Option<u32>, slot: u8) -> Option<()> {
        assert!(slot != 0, "the world is no computer player");
        let mut checked = Computer::BLANK;
        checked.read(next, slot)?;
        assert_eq!(checked.player, slot, "in its own slot");
        Some(())
    }
}

/// What a read state holds: whether it is started, and a bit a slot with a computer player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Present {
    pub(crate) started: bool,
    pub(crate) slots: u32,
}

/// What the computer players and the world lend each other, as a save holds it: [`State`]'s
/// fields of the same names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lent {
    pub(crate) hits: [Hit; PLAYER_COUNT_MAX],
    pub(crate) cost_reduction: [Option<crate::scalar::X87>; PLAYER_COUNT_MAX],
    pub(crate) catch_up: [Option<(u32, u32)>; PLAYER_COUNT_MAX],
}

impl State {
    /// [`Lent::words`] of this state's own.
    pub(crate) fn lent_words(&self) -> [u32; LENT_WORDS] {
        let (hits, cost_reduction, catch_up) = (self.hits, self.cost_reduction, self.catch_up);
        let words = Lent { hits, cost_reduction, catch_up }.words();
        assert_eq!(words.len(), 6 * self.players.len(), "six words a slot");
        words
    }
}

/// The world's hit mailboxes (`Hit`) and the cost reductions the computer players lend it, as
/// words: per slot the hit's flags (bit 4 for a reduction lent), its time, and the reduction's
/// unrounded double, low word first (`GetUnitCostReduction` 0043106b leaves it on the stack).
impl Lent {
    fn words(&self) -> [u32; LENT_WORDS] {
        let (hits, reductions) = (&self.hits, &self.cost_reduction);
        let mut words = [0u32; LENT_WORDS];
        let slots = hits.iter().zip(reductions).zip(&self.catch_up);
        for (((hit, reduction), catch_up), chunk) in slots.zip(words.chunks_exact_mut(6)) {
            chunk[0] = u32::from(hit.taken)
                | u32::from(hit.building) << 1
                | u32::from(hit.citizen) << 2
                | u32::from(reduction.is_some()) << 4
                | u32::from(catch_up.is_some()) << 5;
            chunk[1] = hit.at_ms;
            let bits = reduction.map_or(0, |r| r.double().to_bits());
            chunk[2] = u32::try_from(bits & 0xffff_ffff).expect("masked");
            chunk[3] = u32::try_from(bits >> 32).expect("shifted");
            (chunk[4], chunk[5]) = catch_up.unwrap_or((0, 0));
        }
        assert!(reductions[0].is_none() || hits.len() == PLAYER_COUNT_MAX, "a slot each");
        assert_eq!(words.len(), 6 * hits.len(), "six words a slot");
        words
    }
}

/// The mailboxes, reductions and catch-up bounds from [`lent_words`]; `None` for a flag no
/// game sets, a reduction that is not a finite value the attributes give, or bounds out of
/// order.
pub(crate) fn lent_from_words(words: &[u32; LENT_WORDS]) -> Option<Lent> {
    let mut hits = [Hit::default(); PLAYER_COUNT_MAX];
    let mut reductions = [None; PLAYER_COUNT_MAX];
    let mut catch_ups = [None; PLAYER_COUNT_MAX];
    let slots = hits.iter_mut().zip(&mut reductions).zip(&mut catch_ups);
    for (((hit, reduction), catch_up), chunk) in slots.zip(words.chunks(6)) {
        let flags = chunk[0];
        let bits = u64::from(chunk[3]) << 32 | u64::from(chunk[2]);
        let value = f64::from_bits(bits);
        let lent = flags >> 4 & 1 == 1;
        let bounded = flags >> 5 & 1 == 1;
        if flags >> 6 != 0 || flags >> 3 & 1 == 1 || !value.is_finite() || (!lent && bits != 0) {
            return None;
        }
        if (!bounded && (chunk[4], chunk[5]) != (0, 0)) || chunk[4] > chunk[5] {
            return None;
        }
        *catch_up = bounded.then_some((chunk[4], chunk[5]));
        *hit = Hit {
            taken: flags & 1 == 1,
            at_ms: chunk[1],
            building: flags >> 1 & 1 == 1,
            citizen: flags >> 2 & 1 == 1,
        };
        *reduction = lent.then_some(crate::scalar::X87::load_double(value));
    }
    let lent = Lent { hits, cost_reduction: reductions, catch_up: catch_ups };
    assert_eq!(lent.words(), *words, "the same words back");
    assert!(reductions.iter().flatten().all(|r| r.double().is_finite()), "finite reductions");
    Some(lent)
}

/// Every computer player of a game.
#[derive(Clone, Debug)]
pub struct Computers<'a> {
    /// Each computer player's base as the game starts, which its state before its first step is
    /// made with ([`Computers::fresh`]); the world keeps that state from then on
    /// (`World::computer_state`).
    bases: [Option<(u32, u32)>; PLAYER_COUNT_MAX],
    /// A bit per slot a computer plays.
    mask: u32,
    /// The attributes as the player being stepped reads them: the table's (`base`), with the
    /// overrides scenario effects left on that player (`computer::variables`), loaded by
    /// [`Computers::load_player`]; and the fields the attributes cannot express.
    attributes: [Attribute; ATTRIBUTE_COUNT],
    base: &'a [Attribute; ATTRIBUTE_COUNT],
    direct: variables::Direct,
    /// Whether the loaded attributes or difficulty differ from the table's and the game's.
    overridden: bool,
    roster: Roster,
    /// The `dbaiunittargeting` rows attack-group units score targets with.
    targeting: [targeting::Row; targeting::ROWS],
    /// The difficulty the player being stepped plays at, and the game's.
    difficulty: Difficulty,
    base_difficulty: Difficulty,
    /// A deathmatch game (`IsDeathmatchGame` 00431141: starting-resources preset 4 and
    /// `DAT_00918819` clear, [`is_deathmatch`]), which swaps several modifiers for attributes
    /// 107 and 122 to 123. The game's options are the caller's, which says so with
    /// [`Computers::set_resources`]: the app for a generated game, `cargo lan won-join` from
    /// the host's options.
    deathmatch: bool,
    /// A game of starting-resources preset 5 (`IsGameTypeFive` 00431156, NeoEE's Unlimited),
    /// whose plan runs every activity.
    unlimited: bool,
    /// The map's characteristics (`+0x181730`, the random-map script's `MapCharacteristics`:
    /// `IslandMap` 1, `WaterlessMap` 2, from `Default.dll`'s predefined symbols `FUN_1000d40c`).
    /// Bit 0 turns on the tower search's island pass (`FindTowerSite` 00466ed4). A file's map
    /// holds its own, as a saved random map's does; whoever generates a map sets it with
    /// [`Computers::set_map_characteristics`].
    map_characteristics: u32,
    /// A random-map game's nations (`computer::nations`): set, each computer player picks one
    /// on its first think and takes its civilization.
    nations: Option<nations::Nations<'a>>,
    interval_ms: u32,
}

/// The first think's `MarkAllTilesExplored` (005190ae): every tile of the map (a tile the grid
/// holds, the port's `on_map`) whose counter for `player` is 0 is set to 1, explored and not
/// seen (`SetPlayerVisibilityCounter` 0051979c). A computer player so knows the whole map's
/// ground and sites from its first second; only what is seen stays to its units. Returns how
/// many tiles it marked.
pub(crate) fn mark_all_explored(world: &mut World<'_>, player: u8) -> u32 {
    assert!(player != 0, "the world explores nothing");
    let side = world.map().side();
    let base = u32::from(player) * side * side;
    let mut marked = 0u32;
    for y in 0..side {
        for x in 0..side {
            if !world.map().tile(x, y).is_some_and(|t| t.on_map) {
                continue;
            }
            let counter =
                &mut world.map_mut().counters_mut()[crate::map::index(base + y * side + x)];
            if *counter == 0 {
                *counter = 1;
                marked += 1;
            }
        }
    }
    assert!(marked <= side * side, "tiles of the map");
    assert!(
        (0..side).all(|y| (0..side).all(|x| {
            !world.map().tile(x, y).is_some_and(|t| t.on_map) || world.explored(player, (x, y))
        })) || side == 0,
        "every tile of the map explored"
    );
    marked
}

/// The tile a computer player's base holds until its records set it: its first town center,
/// else its first unit, else the corner. The original's base is unset (-10000) until the first
/// unit that is not a building makes a record (`RegisterUnit` 004905df, `computer::records`),
/// which every reader tests ([`World::base_set`]); at a game's start the records are built
/// before any think, so this tile is never read as a base, only kept.
fn base_of(world: &World<'_>, player: u8, town_center: u16) -> (u32, u32) {
    let living = |u: &&crate::units::Unit| u.alive && u.owner == player;
    let base = world
        .units()
        .iter()
        .find(|u| living(u) && u.class == town_center)
        .or_else(|| world.units().iter().find(living))
        .map_or((0, 0), crate::units::Unit::tile);
    assert!(player != 0, "the world has no base");
    assert!(base.0 < world.map().side() || base == (0, 0), "on the map");
    base
}

impl<'a> Computers<'a> {
    /// Computer players for the players in `mask`, each based at its first town center.
    pub fn new(
        world: &World<'_>,
        mask: u32,
        attributes: &'a [Attribute; ATTRIBUTE_COUNT],
        roster: Roster,
        difficulty: Difficulty,
    ) -> Computers<'a> {
        let mut bases = [None; PLAYER_COUNT_MAX];
        let mut count = 0u32;
        for player in (1u8..17).filter(|p| mask >> p & 1 == 1 && world.player(*p).is_some()) {
            let base = base_of(world, player, roster.town_center);
            bases[usize::from(player)] = Some(base);
            count += 1;
        }
        let interval_ms = 1000 / count.max(1);
        let mask = (0u8..17).filter(|p| bases[usize::from(*p)].is_some());
        let mask = mask.fold(0u32, |m, p| m | 1 << p);
        assert!(interval_ms >= 1000 / 16);
        assert!(count <= 16, "players 1 to 16");
        Computers {
            bases,
            mask,
            attributes: *attributes,
            base: attributes,
            direct: variables::Direct::default(),
            overridden: false,
            roster,
            targeting: targeting::SHIPPED,
            difficulty,
            base_difficulty: difficulty,
            deathmatch: false,
            unlimited: false,
            // The script's small flags; what else a file's word holds, nothing reads.
            map_characteristics: world.map().characteristics() & 0xffff,
            nations: None,
            interval_ms,
        }
    }

    /// Plays on a map of these characteristics (the script's `MapCharacteristics`: bit 0 an
    /// island map), which the original keeps at `+0x181730`.
    pub fn set_map_characteristics(&mut self, characteristics: u32) {
        assert!(characteristics < 1 << 16, "the script's small flags");
        self.map_characteristics = characteristics;
        assert_eq!(self.map_characteristics, characteristics, "taken");
    }

    /// Whether the map is an island map (`+0x181730` bit 0).
    fn island_map(&self) -> bool {
        let island = self.map_characteristics & 1 == 1;
        assert!(self.map_characteristics < 1 << 16, "the script's small flags");
        island
    }

    /// Hands the world the computer players' starting state on their first step; a world
    /// already started (stepped, or loaded from a save taken after a step) keeps its own.
    pub(crate) fn start(&self, world: &mut World<'_>) {
        let fresh = !world.computer_state.started;
        // The starting states are made apart from this, which every step calls several times:
        // a call that has none to make must not pay for the room they take on the stack.
        let loaded = if fresh { self.start_fresh(world) } else { 0 };
        // The unit managers register every unit, as the players are set active or after a
        // load (`computer::records`); then a loaded game's gatherer lists are repaired.
        let stranded = Self::stranded_counts(world);
        world.build_records(fresh, loaded);
        if loaded != 0 {
            self.repair_loaded(world, loaded);
            Self::count_loaded(world, loaded, &stranded);
        }
        if fresh {
            self.set_up_centers(world, loaded);
        }
        assert!(world.computer_state.started, "started");
        assert!(world.computer_state.players[0].is_none(), "the world is no computer player");
        // The world answers a death inside its `Kill` with what these players lend it.
        self.lend(world);
        if world.strandings_wait() {
            // The price a lost citizen adds to the demand takes the player's cost reduction.
            self.kit().computers().lend_costs(world);
            world.settle_stranded();
        }
    }

    /// Computer player `slot` as its constructor leaves it, none for a slot no computer plays.
    fn fresh(&self, slot: usize) -> Option<Computer> {
        assert!(slot < PLAYER_COUNT_MAX, "a player slot");
        let player = u8::try_from(slot).expect("a player slot");
        let computer = self.bases[slot].map(|base| Computer::new(player, base));
        assert!(slot != 0 || computer.is_none(), "the world is no computer player");
        computer
    }

    /// The first step's part of [`Computers::start`]: every player's starting state, or an
    /// original saved game's. Returns a bit for each player whose state came from one.
    #[inline(never)]
    fn start_fresh(&self, world: &mut World<'_>) -> u32 {
        let state = &mut world.computer_state;
        assert!(!state.started, "the first step");
        (state.started, state.cursor, state.next_ms) = (true, 0, 0);
        for (slot, player) in state.players.iter_mut().enumerate() {
            *player = self.fresh(slot);
        }
        // The favorites the load drew stand, so the first think draws none.
        let slots = state.players.iter_mut().zip(&mut state.drawn);
        for (computer, drawn) in slots {
            if let (Some(computer), Some(drawn)) = (computer.as_mut(), drawn.take()) {
                (computer.favorite, computer.sea_favorite) = (drawn.land, drawn.sea);
                (computer.air_favorite, computer.favorite_epoch) = (drawn.air, drawn.epoch);
            }
        }
        state.drawn = [None; PLAYER_COUNT_MAX];
        // The defense commander's timers its constructor set (`crate::create_game`), so
        // the first look waits for them and the replenish draws nothing more.
        let slots = state.players.iter_mut().zip(&mut state.constructed);
        for (computer, constructed) in slots {
            if let (Some(computer), Some(made)) = (computer.as_mut(), constructed.take()) {
                (computer.defense_ms, computer.replenish_ms) = (made.look_ms, made.replenish_ms);
            }
        }
        state.constructed = [None; PLAYER_COUNT_MAX];
        // An original saved game's records, over the constructor's state as its load leaves
        // them (`computer::loaded`).
        let loaded = Self::hand_over_loaded(world);
        assert!(loaded & 1 == 0, "the world is no computer player");
        loaded
    }

    /// The set-up's call of each computer player's slot 55 (`SetUpGame` 0052e7c8, the AI's
    /// `RefreshResourceCenters` 0043d74b) in a game not loaded from a save: with no centers it
    /// picks them (`PickResourceCenters` 004307a7), whose end pairs the base for walls
    /// (`AIOnBuildingSiteFinished` 00498017), so the wall manager's timer (`+0x78`) is the
    /// clock at the start plus 30 s, as neoee-29 and neoee-30's saves hold it for every computer
    /// player, and the first think finds the centers made. `loaded` has a bit for each player
    /// whose state came from a saved game; those keep theirs.
    #[inline(never)]
    fn set_up_centers(&self, world: &mut World<'_>, loaded: u32) {
        assert!(loaded & 1 == 0, "the world is no computer player");
        // `start` runs inside the first step, after the clock has moved on by it; the set-up
        // came before that step.
        let set_up_ms = world.now_milliseconds().saturating_sub(world.step_milliseconds());
        let mut picked = 0u32;
        for slot in 1..PLAYER_COUNT_MAX {
            let Some(computer) = world.computer_state.players[slot] else { continue };
            let here = world.player(computer.player).is_some();
            if loaded & (1 << slot) != 0 || !here || world.centers[slot].count != 0 {
                continue;
            }
            let own = self.tuned(world, computer.player);
            own.pick_centers(&computer, world);
            own.pair_base(&computer, world, set_up_ms);
            picked |= 1 << slot;
        }
        assert!(picked & loaded == 0, "a loaded player keeps its centers");
        assert!(picked & 1 == 0, "the world picks none");
    }

    /// Takes a generated game's starting-resources preset (the options' `+0x3ec`), none for a
    /// scenario's: 4 plays a deathmatch ([`is_deathmatch`]), 5 plans every activity
    /// (`IsGameTypeFive` 00431156).
    pub fn set_resources(&mut self, resources: Option<u32>) {
        self.set_deathmatch(resources.is_some_and(|r| is_deathmatch(r, false)));
        self.unlimited = resources == Some(UNLIMITED_RESOURCES);
        assert!(!(self.unlimited && self.deathmatch), "one preset");
        assert!(resources.is_some() || !self.unlimited, "a preset makes it unlimited");
    }

    /// Plays a deathmatch game's modifiers (`IsDeathmatchGame` 00431141); a caller that knows
    /// the game's options passes [`is_deathmatch`].
    pub fn set_deathmatch(&mut self, deathmatch: bool) {
        self.deathmatch = deathmatch;
        assert_eq!(self.deathmatch, deathmatch, "taken");
        assert!(self.interval_ms > 0, "a scheduler");
    }

    /// The unit cost reduction (`GetUnitCostReduction` 0043106b, disassembled): easy and hard
    /// `fild` attribute 96's first or second (`+0xd48`, `+0xd4c`), medium `flds` attribute 67's
    /// third (`+0xbb4`, any other number's too), each `fmul` 0.01f, left unrounded on the stack.
    pub(crate) fn cost_reduction(&self) -> crate::scalar::X87 {
        use crate::scalar::X87;
        let (easy_hard, medium) = (self.attributes[96], self.attributes[67]);
        let value = match self.difficulty {
            Difficulty::Easy => X87::load_double(f64::from(easy_hard.first)),
            Difficulty::Medium | Difficulty::Other => X87::load(medium.third),
            Difficulty::Hard => X87::load_double(f64::from(easy_hard.second)),
        };
        let reduction = value * 0.01f32;
        assert!(reduction.double().is_finite(), "a finite reduction");
        assert!(reduction.double() * value.double() >= 0.0, "the sign of the value");
        reduction
    }

    /// Lends each computer player's cost reduction to the world, whose cost hook applies it
    /// (`AdjustCost` 00430fbd). It is derived from the attributes, so setting it every tick
    /// changes nothing but a world built afresh (a load).
    fn lend_cost_reduction(&mut self, world: &mut World<'_>) {
        self.start(world);
        self.lend_costs(world);
    }

    /// The cost reductions and the catch-up bounds alone.
    fn lend_costs(&mut self, world: &mut World<'_>) {
        for slot in 1..PLAYER_COUNT_MAX {
            if world.computer_state.players[slot].is_none() {
                continue;
            }
            self.load_player(world, u8::try_from(slot).expect("a player slot"));
            let reduction = self.cost_reduction();
            let catch_up = self.catch_up_bounds();
            world.computer_state.cost_reduction[slot] = Some(reduction);
            world.computer_state.catch_up[slot] = Some(catch_up);
            assert!(reduction.double().is_finite(), "lent");
        }
        assert!(world.computer_state.cost_reduction[0].is_none(), "not the world's own");
        assert!(world.computer_state.catch_up[0].is_none(), "nor its bounds");
    }

    /// Loads the attributes and difficulty `player` reads: the table's and the game's, with
    /// what its file or scenario effects set on it (`computer::variables`). No table is copied
    /// while neither the player nor the last one loaded has an attribute of its own.
    pub(crate) fn load_player(&mut self, world: &World<'_>, player: u8) {
        self.difficulty = world.ai_variables.level(player).unwrap_or(self.base_difficulty);
        let listed = world.ai_variables.lists(player);
        if !listed && !self.overridden {
            return;
        }
        let tables = (&mut self.attributes, self.base);
        world.ai_variables.apply(player, tables, &mut self.difficulty, &mut self.direct);
        self.overridden = listed;
        assert!(self.overridden || self.attributes == *self.base, "the table's when plain");
        assert!(player != 0 || !listed, "the world is no computer player");
    }

    /// These computer players with `player`'s own attributes loaded ([`Computers::load_player`]),
    /// for work outside its step, where the player loaded last is any or none: a copy, made as
    /// a game starts and not in a tick's course.
    fn tuned(&self, world: &World<'_>, player: u8) -> Self {
        assert!(player != 0, "the world is no computer player");
        let mut own = self.clone();
        own.load_player(world, player);
        assert!(own.overridden || own.attributes == *own.base, "the table's when plain");
        own
    }

    /// The attack re-timings Set AI Variable's case 6 posted (`SetNextAttackTime` 0043dd2f,
    /// called by 005b0581 with the effect's time): each player's next attack, timed from then
    /// with its new attributes, the first attack's range before its first think is over
    /// (`+0xef5`) and the later ones' after. The effect has it done at once
    /// ([`World::retime_attacks`]). Returns how many were re-timed.
    fn take_retimes(&mut self, world: &mut World<'_>) -> u32 {
        if !world.ai_variables.any() {
            return 0;
        }
        let (posted, at) = world.ai_variables.take_retimes();
        let mut retimed = 0u32;
        for (slot, asked_ms) in at.iter().enumerate().skip(1) {
            if posted >> slot & 1 == 0 {
                continue;
            }
            let Some(mut computer) = world.computer_state.players[slot] else { continue };
            self.load_player(world, computer.player);
            let initial = !computer.thought;
            computer.attack_ms = self.next_attack_ms(world, computer.player, *asked_ms, initial);
            // The later attack's branch of `SetNextAttackTime` (0043dd2f) sets `+0xf05` itself.
            computer.attacked_once |= !initial;
            world.computer_state.players[slot] = Some(computer);
            retimed += 1;
        }
        assert!(retimed <= posted.count_ones(), "at most those posted");
        assert_eq!(world.ai_variables.take_retimes().0, 0, "emptied");
        retimed
    }

    /// Empties the world's hit mailboxes into the computer players (slot 33, 0043163c): the
    /// time of the last hit and the building and citizen flags (the war state an enemy's hit
    /// sets is the world's, at once: [`World::note_hit`]). The original notes a hit as it lands;
    /// the mailbox holds it until the computer players step, later in the same tick.
    fn take_hits(&self, world: &mut World<'_>) {
        self.start(world);
        let state = &mut world.computer_state;
        for (mailbox, computer) in state.hits.iter_mut().zip(&mut state.players) {
            let hit = core::mem::take(mailbox);
            let Some(computer) = computer.as_mut() else { continue };
            if !hit.taken {
                continue;
            }
            computer.hit_ms = hit.at_ms;
            computer.hit_building |= hit.building;
            computer.hit_citizen |= hit.citizen;
            assert!(computer.hit_ms == hit.at_ms, "the last hit's time");
        }
        assert!(world.computer_state.hits.iter().all(|h| !h.taken), "emptied");
    }

    /// Takes the user's `dbaiunittargeting` (`computer::targeting::load`) in place of the
    /// 1.13 values the players start with.
    pub fn set_targeting(&mut self, rows: [targeting::Row; targeting::ROWS]) {
        assert!(rows.iter().all(|r| r.commit != 0), "the loader refuses a zero commitment");
        self.targeting = rows;
        assert_eq!(self.targeting, rows, "taken");
    }

    /// What the world asks (`crate::participants`): in the tick's pass, when due, the next
    /// computer player thinks (`FUN_0042f395`).
    pub fn step(&mut self, world: &mut World<'_>) {
        self.start(world);
        match world.asked() {
            // `start` has lent it. The costs' reductions and the catch-up bounds go with it: the
            // original's hook reads them from the player whenever it is asked (`AdjustCost`
            // 00430fbd), also for a citizen lost as a loaded game's first units move.
            Asked::Kit => {
                self.lend_cost_reduction(world);
                return;
            }
            // The sweep's hand-over, the answers to attacks and the scenario's groups.
            Asked::Answers => {
                self.take_swept(world);
                let answered = self.take_attack_answers(world);
                self.take_scenario_orders(world);
                assert!(!world.combat.hits.waiting(), "every answer ran: {answered}");
                assert!(world.scenario_orders.is_empty(), "every group asked for formed or not");
                return;
            }
            Asked::Pass => {}
        }
        self.lend_cost_reduction(world);
        self.take_swept(world);
        self.take_hits(world);
        self.take_epoch_attacks(world);
        self.take_retimes(world);
        self.take_scenario_orders(world);
        self.take_wonder_notices(world);
        self.take_attack_answers(world);
        let now = world.now_milliseconds();
        assert!(self.interval_ms >= 1, "the scheduler moves on");
        let state = &mut world.computer_state;
        if now < state.next_ms {
            return;
        }
        for _ in 0..PLAYER_COUNT_MAX {
            state.cursor = (state.cursor + 1) % 17;
            if state.players[usize::from(state.cursor)].is_some() {
                break;
            }
        }
        state.next_ms = now + self.interval_ms;
        let cursor = usize::from(state.cursor);
        let Some(kept) = &mut state.players[cursor] else { return };
        let computer = world.spare.take().expect("nobody thinks");
        computer.take_over(kept);
        // What others add to the demand or take off it meanwhile gathers in the world's copy,
        // from 0 (`demand::settle`).
        kept.demand = [0; demand::DEMANDED];
        // The thinking player's state is held apart from the world until it is put back, so a
        // death meanwhile waits for the hook's end (`computer::kill_answer`).
        world.thinking = true;
        // The first think sets the player up whatever its state, with its draws.
        let owner = computer.player;
        self.load_player(world, owner);
        self.first_think(computer, world, now);
        // A player out of the game (`+0x467`) or with nothing on its unit list (`+0x450`) only
        // deletes its attack groups (`CleanUpAttackGroups_0046fcf9`).
        let plays = !world.out(owner) && world.owner_list(owner).next().is_some();
        if world.player(owner).is_some() && plays {
            self.think(computer, world, now);
        } else if world.ai_toggle(owner, crate::world::AI_ACTIVE) {
            groups::clean_up(world, owner);
        }
        // The think's last step, defeated or not, under the Active toggle (`swept`).
        if world.ai_toggle(computer.player, crate::world::AI_ACTIVE) {
            Self::kill_swept(computer, world);
        }
        // A citizen the think killed, a price it was given back: the held state takes what they
        // did to the demand before it goes back.
        demand::settle(computer, world);
        site_handoff::take_refiled(computer, world);
        let kept = world.computer_state.players[cursor].as_mut().expect("the copy left behind");
        kept.take_over(computer);
        world.spare = Some(computer);
        world.thinking = false;
        assert!(world.computer_state.next_ms > now);
        assert!(cursor < PLAYER_COUNT_MAX);
    }

    /// The units this tick's path-manager sweep handed to their players (slot 43,
    /// `EEComputerPlayer` 0043f4ed): each computer player lists its own, and tells its combat
    /// manager of a citizen or a fishing boat (`u+0x347`, `RecordAttackOnUnit_0046fd28` with 1;
    /// `computer::respond`). That call answers the attack before it returns, so before the next
    /// unit is listed: a citizen the answer lets go (`FUN_00430d40`) stands on the list between
    /// two units handed over, and dies between them.
    fn take_swept(&mut self, world: &mut World<'_>) {
        self.start(world);
        // Taken once a tick: as the sweep runs when the world calls the players from inside
        // its step, else at their step.
        if world.swept_taken == world.tick() {
            return;
        }
        world.swept_taken = world.tick();
        let handed = world.paths().handed().len();
        for at in 0..handed {
            let id = world.paths().handed()[at];
            let Some(owner) = world.unit(id).map(|u| usize::from(u.owner)) else { continue };
            let Some(computer) = &world.computer_state.players[owner] else { continue };
            assert_eq!(usize::from(computer.player), owner, "the owner's computer player");
            world.swept.push(computer.player, id);
            if let Some((player, tile, cell, weight)) = respond::swept_hit(world, id) {
                if world.record_attack(player, tile, cell, weight) {
                    let answered = self.take_attack_answers(world);
                    assert!(answered >= 1, "the attack just counted is answered");
                }
            }
        }
        assert!(handed <= crate::paths::REPEATS_MAX);
    }

    #[cfg(test)]
    pub(crate) fn take_swept_for_test(&mut self, world: &mut World<'_>) {
        self.take_swept(world);
    }

    #[cfg(test)]
    pub(crate) fn swept_for_test<'w>(
        &self,
        world: &'w World<'_>,
        player: u8,
    ) -> impl Iterator<Item = u32> + 'w {
        let entries = world.swept.entries().iter();
        entries.filter(move |(p, _)| *p == player).map(|(_, id)| *id)
    }

    /// Player `player`'s computer state, the world's once started.
    #[cfg(test)]
    pub(crate) fn computer(&self, world: &World<'_>, player: u8) -> Computer {
        let state = &world.computer_state;
        let slot = usize::from(player);
        let held = if state.started { state.players[slot] } else { self.fresh(slot) };
        held.expect("a computer player")
    }

    /// Puts a computer player's state back into the world, starting it.
    #[cfg(test)]
    fn put(&self, world: &mut World<'_>, computer: Computer) {
        self.start(world);
        world.computer_state.players[usize::from(computer.player)] = Some(computer);
    }

    /// Continues an FNV-1a `hash` over what the computer players are given rather than what
    /// they change, which the world's checksum covers (`World::computer_state`): the slots they
    /// play, the difficulty and the deathmatch flag, the roster, the targeting rows and the
    /// attributes. Peers set up alike hash alike; one given other data parts at once.
    pub fn hash(&self, mut hash: u64) -> u64 {
        let mut write = |word: u32| {
            for byte in word.to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        let difficulty = match self.base_difficulty {
            Difficulty::Easy => 0u32,
            Difficulty::Medium => 1,
            Difficulty::Hard => 2,
            Difficulty::Other => 3,
        };
        write(self.mask);
        let presets = u32::from(self.deathmatch) << 8 | u32::from(self.unlimited) << 9;
        write(difficulty | presets | self.map_characteristics << 16);
        write(self.interval_ms);
        // A random-map game's nations: which files it has (a scenario's hash stays as it was).
        if let Some(nations) = self.nations {
            let found = (0..nations::NATION_COUNT).filter_map(|at| nations.of(at).map(|_| at));
            write(found.fold(1 << 31, |m, at| m | 1 << at));
            write(u32::try_from(nations.powers.len()).unwrap_or(u32::MAX));
        }
        let roster = &self.roster;
        write(u32::from(roster.citizen) | u32::from(roster.town_center) << 16);
        let classes = [roster.house, roster.barracks].into_iter().chain(roster.soldiers);
        classes.for_each(|c| write(c.map_or(u32::MAX, u32::from)));
        for row in &self.targeting {
            [
                row.attacking_self,
                row.in_range,
                row.faster,
                row.stronger,
                row.family,
                row.proximity,
                row.stationary,
                row.commit,
            ]
            .into_iter()
            .for_each(|v| write(u32::from_ne_bytes(v.to_ne_bytes())));
        }
        for attribute in self.base {
            write(u32::from_ne_bytes(attribute.first.to_ne_bytes()));
            write(u32::from_ne_bytes(attribute.second.to_ne_bytes()));
            write(attribute.third.to_bits());
        }
        assert!(self.interval_ms > 0, "a scheduler");
        assert!(self.mask & 1 == 0, "the world is no computer player");
        hash
    }

    /// An attribute's value for the difficulty: per difficulty, the first, second or third. A
    /// number that is none of the three takes the population limit's (98) second (00431163), the
    /// others' third (`ReplenishShips` 004779fa).
    pub(super) fn by_difficulty(&self, id: usize) -> f32 {
        let a = self.attributes[id];
        let value = match self.difficulty {
            Difficulty::Easy => a.first as f32,
            Difficulty::Medium => a.second as f32,
            Difficulty::Other if id == LIMIT_SHARE => a.second as f32,
            Difficulty::Hard | Difficulty::Other => a.third,
        };
        assert!(value.is_finite());
        assert!(id < ATTRIBUTE_COUNT);
        value
    }

    /// An attribute's whole value for the difficulty, as `Initialize` (00431697, disassembled)
    /// copies it into an integer field: the first or second integer, or `_ftol` (0053ba92) of
    /// the float for hard, truncated toward zero. The minute-valued fields then multiply this
    /// by 60000 as integers, so a hard 2.5 minutes is two minutes, not two and a half.
    /// Every reader of these asks for 0, then for 1, and else takes the third (0043de7c,
    /// 004775f3, 004808d5, 0048098a).
    pub(super) fn whole_by_difficulty(&self, id: usize) -> i32 {
        let a = self.attributes[id];
        let value = match self.difficulty {
            Difficulty::Easy => a.first,
            Difficulty::Medium => a.second,
            Difficulty::Hard | Difficulty::Other => crate::scalar::X87::load(a.third).truncate(),
        };
        assert!(id < ATTRIBUTE_COUNT, "an attribute");
        assert!(
            matches!(self.difficulty, Difficulty::Easy | Difficulty::Medium)
                || f64::from(value).abs() <= f64::from(a.third).abs()
        );
        value
    }

    /// A two-slot modifier as the original returns it on the x87 stack (`FUN_00430feb`,
    /// `FUN_004310f9`, `GetResearchIntervalModifier` 0043118f): easy and hard `fild` the
    /// percentage and `fmul` 0.01f, unrounded; medium, and any other number, is `fld1`.
    fn modifier_x87(&self, id: usize) -> crate::scalar::X87 {
        use crate::scalar::X87;
        let a = self.attributes[id];
        let modifier = match self.difficulty {
            Difficulty::Easy => X87::load_double(f64::from(a.first)) * 0.01f32,
            Difficulty::Medium | Difficulty::Other => X87::load(1.0),
            Difficulty::Hard => X87::load_double(f64::from(a.second)) * 0.01f32,
        };
        assert!(modifier.double().is_finite(), "a modifier");
        assert!(id < ATTRIBUTE_COUNT, "an attribute");
        modifier
    }

    /// A random number of minutes in an attribute's range, in milliseconds after `now`, scaled
    /// by a modifier left on the x87 stack. Whole minutes for the attack timer (`FUN_0043dd2f`,
    /// disassembled): `U(lo, hi)` (`FUN_005531c2`) `fimul`'d into the modifier, stored as `f32`
    /// and rounded by `fistp` to whole minutes, then times 60000 as integers. Fractional for the
    /// epoch timer (`SetNextEpochAdvanceTime` 0046de8c, disassembled): the draw (`FUN_005531a8`)
    /// stored, times the modifier, stored; then times or over attribute 94's factor, stored;
    /// then times 60000.0f, stored and rounded by `fistp`.
    fn minutes_after(
        &self,
        world: &mut World<'_>,
        now: u32,
        (range, whole): (usize, bool),
        (modifier, factor): (crate::scalar::X87, Option<(f32, bool)>),
    ) -> u32 {
        let a = self.attributes[range];
        let low = u32::try_from(a.first.max(0)).unwrap_or(0);
        let high = u32::try_from(a.second.max(a.first).max(0)).unwrap_or(low).max(low);
        let milliseconds = if whole {
            let drawn = world.random_integer(low, high);
            let minutes = (modifier * crate::scalar::X87::load_double(f64::from(drawn))).store();
            let minutes = u32::try_from(crate::scalar::round_ties_even(minutes).max(0));
            minutes.unwrap_or(0).saturating_mul(60_000)
        } else {
            #[allow(clippy::cast_precision_loss, reason = "minutes")]
            let drawn = world.random_range(low as f32, high as f32);
            let mut minutes = (modifier * drawn).store();
            match factor {
                Some((factor, false)) => minutes *= factor,
                Some((factor, true)) => minutes /= factor,
                None => {}
            }
            let rounded = crate::scalar::round_ties_even(minutes * 60_000.0).max(0);
            u32::try_from(rounded).unwrap_or(u32::MAX)
        };
        let after = now.saturating_add(milliseconds);
        assert!(after >= now);
        assert!(low <= high);
        after
    }

    /// The highest epoch of the human players (`HighestEpochOfLivingPlayers` 0046d436): it walks
    /// the players from slot 1 and keeps those whose slot 29 (`+0x74`, `IsHuman`) answers true,
    /// defeated or not; computer players never count, so with no human it is 0 **[sure]**.
    pub(super) fn highest_human_epoch(world: &World<'_>) -> u8 {
        let highest = (1..world.players_in_use())
            .filter(|p| world.is_human(*p))
            .filter_map(|p| world.player(p))
            .map(|p| p.epoch)
            .max()
            .unwrap_or(0);
        assert!(highest < crate::techs::EPOCH_COUNT, "an epoch");
        assert!(world.player_count() as usize <= PLAYER_COUNT_MAX, "player slots");
        highest
    }

    /// When to try the next epoch (`SetNextEpochAdvanceTime` 0046de8c): attribute 28's minutes
    /// by attribute 29's modifier; unless the Ignore toggle is on, multiplied by attribute 94's
    /// third (2.0) when the leading human is behind and divided by it when ahead.
    fn epoch_delay(&self, computer: &Computer, world: &mut World<'_>, now: u32) -> u32 {
        let own = world.player(computer.player).map_or(0, |p| p.epoch);
        let ignoring = world.ai_toggle(computer.player, crate::world::AI_IGNORE);
        let leader = if ignoring { own } else { Self::highest_human_epoch(world) };
        let factor = self.attributes[94].third;
        let factor = if factor.is_finite() && factor > 0.0 { factor } else { 1.0 };
        let factor = match leader.cmp(&own) {
            core::cmp::Ordering::Less => Some((factor, false)),
            core::cmp::Ordering::Greater => Some((factor, true)),
            core::cmp::Ordering::Equal => None,
        };
        assert!(factor.is_none_or(|(f, _)| f > 0.0), "a positive factor");
        assert!(leader != own || factor.is_none(), "level: no factor");
        self.minutes_after(world, now, (28, false), (self.epoch_frequency_modifier(), factor))
    }

    /// The epoch frequency modifier (`GetEpochFrequencyModifier` 004310f9): attribute 29's
    /// two-slot modifier, or in a deathmatch `+0xbec`, attribute 107's third times 0.01 stored
    /// as `f32` by the constructor (`Initialize` 00431697).
    fn epoch_frequency_modifier(&self) -> crate::scalar::X87 {
        let modifier = if self.deathmatch {
            crate::scalar::X87::load(self.epoch_scales()[2])
        } else {
            self.modifier_x87(29)
        };
        assert!(modifier.double().is_finite(), "a modifier");
        assert!(!self.deathmatch || modifier.double() >= 0.0 || self.attributes[107].third < 0.0);
        modifier
    }

    /// Attribute 107's three scales as the constructor stores them (`+0xbe4`, `+0xbe8`,
    /// `+0xbec`): each value times 0.01 on the stack, stored as `f32`; the third is a float.
    fn epoch_scales(&self) -> [f32; 3] {
        use crate::scalar::X87;
        let a = self.attributes[107];
        let scales = [
            (X87::load_double(f64::from(a.first)) * 0.01f32).store(),
            (X87::load_double(f64::from(a.second)) * 0.01f32).store(),
            (X87::load(a.third) * 0.01f32).store(),
        ];
        assert!(scales.iter().all(|s| s.is_finite()), "finite scales");
        assert!((scales[0] >= 0.0) == (a.first >= 0) || a.first == 0, "the first's sign");
        scales
    }

    /// The catch-up's bounds in milliseconds (`ScheduleEpochCatchUp` 00431533), which the
    /// world draws between when a human reaches an epoch other than 9 (`computer::new_epoch`):
    /// attribute 102's first and second (`+0xd68`, `+0xd6c`) times 60000 as integers, the top
    /// then scaled by attribute 107 for the difficulty (`+0xbe4` easy, `+0xbe8` hard, `+0xbec`
    /// in a deathmatch whatever the difficulty), as `(float)top · scale`, rounded by `fistp`.
    fn catch_up_bounds(&self) -> (u32, u32) {
        let a = self.attributes[102];
        let scales = self.epoch_scales();
        let scale = match self.difficulty {
            _ if self.deathmatch => Some(scales[2]),
            Difficulty::Easy => Some(scales[0]),
            Difficulty::Medium | Difficulty::Other => None,
            Difficulty::Hard => Some(scales[1]),
        };
        // The minutes held to the shipped table's order, so the products stay in range.
        let low = u32::try_from(a.first.clamp(0, 240)).unwrap_or(0) * 60_000;
        let top = u32::try_from(a.second.clamp(0, 240)).unwrap_or(0) * 60_000;
        // `fild`, `fmul` the scale, `fstp` as `f32`, then `fistp` (to even), disassembled.
        let high = scale.map_or(top, |scale| {
            let product = (crate::scalar::X87::load_double(f64::from(top)) * scale).store();
            u32::try_from(crate::scalar::round_ties_even(product).max(0)).unwrap_or(0)
        });
        let high = high.clamp(low, crate::world::RANDOM_INTEGER_MAX);
        assert!(low <= high, "bounds in order");
        assert!(high <= crate::world::RANDOM_INTEGER_MAX, "a range the generator draws");
        (low, high)
    }

    /// The first think's setup (`Think` 0043f91a, `+0xef5`), which comes before the tests of
    /// `+0x467` and `+0x450`: a player that starts with no unit makes its draws all the same.
    fn first_think(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        assert!(computer.player != 0, "the world does not think");
        let here = world.player(computer.player).is_some();
        if computer.thought || !here || !world.ai_toggle(computer.player, crate::world::AI_ACTIVE) {
            return;
        }
        // The first think marks the whole map explored for the player before anything
        // else (`MarkAllTilesExplored` 005190ae), so its searches know every site.
        mark_all_explored(world, computer.player);
        // The first think plans before it times anything (0043f954, then 0043f964), so the plan
        // sees the constructor's attack time, 0 (`+0xed8`, 00431697), which keeps citizen
        // training and the epoch's activity off whatever the stockpile. Unless a trigger has
        // timed the attack already (Set AI Variable's case 6, 005b0705): it never clears that,
        // and the plan sees it (Operation Sea Lion's player 4, against NeoEE's own code). Then
        // the plan, attack and expansion timers. The epoch is timed by the civilization manager's first update (`+0x79`).
        self.plan(computer, world, now);
        computer.plan_ms = self.next_plan_ms(now);
        computer.attack_ms = self.next_attack_ms(world, computer.player, now, true);
        computer.thought = true;
        // The epochs at the start are no advance to catch up with.
        computer.seen_epoch = Self::highest_human_epoch(world);
        self.first_expansion(computer, world, now);
        computer.island_ms = self.island_expansion_ms(now);
        // A random-map game's nation, before the extra resources (0043d3ab).
        self.pick_nation(computer, world);
        self.extra_resources(computer, world);
        // A deathmatch counts its buildings at once (`CheckBuildingCounts` 0046cd18), then
        // the defence commander makes its three start forces (00474a6f).
        if self.deathmatch {
            // The counts only ever set `+0x74`, so a save's mark stays.
            computer.counted |= self.check_building_counts(computer, world);
            for _ in 0..start_forces::FORCES {
                self.start_force(computer, world);
            }
        }
        assert!(computer.thought, "once");
    }

    /// One think after the first one's setup (`FUN_0043f91a`).
    fn think(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        assert!(world.player(computer.player).is_some(), "only players think");
        // A trigger can switch a computer player off (its Active toggle).
        if !world.ai_toggle(computer.player, crate::world::AI_ACTIVE) {
            return;
        }
        // A loaded game's centers are rebuilt at the first think after the load (`+0xf04`).
        let slot = usize::from(computer.player);
        if core::mem::take(&mut world.computer_state.rebuild[slot]) {
            // The set-up has picked them already when the file held none (slot 55, 0043d74b).
            if world.centers[slot].count == 0 {
                self.pick_centers(computer, world);
            }
            let _ = self.rebuild_centers(computer, world);
        }
        // A save since the last think (`+0xef6` clear, `crate::saving`) times the plan again.
        if core::mem::take(&mut computer.replan) {
            computer.plan_ms = self.next_plan_ms(now);
        }
        // Each step reads the queue with the sites the one before it lost filed.
        self.war(computer, world, now);
        if now >= computer.plan_ms {
            self.plan(computer, world, now);
            computer.plan_ms = self.next_plan_ms(now);
        }
        site_handoff::catch_up(computer, world);
        self.population(computer, world, now);
        site_handoff::catch_up(computer, world);
        self.expand(computer, world, now);
        site_handoff::catch_up(computer, world);
        self.economy(computer, world, now);
        site_handoff::catch_up(computer, world);
        self.military(computer, world, now);
        site_handoff::catch_up(computer, world);
        self.explore(computer, world, now);
        assert!(computer.thought);
        assert!(computer.plan_ms > now || now >= 1 << 31, "the next plan is ahead");
    }

    /// The think's cool-down (`FUN_0043f91a`): at war (`+0xa28`), with no attack goal counted
    /// (`+0xab4`, `crate::war`), and more than 60 s since its units were last hit
    /// (`now - +0xee0`, unsigned), back to contact (vtable `+0xa8(1)`, 004413f3), which makes
    /// the plan due, and the building and citizen flags cleared.
    fn war(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        let war = world.war(computer.player);
        if war.state == crate::war::AT_WAR
            && war.attack_goals == 0
            && now.wrapping_sub(computer.hit_ms) > 60_000
        {
            world.set_war_state(computer.player, crate::war::CONTACT);
            // A computer player's slot is its own (004413f3): a state that changes makes the plan
            // due at once (`+0xedc` = 0), so this same think plans again.
            computer.plan_ms = 0;
            computer.hit_building = false;
            computer.hit_citizen = false;
        }
        assert!(world.war(computer.player).state <= crate::war::AT_WAR, "three states");
        assert!(computer.player != 0, "the world does not think");
    }

    /// `SetNextAttackTime` (0043dd2f): when the next attack is due. Before the first think is
    /// over (`+0xef5` clear) the first: `U(attribute 1)` plus attribute 18's first times the
    /// game's span of epochs, times attribute 2's modifier (attribute 123's scale in a
    /// deathmatch); after it, a later one: `U(attribute 6)` plus attribute 22's third times the
    /// span, rounded, times attribute 7's modifier (attribute 122's). The product is stored as
    /// `f32`, rounded by `fistp`, held to attribute 19's first and second (`+0xd24`/`+0xd20`,
    /// `+0xcf8`/`+0xcf4`, both from attribute 19), then times 60000 after `now`.
    pub(super) fn next_attack_ms(
        &self,
        world: &mut World<'_>,
        player: u8,
        now: u32,
        initial: bool,
    ) -> u32 {
        use crate::scalar::X87;
        // The game options' epochs (`DAT_009187f4 - DAT_009187f0 + 1`); a world whose set-up
        // gave none (a test's) spans the player's tree.
        let tree = (world.starting_epochs[usize::from(player)], world.highest_epoch(player));
        let (start, end) = world.game_epochs.unwrap_or(tree);
        let span = i32::from(end) - i32::from(start) + 1;
        assert!(start < crate::techs::EPOCH_COUNT && end < crate::techs::EPOCH_COUNT, "epochs");
        let (range, extra, modifier) = if initial {
            let extra = self.attributes[18].first.wrapping_mul(span);
            let modifier = if self.deathmatch {
                X87::load(self.deathmatch_scale(123))
            } else {
                self.modifier_x87(2)
            };
            (1, extra, modifier)
        } else {
            let product = X87::load(self.attributes[22].third) * X87::load_double(f64::from(span));
            let modifier = if self.deathmatch {
                X87::load(self.deathmatch_scale(122))
            } else {
                self.modifier_x87(7)
            };
            (6, crate::scalar::round_ties_even(product.store()), modifier)
        };
        let a = self.attributes[range];
        let (low, high) = (a.first.clamp(0, 9999), a.second.clamp(0, 9999));
        let drawn = world.random_integer(low.unsigned_abs(), high.max(low).unsigned_abs());
        let total = i32::try_from(drawn).expect("small").wrapping_add(extra);
        let product = (modifier * X87::load_double(f64::from(total))).store();
        // The loader copies attribute 19 into both pairs; Set AI Variable sets the first
        // attack's with case 19 and the later attacks' with case 21 (`computer::variables`).
        let table = (self.base[19].first, self.base[19].second);
        let (least, most) = if initial {
            (self.attributes[19].first, self.attributes[19].second)
        } else {
            self.direct.later_bounds.unwrap_or(table)
        };
        let mut minutes = crate::scalar::round_ties_even(product);
        if minutes < least {
            minutes = least;
        }
        if most < minutes {
            minutes = most;
        }
        // The original adds as integers; past the clamp the minutes are small.
        #[allow(clippy::cast_sign_loss, reason = "the original's bits")]
        let at = (minutes.wrapping_mul(60_000) as u32).wrapping_add(now);
        assert!(!(0..=35_000).contains(&minutes) || at >= now, "ahead of the time");
        at
    }

    /// A deathmatch attack scale (`GetDeathmatchAttackFrequency` 00431097, attribute 122;
    /// `GetDeathmatchInitialAttackModifier` 004310c8, attribute 123): the difficulty's value
    /// times 0.01, stored as `f32` by the setup (00431697); the first two are integers, the
    /// third a float **[sure, disassembled 2026-12-03: 00432069 `fild` attribute 122's first,
    /// 0043207b `fild` its second, 00432089 `fld dword` its third, each `fmul` by the 0.01 the
    /// setup keeps on the stack, as for `+0xc3c`; attribute 123 alike from 00432097]**.
    fn deathmatch_scale(&self, id: usize) -> f32 {
        use crate::scalar::X87;
        let a = self.attributes[id];
        let value = match self.difficulty {
            Difficulty::Easy => X87::load_double(f64::from(a.first)),
            Difficulty::Medium => X87::load_double(f64::from(a.second)),
            Difficulty::Hard => X87::load(a.third),
            // Neither reader has a scale for any other number.
            Difficulty::Other => return 1.0,
        };
        // A scale Set AI Variable wrote is the field itself, unscaled (cases 122 and 123).
        let written = if id == 122 {
            self.direct.deathmatch_frequency
        } else {
            self.direct.deathmatch_initial
        };
        let slot = variables::slot(self.difficulty);
        let scale = written[slot].unwrap_or_else(|| (value * 0.01f32).store());
        assert!(id == 122 || id == 123, "the deathmatch attack attributes");
        assert!(scale.is_finite(), "a finite scale");
        scale
    }

    /// When island expansion is due (`SetNextIslandExpansionTime` 0043deb4): attribute 121 by
    /// difficulty in minutes (`+0xec8..+0xed0`; the hard value `_ftol`'d from the third), times
    /// 60000, after `now`. For any other number `GetIslandExpansionTimer` (004311f0) answers 60,000,
    /// which are taken for minutes too.
    fn island_expansion_ms(&self, now: u32) -> u32 {
        let a = self.attributes[121];
        let minutes = match self.difficulty {
            Difficulty::Easy => a.first,
            Difficulty::Medium => a.second,
            Difficulty::Hard => crate::scalar::X87::load(a.third).truncate(),
            Difficulty::Other => 60_000,
        };
        // The original adds the two as integers, wrapping.
        #[allow(clippy::cast_sign_loss, reason = "the bits, as the original's add takes them")]
        let at = (minutes.wrapping_mul(60_000) as u32).wrapping_add(now);
        assert!(!(0..=35_000).contains(&minutes) || at >= now, "ahead of the time");
        assert!(!(0..=35_000).contains(&minutes) || at - now <= 35_000 * 60_000, "within");
        at
    }

    /// The first think's extra resources: attribute 101's first (`+0xe14`, "Computer Player
    /// Extra Resources", 100) added to the gold and iron stockpiles (`+0xb04`, `+0xb08`,
    /// `notes/economy.md` 1.1), with no statistic.
    fn extra_resources(&self, computer: &Computer, world: &mut World<'_>) {
        let extra = self.attributes[101].first;
        let player = world.player_state_mut(computer.player);
        for slot in [5, 6] {
            player.stockpile[slot] = player.stockpile[slot].wrapping_add(extra);
        }
        assert!(computer.thought, "on the first think");
        assert!(computer.player != 0, "the world gets none");
    }

    /// When the next plan is due (`SetNextPlanTime` 0043dcf4, disassembled): attribute 68's
    /// seconds (`+0xc5c`, a float) `fmul` 1000.0f, `fiadd` the time, stored as `f32` (`fstps`)
    /// and rounded by `fistp`. The store rounds the sum to the float grid, so past about 4.7
    /// hours (2^24 ms) the plan falls on even milliseconds, and past 2^31 ms `fistp` gives the
    /// integer indefinite, 0x80000000, as here.
    pub(crate) fn next_plan_ms(&self, now: u32) -> u32 {
        // The setup copies the third value (`DAT_008d0990`); the table's first is 0. Set AI
        // Variable writes the float field itself (case 68). Both are held to a second
        // **[port: the original takes any float]**.
        let seconds = self.direct.plan_seconds.unwrap_or(self.attributes[68].third).max(1.0);
        let time = crate::scalar::X87::load_double(f64::from(now));
        let sum = (crate::scalar::X87::load(seconds) * 1000.0f32 + time).store();
        let rounded = crate::scalar::X87::load(sum).round();
        #[allow(clippy::cast_sign_loss, reason = "fistp's bits, read unsigned as the timer is")]
        let at = rounded as u32;
        assert!(seconds >= 1.0, "at least a second");
        assert!(at > now || now >= 1 << 31, "ahead of the time");
        at
    }
}

mod abandoned;
mod afflicted;
pub(crate) mod aid;
mod air_members;
mod air_orders;
mod air_sites;
mod air_strike;
mod analyzers;
pub(crate) mod area_groups;
mod assign;
mod at_hand;
pub(crate) mod attack_choice;
mod attack_group;
pub(crate) mod attack_regions;
mod beside_lists;
pub use beside_lists::COUNT_AT;
pub use build::counted_kinds;
mod beside_save;
mod bonzai;
mod breach;
pub(crate) mod build;
mod cancel;
mod casters;
pub(crate) mod centers;
pub mod chat;
mod choke_towers;
mod civic_spots;
pub(crate) mod claim;
mod cluster_point;
mod defense;
mod demand;
mod economy;
mod enemies_near;
mod epoch_attack;
pub(crate) mod expansion;
pub(crate) mod explore;
mod favorites;
pub(crate) mod file_tuning;
mod food;
pub(crate) mod forests;
mod formation;
pub(crate) mod gatherers;
pub(crate) mod groups;
pub use groups::Place;
pub use groups::store::Landed;
mod guard_lists;
pub(crate) mod idle_hook;
mod idle_placement;
mod improvements;
pub(crate) mod influence;
pub(crate) mod intelligence;
mod island;
mod keep_outs;
pub(crate) mod kill_answer;
pub(crate) mod land_reach;
pub(crate) mod land_route;
mod landing;
pub(crate) mod loaded;
mod location_object;
mod member_order;
mod military;
mod minerals;
pub mod nations;
pub(crate) mod new_epoch;
pub(crate) mod older;
pub(crate) mod older_explorers;
mod order_unit;
pub mod outlook;
pub(crate) mod personnel;
mod planting;
mod population;
pub(crate) mod prophets;
pub(crate) mod reach;
pub(crate) mod records;
mod repairs;
pub(crate) mod research;
pub(crate) mod respond;
mod retask;
mod reuse;
mod saved_groups;
mod saved_record;
pub(crate) mod scenario_ai;
mod sea_post;
mod sea_split;
pub(crate) mod sectors;
mod selector;
mod shore;
mod site_handoff;
mod spots;
pub mod standing;
mod start_forces;
pub(crate) mod swept;
pub mod targeting;
mod task_target;
pub(crate) mod tasks;
mod threatened;
pub(crate) mod tower_sites;
pub(crate) mod town_threat;
pub(crate) mod towns;
mod training;
pub(crate) mod transport_group;
mod upgrades;
pub(crate) mod variables;
pub(crate) mod wall_plans;
pub(crate) mod wall_route;
pub(crate) mod walls;
pub(crate) mod wonder_response;

/// The starting-resources preset (`dbstartingresources` position, the options' `+0x3ec`,
/// `DAT_009187fc`) that makes a game a deathmatch.
pub const DEATHMATCH_RESOURCES: u32 = 4;
/// The preset whose computer players plan every activity (`IsGameTypeFive` 00431156).
pub const UNLIMITED_RESOURCES: u32 = 5;

/// Whether a game is a deathmatch (`IsDeathmatchGame` 00431141): its starting-resources preset
/// (`DAT_009187fc`, the options' `+0x3ec`) is 4 and the options' flag `+0x409`
/// (`DAT_00918819`) is clear: the game was not set up from a scenario's file
/// (`crate::scenario_game`), so a generated map's passes false.
pub fn is_deathmatch(resources: u32, flag_409: bool) -> bool {
    let deathmatch = resources == DEATHMATCH_RESOURCES && !flag_409;
    assert!(!deathmatch || resources == 4, "only preset 4");
    assert!(!deathmatch || !flag_409, "the flag turns it off");
    deathmatch
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// The attributes the tests run with: the defaults `notes/computer_players.md` 2.3 gives.
    pub(super) fn attributes() -> [Attribute; ATTRIBUTE_COUNT] {
        let mut a = [Attribute::default(); ATTRIBUTE_COUNT];
        let set = |a: &mut [Attribute; ATTRIBUTE_COUNT],
                   id: usize,
                   first: i32,
                   second: i32,
                   third: f32| {
            a[id] = Attribute { first, second, third };
        };
        set(&mut a, 1, 20, 40, 0.0);
        set(&mut a, 2, 290, 30, 0.0);
        set(&mut a, 3, 0, 0, 0.45);
        set(&mut a, 6, 14, 17, 0.0);
        set(&mut a, 19, 0, 299, 0.0);
        set(&mut a, 11, 80, 110, 200.0);
        set(&mut a, 12, 60, 40, -1.0);
        set(&mut a, 13, 80, 80, -1.0);
        set(&mut a, 87, 30, 60, -1.0);
        set(&mut a, 7, 140, 90, 0.0);
        set(&mut a, 28, 50, 70, 0.0);
        set(&mut a, 29, 150, 75, 0.0);
        for (id, value) in (55..=63).zip([200, 1, 200, 1, 300, 120, 80, 1, 120]) {
            set(&mut a, id, value, 0, 0.0);
        }
        set(&mut a, 64, 100, 0, 0.0);
        set(&mut a, 65, 30, 0, 0.0);
        set(&mut a, 66, 4, 0, 0.0);
        set(&mut a, 68, 0, 0, 30.0);
        set(&mut a, 106, 1, 3, 0.0);
        set(&mut a, 92, 0, 0, 2.4);
        set(&mut a, 93, 0, 0, 0.6);
        set(&mut a, 98, 70, 90, 140.0);
        set(&mut a, 14, 36, 0, 0.0);
        set(&mut a, 97, 600, 400, 200.0);
        // A cost reduction of 100 percent, so these players pay in full; the shipped tables
        // give 1, a hundredth (`the_cheat_toggle_scales_a_computer_player_s_costs`).
        set(&mut a, 67, -1, -1, 100.0);
        set(&mut a, 96, 100, 100, 0.0);
        a
    }

    /// A 64-tile map with a gold mine class (5), a Capitol (41), a Settlement (43), the Copper
    /// wall (467) and gate (473), each built by citizens for wood.
    fn estate_fixture() -> Fixture {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes.resize(474, crate::classes::Class::default());
        let tree = fixture.classes[3];
        fixture.classes[5] =
            crate::classes::Class { resource_type: 5, resource_amount: 100, ..tree };
        let town_center = fixture.classes[4];
        fixture.classes[41] = crate::classes::Class { tech_id: 0, ..town_center };
        let building = |tech_id: i32, tile_size: u32, unit_class: i32| crate::classes::Class {
            tech_id,
            tile_size,
            unit_class,
            hit_points: 100,
            resource_type: 0,
            ..town_center
        };
        fixture.classes[43] = building(9300, 2, 0);
        fixture.classes[467] = building(9400, 1, 2);
        fixture.classes[473] = building(9500, 1, crate::behavior::gates::GATE_CLASS);
        for (id, object, wood) in [(9300, 43, 10), (9400, 467, 1), (9500, 473, 5)] {
            fixture.techs.push(crate::techs::Tech {
                id,
                costs: [0, 0, 0, wood, 0, 0, 0],
                build_milliseconds: 1000,
                object,
                producers: [2, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            });
        }
        // The Copper wall is a wall piece (unit set 9), which a gate is built over.
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        fixture.sets[9][467 / 64] = 1 << (467 % 64);
        fixture
    }

    pub(super) fn estate_roster() -> Roster {
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] }
    }

    /// The first think marks the whole map explored for the computer player
    /// (`MarkAllTilesExplored` 005190ae): a gold mine far beyond its town center's sight, and
    /// every other tile of the map, counts as explored from its first second, unseen (counter
    /// 1); the other player, whom no computer plays, explores nothing. The same twice.
    #[test]
    fn the_first_think_explores_the_whole_map() {
        let attributes = attributes();
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = estate_fixture();
            let mut world = fixture.world(7);
            world.spawn(1, 4, 20.5, 32.5, None).unwrap();
            let far = world.spawn(0, 5, 57.5, 32.5, None).unwrap();
            let tile = world.unit(far).unwrap().tile();
            assert!(!world.explored(1, tile), "beyond its sight before the first think");
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
            world.step_with(&mut |w| computers.step(w));
            assert!(computers.computer(&world, 1).thought, "player 1 has thought");
            let side = world.map().side();
            let on_map = |x: u32, y: u32| world.map().tile(x, y).is_some_and(|t| t.on_map);
            let all =
                (0..side).all(|y| (0..side).all(|x| !on_map(x, y) || world.explored(1, (x, y))));
            assert!(all, "every tile of the map explored");
            assert_eq!(world.map().visibility(1, tile.0, tile.1), 1, "explored, not seen");
            assert!(!world.explored(2, tile), "no computer plays player 2");
            runs.push(computers.hash(world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// A computer player that starts with nothing is set up at its first think like any other,
    /// with its draws (`Think` 0043f91a makes the first think's block before it asks for a unit),
    /// and goes no further: no later plan.
    #[test]
    fn a_player_with_no_unit_still_makes_its_first_think() {
        let attributes = attributes();
        let mut fixture = estate_fixture();
        let mut world = fixture.world(7);
        world.spawn(2, 4, 20.5, 32.5, None).unwrap();
        assert!(world.owner_list(1).next().is_none(), "nothing of its own");
        let roster = estate_roster();
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let before = world.random_state();
        world.step_with(&mut |w| computers.step(w));
        let first = computers.computer(&world, 1);
        assert!(first.thought, "set up");
        assert!(first.attack_ms > 0 && first.plan_ms > 0, "timed");
        assert_ne!(world.random_state(), before, "the first attack's time is drawn");
        for _ in 0..700 {
            world.step_with(&mut |w| computers.step(w));
        }
        assert_eq!(computers.computer(&world, 1).plan_ms, first.plan_ms, "no further");
    }

    /// An attack a trigger has timed before the first think (Set AI Variable's case 6) is far off
    /// to the first plan, which nothing clears it for (`Think` 0043f91a): with food at hand it
    /// trains citizens at once, as Operation Sea Lion's player 4 does. The first think then draws
    /// the attack's time again.
    #[test]
    fn a_first_plan_sees_an_attack_a_trigger_timed() {
        let attributes = attributes();
        let mut fixture = estate_fixture();
        let mut world = fixture.world(7);
        world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 100_000, 100_000, 100_000, 100_000, 100_000]);
        let mut computers =
            Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
        computers.start(&mut world);
        assert_eq!(computers.computer(&world, 1).attack_ms, 0, "the constructor's");
        let thirty = variables::Values { first: 30, second: 30, float: 0.0 };
        assert!(world.ai_variables.set(1, 6, thirty, (1, 0)));
        assert_eq!(computers.take_retimes(&mut world), 1, "player 1 re-timed");
        let timed = computers.computer(&world, 1);
        assert!(!timed.thought && timed.attack_ms >= 20 * 60_000, "far off, before a thought");
        world.step_with(&mut |w| computers.step(w));
        let first = computers.computer(&world, 1);
        assert!(first.thought, "player 1 has thought");
        assert_eq!(first.activities >> 3 & 1, 1, "training in the first plan");
    }

    /// The first plan sees the constructor's attack time, 0 (`+0xed8`, 00431697), so it leaves
    /// citizen training (activity 3) off however much food there is; the next plan, with the
    /// attack timed far ahead, turns it on.
    #[test]
    fn the_first_plan_trains_no_citizens() {
        let attributes = attributes();
        let mut fixture = estate_fixture();
        let mut world = fixture.world(7);
        world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 100_000, 100_000, 100_000, 100_000, 100_000]);
        let mut computers =
            Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
        world.step_with(&mut |w| computers.step(w));
        let first = computers.computer(&world, 1);
        assert!(first.thought, "player 1 has thought");
        assert_eq!(first.activities >> 3 & 1, 0, "no training in the first plan");
        let mut again = first;
        again.attack_ms = u32::MAX;
        computers.plan(&mut again, &mut world, 60_000);
        assert_eq!(again.activities >> 3 & 1, 1, "training once the attack is far");
    }

    /// Resource centers and expansion: two gold mines near the base form one center, enabled,
    /// and one 37 tiles away another, not. Expansion enables it after attribute 97's 400 s on
    /// medium, not before. A citizen looking for somewhere to unload from the far mine, with no
    /// drop site within the 6-tile drop-off distance, plants a Settlement within 6 tiles of it
    /// (`computer::planting`), its build goal before the gathering; a second is not planted
    /// beside the first, and none at the near mine, whose town center is 4 tiles off. The
    /// centers survive a save, and two runs are the same game.
    #[test]
    fn computer_players_expand_to_new_towns() {
        let attributes = attributes();
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = estate_fixture();
            let mut world = fixture.world(31);
            world.set_war(1, 2, true);
            let hall = world.spawn(1, 4, 20.5, 32.5, None).unwrap();
            let citizen = world.spawn(1, 2, 18.5, 32.5, None).unwrap();
            let near = world.spawn(0, 5, 24.5, 32.5, None).unwrap();
            world.spawn(0, 5, 25.5, 33.5, None).unwrap();
            let far = world.spawn(0, 5, 57.5, 32.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 0, 100, 0, 0, 0]);
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
            let mut hashes = Vec::new();
            let mut before = [false; 2];
            for tick in 0..8200u32 {
                world.step_with(&mut |w| computers.step(w));
                hashes.push(computers.hash(world.checksum()));
                if tick == 7900 {
                    before =
                        [world.centers[1].centers[0].enabled, world.centers[1].centers[1].enabled];
                }
            }
            let centers = world.centers[1];
            let mut computer = computers.computer(&world, 1);
            computer.activities = 1 << 1;
            world.computer_state.players[1] = Some(computer);
            world.set_stockpile(1, [0, 0, 0, 100, 0, 0, 0]);
            let mut plant = |mine: u32, storage: Option<u32>| {
                let index = world.index_of(citizen).unwrap();
                let mode = crate::behavior::Mode::Resource;
                let resource = Some(mine);
                let target = crate::behavior::Target::Gather { resource, storage, mode };
                world.clear_goals(index);
                world.unit_mut(index).goal.target = target;
                world.plant_settlement(index)
            };
            let at_near = plant(near, Some(hall));
            let planted = plant(far, None);
            let again = plant(far, None);
            let settlement = world.units().iter().find(|u| u.class == 43).map(|u| u.tile());
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut other = estate_fixture();
            let mut loaded = other.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(loaded.centers, world.centers, "the centers as saved");
            crate::digest::assert_loaded(&loaded, &mut world);
            runs.push((hashes, centers, before, (at_near, planted, again), settlement));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (_, centers, before, (at_near, planted, again), settlement) = runs[0].clone();
        assert_eq!(centers.count, 2, "two clusters");
        let mut fixture = estate_fixture();
        let mut world = fixture.world(31);
        world.spawn(0, 5, 24.5, 32.5, None).unwrap();
        world.spawn(0, 5, 25.5, 33.5, None).unwrap();
        let near = centers::centre(&world, &centers.centers[0]);
        // Of the four tiles one from the middle, the library sort's partitions (the median
        // swapped into place, `crate::stl_sort`) leave (25, 32) first among the 121.
        assert_eq!(near, (25, 32), "beside the near mines' box middle, which a mine holds");
        assert_eq!(before, [true, false], "only the near center before 400 s");
        assert!(centers.centers[1].enabled, "expanded to the far center");
        assert!(!at_near && planted && !again, "one Settlement, at the far mine");
        let (x, y) = settlement.expect("a Settlement foundation");
        assert!((i64::from(x) - 57).pow(2) + (i64::from(y) - 32).pow(2) <= 36, "near the mine");
    }

    /// `RebuildResourceCenters` (0043fb96), as a load's first think runs it: with the near
    /// center A and the far one C (enabled by hand) picked, three gold mines appear. The first,
    /// two tiles from A's mines, joins A; the other two, 20 tiles out, are no center's, so the
    /// last founds one, disabled, which takes the other. Sorted nearest the base, the new center
    /// lies between A and C, both enabled, so it is enabled too. A second rebuild finds nothing
    /// new and changes nothing. A load sets the flag (`+0xf04`) for each computer player.
    #[test]
    fn a_rebuild_founds_centers_for_new_sites_and_bridges_them() {
        let attributes = attributes();
        let mut fixture = estate_fixture();
        let mut world = fixture.world(31);
        world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        world.spawn(1, 2, 18.5, 32.5, None).unwrap();
        world.spawn(0, 5, 24.5, 32.5, None).unwrap();
        world.spawn(0, 5, 25.5, 33.5, None).unwrap();
        world.spawn(0, 5, 57.5, 32.5, None).unwrap();
        let mut computers =
            Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
        for _ in 0..40 {
            world.step_with(&mut |w| computers.step(w));
        }
        assert_eq!(world.centers[1].count, 2, "A and C picked");
        world.centers[1].centers[1].enabled = true;
        let joining = world.spawn(0, 5, 26.5, 32.5, None).unwrap();
        let taken = world.spawn(0, 5, 40.5, 32.5, None).unwrap();
        let founding = world.spawn(0, 5, 41.5, 33.5, None).unwrap();
        let computer = computers.computer(&world, 1);
        assert_eq!(computers.rebuild_centers(&computer, &mut world), 1, "one founded");
        let centers = world.centers[1];
        assert_eq!(centers.count, 3, "A, the new one and C");
        assert!(centers.centers[0].contains(joining), "joined A");
        let made: Vec<u32> = centers.centers[1].site_ids().collect();
        assert_eq!(made, [founding, taken], "founded by the last, then the other");
        assert!(centers.list().iter().all(|c| c.enabled), "the new one bridged");
        assert_eq!(computers.rebuild_centers(&computer, &mut world), 0, "nothing new");
        assert_eq!(world.centers[1], centers, "unchanged");
        let mut bytes = std::vec![0u8; 1 << 22];
        let mut other = estate_fixture();
        let mut loaded = other.world(1);
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        let (read, played) = (&loaded.computer_state, &world.computer_state);
        assert!(read.started && read.players == played.players, "the players as saved");
        // The saved words are read on a megabyte of stack: the app loads on its main thread,
        // which has eight, and every slot's state together took more than four.
        let mut words = Vec::new();
        played.visit(&mut |word| words.push(word));
        let small = std::thread::Builder::new().stack_size(1 << 20);
        let reading = small.spawn(move || {
            let mut words = words.into_iter();
            let present = State::read(&mut || words.next(), None);
            assert_eq!(present, Some(Present { started: true, slots: 1 << 1 }));
            assert_eq!(words.next(), None, "every word");
        });
        reading.unwrap().join().unwrap();
        assert!(loaded.computer_state.rebuild[1], "a loaded computer player rebuilds");
        assert!(!loaded.computer_state.rebuild[2], "player 2 has no computer player");
    }

    /// The Airport's site (`FindAirportSite` 00466235): with the base at (20, 32) on the
    /// 64-tile map, the first tile of ring 5 is (15, 37), whose runway turns toward +x, so the
    /// rectangle from (14, 36), 13 by 5 (an Airport of 3, four runway pieces of 2), is tested
    /// and passes. A tree at (20, 38) blocks every top-row tile whose rectangle covers it, so
    /// the site moves along the row to (22, 37), the first whose rectangle starts past it.
    #[test]
    fn the_airport_site_is_the_first_ring_tile_whose_runway_fits() {
        let attributes = attributes();
        let mut fixture = estate_fixture();
        let town_center = fixture.classes[4];
        fixture.classes[0x42] = crate::classes::Class { tile_size: 3, ..town_center };
        fixture.classes[0xf0] = crate::classes::Class { tile_size: 2, ..town_center };
        let mut sites = Vec::new();
        for tree in [false, true] {
            let mut world = fixture.world(31);
            // The computer's placement asks for explored tiles; the test sees the whole map.
            world.set_sees_all(1, true);
            world.spawn(1, 4, 20.5, 32.5, None).unwrap();
            if tree {
                world.spawn(0, 3, 20.5, 38.5, None).unwrap();
            }
            let computers =
                Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            assert_eq!(computer.base, (20, 32), "the town center's tile");
            sites.push(computers.airport_site(&computer, &world));
        }
        assert_eq!(sites, [Some((15, 37)), Some((22, 37))]);
    }

    /// Walls: from epoch 2, a computer player at war pairs its town center with the enemy and
    /// plans the route from the enemy's Capitol (`Replan` 004982ac): the planner's query gives
    /// the sub-sector centres (53, 29), (41, 29), (29, 29), (17, 29), and `FindLine` (004985c9)
    /// joins our tile (20, 32), (29, 29), (41, 29) and the Capitol's (50, 32) with the Pather's
    /// bounded paths, 30 tiles along row 29 in the middle. A think later it lays a Copper wall
    /// square to the route 45% of the way along (steps 14 and 15, (34, 29) to (35, 29)): of the
    /// column of 21 tiles at x = 34, the run of 19 between the trees at its ends. It lays it as
    /// a person's wall order (`BuildWallLine` 00497c3f): ceil(18 x 0.1) = 2 builders, the free
    /// citizens nearest the column's top, each sent Idle (the first two), and the order's
    /// foundations shared between them (`FUN_00629859`), the earlier from the top, the later
    /// from the bottom. The later works the bottom piece from beside it, within
    /// the site reach. The gate goes up in the tick the last piece is finished, along the
    /// column over the five pieces in its middle, and the plans after it find no other line.
    /// The manager survives a save; two runs are the same game. In epoch 1 nothing is built. A
    /// piece of the line killed lets the list go.
    #[test]
    fn computer_players_wall_their_towns() {
        let mut runs = Vec::new();
        for (epoch, kill) in [(2u8, false), (2, false), (1, false), (2, true)] {
            crate::behavior::with_citizen_script(
                |fixture| {
                    *fixture = estate_fixture();
                    fixture.classes[2].inner_collision_sphere = 0.3;
                    fixture.classes[2].unit_class = 6;
                    // The town center is a building (unit class 2), as the game's is, so it is
                    // the citizens' drop site (`FindDropSite_005ff597` takes only drop-site
                    // classes, `IsDropSiteClass_00404aee`, since 84779dc8): without one the
                    // first citizen's wood had nowhere to go, it stood free, and the line took
                    // it in place of the third.
                    fixture.classes[4].unit_class = 2;
                    // The planner's route takes the Citizen class's allowance (class 32,
                    // `DAT_009418a0[32]`): the fixture's citizen.
                    fixture.classes[usize::from(crate::units::CITIZEN)] = fixture.classes[2];
                    // Trees stand in the path areas' way, so they make forests.
                    fixture.classes[3].blocks = true;
                },
                |world| runs.push(wall_run(world, epoch, kill)),
            );
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (_, pieces, gate, walls, laid) = runs[0].clone();
        let column: Vec<(u32, u32)> =
            (20..=38).filter(|y| !(27..=31).contains(y)).map(|y| (34, y)).collect();
        assert_eq!(pieces, column, "a column across the route, its middle a gate");
        assert_eq!(gate, (27..=31).map(|y| (34, y)).collect::<Vec<_>>(), "the gate's five parts");
        assert_eq!((walls.gate, walls.line), ((34, 29), [(0, 0); 2]), "gated");
        // The standing gate's tile is the gate's own sub-sector, so plans go on every 30 seconds;
        // the ninth to find no other line lets the pair go (00499e20).
        assert_eq!((walls.count, walls.attempt), (0, 0), "the pair let go after nine");
        // Two of the three citizens build it, the earlier from the top and the later from the
        // bottom; which two follows from where their work had taken them by then (sorted by
        // whole-tile distance, `FUN_00491382` with `FUN_0048e894`).
        let laid = laid.expect("a line was laid");
        let from = |end: (u32, u32)| laid.iter().find(|sites| sites.first() == Some(&end));
        let top = from((34, 20)).expect("the earlier builder from the top");
        let bottom = from((34, 38)).expect("the later builder from the bottom");
        assert_eq!(laid.iter().filter(|sites| sites.is_empty()).count(), 1, "one builds none");
        assert_eq!(top.len() + bottom.len(), 19 + 1, "each piece once, the middle twice");
        assert!(runs[2].1.is_empty() && runs[2].2.is_empty(), "no walls before epoch 2");
        // A piece of the line killed lets go of the list (`FUN_00499c79`, checked in the run):
        // the gate comes only from a later line, laid again across the gap.
        assert_ne!(runs[3].0, runs[0].0, "another game");
    }

    /// The finished pieces, the gate's parts and the manager after 7200 ticks of the wall
    /// test, and each citizen's build queue as tiles when the line was laid.
    #[allow(clippy::type_complexity, reason = "a test's record")]
    fn wall_run(
        world: &mut World<'_>,
        epoch: u8,
        kill: bool,
    ) -> (Vec<u64>, Vec<(u32, u32)>, Vec<(u32, u32)>, walls::Walls, Option<[Vec<(u32, u32)>; 3]>)
    {
        let attributes = attributes();
        world.set_war(1, 2, true);
        // The wall builder's placement test asks for explored tiles; the test sees the map.
        world.set_sees_all(1, true);
        world.set_epoch(1, epoch);
        // A Capitol: the one building the first think pairs for walls (004307a7).
        world.spawn(1, crate::garrison::CAPITOL, 20.5, 32.5, None).unwrap();
        // A fighter on it, so that the base (the first unit not a building the unit manager
        // registers, `computer::records`) is its tile.
        world.spawn(1, 1, 20.5, 32.5, None).unwrap();
        // A tree at each end of the column: the line's run lies between them (`FindLine` cuts
        // runs between forests, water and cliffs, and an open line has none).
        for y in [19.5f32, 39.5] {
            world.spawn(0, 3, 34.5, y, None).unwrap();
        }
        // The forests are made with the map's analysis (`crate::forest_areas`): made again here.
        world.build_sub_sectors();
        let citizens: Vec<u32> = [(30.5f32, 22.5f32), (29.5, 22.5), (34.5, 45.5)]
            .iter()
            .map(|(x, y)| world.spawn(1, 2, *x, *y, None).unwrap())
            .collect();
        world.spawn(2, 41, 50.5, 32.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 0, 1000, 0, 0, 0]);
        let mut computers =
            Computers::new(world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
        // A citizen's sites as tiles: the one its build goal holds, then its queue.
        let sites = |world: &World<'_>, citizen: u32| -> Vec<(u32, u32)> {
            let unit = world.unit(citizen).unwrap();
            let current = match unit.goal.target {
                crate::behavior::Target::Build { site, .. } => Some(site),
                _ => None,
            };
            let queued = unit.builds[..usize::from(unit.build_count)].iter().copied();
            let spilled = world.build_spill.listed(citizen);
            current
                .into_iter()
                .chain(queued)
                .chain(spilled)
                .map(|s| world.unit(s).unwrap().tile())
                .collect()
        };
        let mut hashes = Vec::new();
        let mut laid = None;
        let gates = |world: &World<'_>| world.units().iter().filter(|u| u.class == 473).count();
        // Whether the later builder works the bottom piece: from the diagonal corner beside the
        // piece above it, at the point its path's end snapped to (`SnapLastWaypoint` 005ee3d2).
        let mut bottom = None;
        for _ in 0..7200 {
            let listed = world.walls[1].piece_count;
            world.step_with(&mut |w| computers.step(w));
            hashes.push(computers.hash(world.checksum()));
            // The gate goes up in the tick the last piece is finished
            // (`AIOnBuildingSiteFinished` 00498017), not at the manager's next think.
            let done = listed > 0 && world.walls[1].piece_count == 0;
            assert!(!done || kill || (gates(world) == 5 && world.walls[1].line == [(0, 0); 2]));
            for builder in citizens.iter().map(|id| world.unit(*id).unwrap()) {
                if let crate::behavior::Target::Build { site, .. } = builder.goal.target {
                    let at = world.unit(site).map(|s| s.tile());
                    let working = builder.action == crate::behavior::citizen::REPAIR_BUILDING;
                    if working && at == Some((34, 38)) && bottom.is_none() {
                        bottom = Some(builder.tile());
                    }
                }
            }
            if laid.is_none() && world.walls[1].line != [(0, 0); 2] {
                laid = Some([0, 1, 2].map(|at| sites(world, citizens[at])));
                if kill {
                    let piece = world.index_of(world.walls[1].pieces[0]).unwrap();
                    world.units[crate::map::index(piece)].hit_points = 0;
                    world.kill(piece);
                    let walls = world.walls[1];
                    assert_eq!(walls.piece_count, 0, "the list let go");
                    assert!(walls.line != [(0, 0); 2] && walls.gate == (0, 0), "the line kept");
                }
            }
        }
        assert!(bottom.is_some() || epoch < 2, "the later builder builds the bottom piece");
        let mut pieces: Vec<(u32, u32)> = world
            .units()
            .iter()
            .filter(|u| u.alive && u.class == 467 && !u.foundation)
            .map(|u| u.tile())
            .collect();
        pieces.sort_unstable();
        let gate: Vec<(u32, u32)> =
            world.units().iter().filter(|u| u.alive && u.class == 473).map(|u| u.tile()).collect();
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(world, &mut bytes).unwrap() as usize;
        let mut other = estate_fixture();
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.walls, world.walls, "the manager as saved");
        if epoch >= 2 && !kill {
            relay_a_piece(world, &computers);
        }
        (hashes, pieces, gate, world.walls[1], laid)
    }

    /// A piece the build manager lays again alone (`PlaceBuilding` 0046580a, its call of
    /// `BuildWallLine` with 0 for `+0x84`) is not listed to the wall manager; one of the
    /// manager's own lines is.
    fn relay_a_piece(world: &mut World<'_>, computers: &Computers) {
        let computer = computers.computer(world, 1);
        let before = world.walls[1];
        let count = |world: &World<'_>| {
            world.units().iter().filter(|u| u.alive && u.class == 467 && u.foundation).count()
        };
        let standing = count(world);
        computers.lay_line(&computer, world, [(26, 24); 2], (467, false));
        assert_eq!(count(world), standing + 1, "a foundation laid");
        assert_eq!(world.walls[1], before, "and not listed");
        computers.lay_line(&computer, world, [(26, 26); 2], (467, true));
        assert_eq!(world.walls[1].piece_count, before.piece_count + 1, "a line's piece is");
        world.walls[1] = before;
    }

    /// The population target: a computer player under a limit of 100 between two players has
    /// its own cap of 50; the human fields ten citizens. The target is round((50 x 0.6 + 10 x
    /// 2.4) / 3) = 18, times attribute 98's 0.9 on medium, 16.2, so 16; with nobody human, 30 /
    /// 3 = 10, times 0.9, 9; with Ignore on, its own 50. Two minutes of play twice give the same
    /// game, the cap in force is 16 and the player's population stays within it.
    #[test]
    fn the_population_target_follows_the_humans() {
        let attributes = attributes();
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let world_of = |fixture: &mut Fixture| {
            fixture.players = 3;
            fixture.classes[2].population = 1;
            // The citizen in the first epoch's list, which the unit manager walks.
            fixture.techs[0].id = 1000;
            fixture.classes[2].tech_id = 1000;
        };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            world_of(&mut fixture);
            let mut world = fixture.world(21);
            world.set_population_limit(100);
            // At peace, so the human's citizens live through the two minutes.
            world.set_war(1, 2, false);
            world.set_war(2, 1, false);
            world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            world.spawn(1, 2, 4.5, 6.5, None).unwrap();
            for x in 0..10u8 {
                let (column, row) = (f32::from(x % 2), f32::from(x / 2));
                world.spawn(2, 2, 8.5 + column, 3.5 + row, None).unwrap();
            }
            world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            assert_eq!(computers.population_target(&world, 1), Some(16), "16.2 rounds to 16");
            let alone = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
            assert_eq!(alone.population_target(&world, 1), Some(9), "nobody human: 9");
            let mut computers = computers;
            let mut hashes = Vec::new();
            for _ in 0..2400 {
                world.step_with(&mut |w| computers.step(w));
                hashes.push(computers.hash(world.checksum()));
            }
            assert_eq!(world.population_cap(1), Some(16), "the target stands for the cap");
            assert_eq!(world.base_population_cap(1), Some(50), "its own cap is unchanged");
            assert!(world.population_used(1) <= 16, "within the target");
            world.ai_toggles[1] |= crate::world::AI_IGNORE;
            assert_eq!(computers.population_target(&world, 1), None, "Ignore: no target made");
            assert_eq!(world.population_cap(1), Some(50), "Ignore: its own cap, at once");
            world.ai_toggles[1] &= !crate::world::AI_IGNORE;
            assert_eq!(world.population_cap(1), Some(16), "and the old target back");
            runs.push((hashes, world.population_used(1)));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        assert!(runs[0].1 > 1, "it trained citizens up to its target: {}", runs[0].1);
    }

    /// Casters joining a group of five: with attribute 49's chance at 100% and the priest
    /// (class 1) trainable, `U(1, min(3, 4))` priests join an attack when the priest is allowed
    /// on attacks, at most ceil(0.2 x 75) = 15 less the one the player has, and take land
    /// places. Allowed only on raids, the chance is still drawn but nobody joins an attack
    /// (mission kind 0), while a defence or raid (kind 1) takes them. The same twice.
    #[test]
    fn priests_join_attacks() {
        let mut attributes = attributes();
        attributes[49] = Attribute { first: 3, second: 100, third: 0.2 };
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let mut runs = Vec::new();
        for (attack_use, mission) in [(true, 0), (true, 0), (false, 0), (false, 1)] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].unit_kind = 4;
            fixture.classes[1].tech_id = 9000;
            fixture.classes[1].ai_attack_use = attack_use;
            fixture.classes[1].ai_raid_use = !attack_use;
            let mut world = fixture.world(13);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            world.spawn(1, 1, 4.5, 4.5, None).unwrap();
            world.spawn(2, 2, 8.5, 8.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            let before = world.random_state();
            let (selection, land) = computers.casters_for_test(&mut world, &computer, mission, 5);
            assert_ne!(world.random_state(), before, "the chance drawn");
            runs.push((selection, land, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (joined, land, _) = runs[0];
        assert_eq!(joined.count, 1, "the priests joined");
        let (class, count) = joined.classes[0];
        assert_eq!(class, 1, "the priest");
        assert!((1..=3).contains(&count), "U(1, 3): {count}");
        assert_eq!(land, 5 - count, "each takes a land place");
        assert_eq!(runs[2].0.count, 0, "not allowed on attacks: none");
        assert_eq!(runs[2].1, 5, "every place left to soldiers");
        assert_eq!(runs[3].0.count, 1, "allowed on raids: a defence takes them");
    }

    /// The counter picks: the target fields class 1, which lists kind 4 as its counter; the
    /// player can train class 2, a land unit of kind 4; so a batch of five gets ceil(5 x 0.8)
    /// = 4 picks, all class 2. Against a target with nothing scored there are none.
    #[test]
    fn counter_picks_answer_the_target() {
        let mut attributes = attributes();
        attributes[53].third = 0.8;
        attributes[54].third = 0.15;
        attributes[119].third = 35.0;
        let roster =
            Roster { citizen: 4, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 5;
        fixture.classes[2].unit_kind = 4;
        fixture.classes[1].counter_kinds = [4, 0, 0];
        let mut world = fixture.world(5);
        world.spawn(0, 1, 8.5, 8.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let (picks, picked) = computers.counter_picks(&mut world, (1, 0), 5);
        assert_eq!(picked, 4, "ceil(5 x 0.8)");
        assert!(picks[..picked].iter().all(|c| *c == 2), "the counter");
        let (_, none) = computers.counter_picks(&mut world, (1, 1), 5);
        assert_eq!(none, 0, "nothing fielded, nothing scored");
    }

    /// The four picks of `counter_picks_answer_the_target` with units of class 2 pooled: while the
    /// pool holds the general list's first class a pick takes it with no draw (0049392e,
    /// 00493bf8, 00493f61), so three pooled units save three draws and nine save all four, and
    /// one pooled of another class saves none. The picks are the same.
    #[test]
    fn a_pooled_class_is_picked_with_no_draw() {
        let mut attributes = attributes();
        attributes[53].third = 0.8;
        attributes[119].third = 35.0;
        let roster =
            Roster { citizen: 4, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 5;
        fixture.classes[2].unit_kind = 4;
        fixture.classes[1].counter_kinds = [4, 0, 0];
        let mut state_after = |(class, pooled): (u16, u32), saved: u32| {
            let mut world = fixture.world(5);
            world.spawn(0, 1, 8.5, 8.5, None).unwrap();
            for _ in 0..pooled {
                let id = world.spawn(1, class, 4.5, 4.5, None).unwrap();
                world.personnel[1].insert(class, id);
            }
            world.random = rts_engine::random::Random::with_state(77);
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let (picks, picked) = computers.counter_picks(&mut world, (1, 0), 5);
            assert_eq!(picked, 4, "ceil(5 x 0.8)");
            assert!(picks[..picked].iter().all(|c| *c == 2), "the counter");
            for _ in 0..saved {
                let _ = world.random_fraction();
            }
            world.random_state()
        };
        let drawn = state_after((2, 0), 0);
        assert_eq!(state_after((2, 3), 3), drawn, "three from the pool, one drawn");
        assert_eq!(state_after((2, 9), 4), drawn, "all from the pool");
        assert_eq!(state_after((1, 1), 0), drawn, "nobody of the class at hand");
    }

    /// A thousand picks, which a large game's group asks for, are all made, each with its draw:
    /// the generator ends where four picks and 996 draws more leave it. The port stopped at 512
    /// until 2026-12-23, where the original's vector has no bound.
    #[test]
    fn a_large_group_s_picks_are_all_drawn() {
        let mut attributes = attributes();
        attributes[53].third = 0.8;
        attributes[119].third = 35.0;
        let roster =
            Roster { citizen: 4, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 5;
        fixture.classes[2].unit_kind = 4;
        fixture.classes[1].counter_kinds = [4, 0, 0];
        let mut state_after = |count: u32, made: usize, more: u32| {
            let mut world = fixture.world(5);
            world.spawn(0, 1, 8.5, 8.5, None).unwrap();
            world.random = rts_engine::random::Random::with_state(77);
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let (picks, picked) = computers.counter_picks(&mut world, (1, 0), count);
            assert_eq!(picked, made, "four fifths of them");
            assert!(picks[..picked].iter().all(|c| *c == 2), "the counter");
            for _ in 0..more {
                let _ = world.random_fraction();
            }
            world.random_state()
        };
        let few = state_after(5, 4, 996);
        assert_eq!(state_after(1250, 1000, 0), few, "a draw each");
    }

    /// Two minutes of a computer player with a town center, one citizen, trees and food: it
    /// trains citizens (the fixture's citizen costs 10 food), the same way twice.
    /// With gold in hand and a town centre that can research the fixture's tech 1100, the
    /// research manager researches it within two minutes, the same way in two runs. Every
    /// resource is above 0: the original prices a tech only when each cost is strictly below
    /// the stock, so a resource at 0 would hold even a free tech back.
    #[test]
    fn a_computer_player_researches() {
        let attributes = attributes();
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            first_epoch_research(&mut fixture);
            let mut world = fixture.world(5);
            world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 100, 100, 100, 500, 100]);
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            for _ in 0..2400 {
                world.step_with(&mut |w| computers.step(w));
            }
            let position = world.rules.techs.iter().position(|t| t.id == 1100).unwrap();
            runs.push((world.researched(1, u16::try_from(position).unwrap()), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        assert!(runs[0].0, "tech 1100 was researched");
    }

    /// A citizens' gather-rate upgrade (an effect of kind 2 on class 0x20, attribute 0x1a) later
    /// in the tree than tech 1100 is researched first, as the original's research tries those
    /// upgrades before anything else.
    #[test]
    fn a_computer_player_researches_gathering_first() {
        let attributes = attributes();
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut fixture = Fixture::new();
        first_epoch_research(&mut fixture);
        let first = u16::try_from(fixture.event_effects.len()).unwrap();
        fixture.effects.push(crate::effects::Effect {
            kind: 2,
            object: 0x20,
            attribute: 0x1a,
            add: 1.0,
            ..Default::default()
        });
        fixture.event_effects.push(u16::try_from(fixture.effects.len() - 1).unwrap());
        fixture.events.push(crate::effects::Event { first, count: 1 });
        let base = *fixture.techs.iter().find(|t| t.id == 1100).unwrap();
        let event = i32::try_from(fixture.events.len() - 1).unwrap();
        let at = fixture.techs.partition_point(|t| t.id < 1150);
        fixture.techs.insert(at, crate::techs::Tech { id: 1150, research_event: event, ..base });
        assert!(fixture.techs.windows(2).all(|w| w[0].id < w[1].id), "still sorted");
        let mut world = fixture.world(5);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 100, 100, 100, 500, 100]);
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let position =
            |id| u16::try_from(world.rules.techs.iter().position(|t| t.id == id).unwrap()).unwrap();
        let (plain, gathering) = (position(1100), position(1150));
        for _ in 0..2400 {
            world.step_with(&mut |w| computers.step(w));
            if world.researched(1, plain) || world.researched(1, gathering) {
                break;
            }
        }
        assert!(world.researched(1, gathering), "the gather-rate upgrade first");
        assert!(!world.researched(1, plain), "before the earlier tech");
    }

    /// Enemy soldiers near a computer player's town, with the defense activity on and the
    /// town guard always chosen (attribute 90 at 1): the own-town pass gives the town a package
    /// and a defence group, and the replenish's guard (`DefendTown(player, town, 1)` 004746ad)
    /// finds that package and sends one more group against its enemy, each posted at the town
    /// with an active task, kind 1, mode 2. When the enemy's owner is at peace, no town is
    /// threatened and no group is made. The same twice.
    #[test]
    fn a_computer_player_defends_its_base() {
        let mut attributes = attributes();
        // Every soldier may defend, so the first group leaves room for the guard's.
        attributes[20] = Attribute { first: 0, second: 0, third: 1.0 };
        attributes[88] = Attribute { first: 35, second: 35, third: 20.0 };
        attributes[90] = Attribute { first: 0, second: 0, third: 1.0 };
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut runs = Vec::new();
        for near in [true, true, false] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
            let mut world = fixture.world(9);
            world.set_war(1, 2, near);
            world.set_war(2, 1, near);
            world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            for x in [3.5f32, 4.5, 5.5, 8.5] {
                let id = world.spawn(1, 1, x, 3.5, None).unwrap();
                world.personnel[1].insert(1, id);
            }
            // Five enemy soldiers outweigh the four defenders near the town (whose strength is
            // taken off the threat).
            world.spawn(2, 1, 8.5, 6.5, None).unwrap();
            for (x, y) in [(8.5f32, 7.5f32), (9.5, 6.5), (8.5, 5.5), (7.5, 8.5)] {
                world.spawn(2, 1, x, y, None).unwrap();
            }
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Easy);
            let mut computer = computers.computer(&world, 1);
            (computer.activities, computer.favorite) = (1 << 6, Some(1));
            computers.defense(&mut computer, &mut world, 0);
            assert_eq!(computer.replenish_ms, 35 * 60_000, "re-armed by attribute 88's easy value");
            computers.put(&mut world, computer);
            let package = world.aid[1].iter().copied().find(|p| p.ally == 1);
            let mut posts = Vec::new();
            for id in package.iter().flat_map(|p| p.listed()) {
                let (slot, _) = groups::find_sub(&world, 1, *id).expect("a sub-group sent");
                let group = world.groups.group(1, slot);
                assert_eq!((group.mission, group.enemy), (Some(groups::Mission::Defend), 2));
                let land = world.groups.sub((1, slot, intelligence::LAND));
                posts.push((land.post, land.kind, land.mode, land.active));
            }
            runs.push((posts, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let town = (groups::POST_TOWN, 1, 2, true);
        assert_eq!(runs[0].0, [town, town], "the own-town group and the guard's");
        assert!(runs[2].0.is_empty(), "a player at peace threatens nothing");
    }

    /// An attack group against a player with five soldiers and five citizens: strength
    /// 0.6 x 5 + 0.4 x 5, times attribute 13's 0.8. The percentages are scaled by the float
    /// 0.01 (0x8265b4), a little under a hundredth, so the product lands just under 4 and
    /// truncates to 3, as the original's does; times attribute 11's 1.1 on medium, 3.
    /// Against a player with nothing, a group of 1.
    #[test]
    fn attack_groups_are_sized_by_the_target() {
        let attributes = attributes();
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[2].unit_class = 6;
        let mut world = fixture.world(3);
        for (i, class) in [1u16, 1, 1, 1, 1, 2, 2, 2, 2, 2].into_iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let x = 4.5 + i as f32 % 5.0;
            let y = if class == 1 { 5.5 } else { 6.5 };
            world.spawn(2, class, x, y, None).unwrap();
        }
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        // Past time 0, so the selector's unforced refresh reads the target afresh.
        assert_eq!(computers.group_size(&mut world, (1, 2), true, 50), 3);
        assert_eq!(computers.group_size(&mut world, (2, 1), true, 50), 1, "nothing to match: one");
    }

    #[test]
    fn a_computer_player_grows_its_economy() {
        let attributes = attributes();
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            // The unit manager walks the lists up to the player's epoch: the citizen's tech in
            // the first (ids 1000 to 1999), not the fixture's 9000 (the ninth).
            fixture.techs[0].id = 1000;
            fixture.classes[2].tech_id = 1000;
            let mut world = fixture.world(21);
            world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            world.spawn(1, 2, 4.5, 6.5, None).unwrap();
            for y in [3.5f32, 4.5, 8.5] {
                world.spawn(0, 3, 9.5, y, None).unwrap();
            }
            world.set_stockpile(1, [0, 0, 100, 0, 0, 0, 0]);
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let mut hashes = Vec::new();
            for _ in 0..2400 {
                world.step_with(&mut |w| computers.step(w));
                hashes.push(computers.hash(world.checksum()));
            }
            let citizens =
                world.units().iter().filter(|u| u.alive && u.owner == 1 && u.class == 2).count();
            let wood = world.player(1).unwrap().stockpile[3];
            runs.push((hashes, citizens, wood));
        }
        assert_eq!(runs[0].0, runs[1].0, "the same game twice");
        assert!(runs[0].1 > 1, "it trained citizens: {}", runs[0].1);
        // Only food is in demand (citizens cost food) and the fixture has no food, so nothing
        // is sent to the trees: the economy gathers for what it wants, not by fixed shares.
        assert_eq!(runs[0].2, 0);
    }

    /// Two computer players at war, each with a town, citizens and soldiers, and the first attack
    /// due after a minute: the world and its computer players saved at tick `cut` and loaded
    /// into a fresh world, with computer players made afresh for it, play on with the checksums
    /// of the game never saved, tick by tick (the world's, which holds the computer players'
    /// state, and `Computers::hash`). Cut at 0 (a restart's save, before the first step), the
    /// load starts them afresh; cut mid-game, while an attack is under way, it carries on.
    fn played_with_a_save(cut: u32, ticks: u32) -> (Vec<u64>, bool) {
        let mut attributes = attributes();
        attributes[1] = Attribute { first: 1, second: 1, third: 0.0 };
        attributes[13] = Attribute { first: 100, second: 100, third: -1.0 };
        // Every activity whose stock holds runs, the attacks among them.
        attributes[66] = Attribute { first: 9, second: 0, third: 0.0 };
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let fixture = || {
            let mut fixture = Fixture::sized(16);
            fixture.players = 3;
            // The citizens fight, so that each player has the soldiers an attack asks for.
            fixture.classes[2].unit_class = 5;
            // And are a favorite: kind 0 has no list (00430205).
            fixture.classes[2].unit_kind = 2;
            fixture
        };
        let mut played = fixture();
        let mut world = played.world(23);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        // The fixture's map is a diamond: its tiles lie within half a side of the middle.
        for (player, x, toward) in [(1u8, 9.5f32, 2.0f32), (2, 22.5, -2.0)] {
            world.spawn(player, 4, x, 16.5, None).unwrap();
            world.spawn(player, 2, x - toward, 16.5, None).unwrap();
            for y in [13.5f32, 14.5, 18.5, 19.5] {
                world.spawn(player, 1, x + toward, y, None).unwrap();
            }
            world.set_stockpile(player, [0, 0, 1000, 1000, 1000, 1000, 1000]);
        }
        for y in [14.5f32, 15.5, 17.5] {
            world.spawn(0, 3, 16.5, y, None).unwrap();
        }
        let mut computers = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
        let mut sums = Vec::new();
        let mut grouped = false;
        let mut other = fixture();
        let mut loaded = other.world(1);
        let mut bytes = std::vec![0u8; 1 << 22];
        for _ in 0..cut {
            world.step_with(&mut |w| computers.step(w));
            sums.push(computers.hash(world.checksum()));
            grouped |= world.groups.live().any(|(player, _)| player < 3);
        }
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        let flags: [bool; PLAYER_COUNT_MAX] =
            core::array::from_fn(|slot| world.computer_state.players[slot].is_some());
        assert_eq!(loaded.computer_state.rebuild, flags, "each loaded one to rebuild");
        let as_saved = State { rebuild: [false; PLAYER_COUNT_MAX], ..*loaded.computer_state };
        assert_eq!(as_saved, *world.computer_state, "the computer players as saved");
        crate::digest::assert_loaded(&loaded, &mut world);
        let mut computers = Computers::new(&loaded, 0b110, &attributes, roster, Difficulty::Medium);
        for _ in cut..ticks {
            loaded.step_with(&mut |w| computers.step(w));
            sums.push(computers.hash(loaded.checksum()));
            grouped |= loaded.groups.live().any(|(player, _)| player < 3);
        }
        (sums, grouped)
    }

    /// A save taken mid-game and loaded plays on exactly as the game never saved does, and so
    /// does one taken before the first step (see `played_with_a_save`). Changing a computer
    /// player's state, the attack sub-groups' aggressiveness included, changes the checksum.
    #[test]
    fn a_saved_game_s_computer_players_play_on_exactly() {
        let ticks = 3600;
        let (unbroken, grouped) = played_with_a_save(ticks, ticks);
        assert!(grouped, "an attack went out");
        for cut in [0, 1, 1300, 2500] {
            let (resumed, _) = played_with_a_save(cut, ticks);
            let first = unbroken.iter().zip(&resumed).position(|(a, b)| a != b);
            assert_eq!(first, None, "cut at {cut}: the first tick that differs");
        }
        let mut fixture = sub_group_fixture();
        let mut world = fixture.world(23);
        let attributes = attributes();
        let computers = sub_group_computers(&world, &attributes);
        let mut computer = computers.computer(&world, 1);
        computers.put(&mut world, computer);
        let before = world.checksum();
        computer.hit_citizen = true;
        computers.put(&mut world, computer);
        assert_ne!(world.checksum(), before, "a computer player's flag counts");
        let before = world.checksum();
        world.groups.group_mut(1, 0).mission = Some(groups::Mission::Attack);
        let with_default = world.checksum();
        assert_ne!(with_default, before, "a group counts");
        let aggressiveness = groups::Aggressiveness(7);
        let head = groups::Head { aggressiveness, ..groups::Head::EMPTY };
        world.groups.put((1, 0, 0), &head.into());
        assert_ne!(world.checksum(), with_default, "the aggressiveness counts");
    }

    /// Only humans lead the epochs (`HighestEpochOfLivingPlayers` 0046d436 keeps the players
    /// whose slot 29 says human): player 2 in epoch 3 leads while a person plays it, and
    /// counts for nothing once a computer does, which leaves the highest epoch at 0.
    #[test]
    fn only_humans_lead_the_epochs() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_epoch(2, 3);
        assert_eq!(Computers::highest_human_epoch(&world), 3, "the human's epoch");
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        assert!(!world.is_human(2), "a computer plays player 2 now");
        assert_eq!(Computers::highest_human_epoch(&world), 0, "no human, no leader");
    }

    /// Intelligence files: player 1's file on player 2 counts its citizen, its two fighters
    /// (land, anti-aircraft kind 13) and their threat, with strength 0.4 x 1 + 0.6 x 2 = 1.6.
    /// A third fighter is not seen by an unforced refresh until the 30 s are strictly past, but
    /// is by a forced one; a clustering refresh counts the one army. The files survive a save,
    /// and the same steps twice give the same files and checksum.
    #[test]
    fn intelligence_files_hold_for_thirty_seconds() {
        use intelligence::{LAND, file, refresh};
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].unit_kind = intelligence::ANTI_AIR_KIND;
            fixture.classes[2].unit_class = 6;
            let mut world = fixture.world(7);
            world.spawn(2, 2, 3.5, 3.5, None).unwrap();
            world.spawn(2, 1, 8.5, 8.5, None).unwrap();
            world.spawn(2, 1, 9.5, 8.5, None).unwrap();
            let weights = (0.6, 0.4);
            assert!(refresh(&mut world, weights, (1, 2), 50, (false, false)), "a new file");
            let first = file(&world, 1, 2);
            assert_eq!((first.citizens, first.counts[LAND], first.threat[LAND]), (1, 2, 2));
            assert_eq!(first.anti_air, 2, "both fighters are of kind 13");
            assert!((first.strength - 1.6).abs() < 1.0e-5, "{}", first.strength);
            assert_eq!(first.next_ms, 30_050, "held 30 s");
            world.spawn(2, 1, 9.5, 6.5, None).unwrap();
            assert!(!refresh(&mut world, weights, (1, 2), 20_000, (false, false)));
            assert!(!refresh(&mut world, weights, (1, 2), 30_050, (false, false)), "not past");
            assert_eq!(file(&world, 1, 2).counts[LAND], 2, "the third fighter unseen");
            assert!(refresh(&mut world, weights, (1, 2), 30_051, (false, false)));
            assert_eq!(file(&world, 1, 2).counts[LAND], 3, "seen once the time is past");
            assert!(refresh(&mut world, weights, (1, 2), 30_052, (true, true)), "forced");
            assert_eq!(file(&world, 1, 2).armies, 1, "the three fighters are one army");
            let mut bytes = std::vec![0u8; 1 << 20];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut other = Fixture::new();
            other.players = 3;
            let mut loaded = other.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(file(&loaded, 1, 2), file(&world, 1, 2), "the file as saved");
            crate::digest::assert_loaded(&loaded, &mut world);
            runs.push((file(&world, 1, 2), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same files twice");
    }

    /// The unit selector's shares: before epoch 9 on a dry map everything is land. At epoch 9,
    /// against a player fielding only aircraft, the air share is drawn and moved toward their
    /// air fraction (1) by attribute 111 (0.6), so it is at least 0.6 + 0.4 x 0.18; the batch of
    /// five, which has no land candidate, moves wholly to air and goes to a drawn air class
    /// (class 3 made a fighter plane, the only one); with an air favorite it goes to the
    /// favorite and, as the original reads, its count also to land. The same twice.
    #[test]
    fn the_selector_sends_aircraft_against_aircraft() {
        let mut attributes = attributes();
        attributes[111].third = 0.6;
        attributes[112].third = 0.7;
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            // Class 1 is the priest's id, which the selector never takes; class 3 flies.
            let fighter = fixture.classes[1];
            fixture.classes[3] =
                crate::classes::Class { unit_class: 3, unit_kind: 12, tech_id: 9000, ..fighter };
            let mut world = fixture.world(11);
            world.spawn(2, 3, 8.5, 8.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            computers.refresh_selector_files(&mut world, (1, 2), 50);
            let dry = computers.shares(&mut world, (1, 2));
            assert_eq!(dry, [0.0, 1.0, 0.0], "all land before epoch 9 without water");
            world.set_epoch(1, 9);
            let shares = computers.shares(&mut world, (1, 2));
            assert!(shares[intelligence::AIR] >= 0.6 + 0.4 * 0.18 - 1.0e-5, "{shares:?}");
            let drawn = computers.select(&mut world, &computer, 2, (5, 100));
            assert_eq!((drawn.count, drawn.classes[0], drawn.land), (1, (3, 5), 0), "{drawn:?}");
            computer.air_favorite = Some(3);
            let favored = computers.select(&mut world, &computer, 2, (5, 150));
            assert_eq!(favored.classes[0], (3, 5), "the favorite");
            assert_eq!(favored.land, 5, "and its count again to land");
            runs.push((shares, drawn, favored, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// The world of the sub-group tests: three players, player 1 a computer player seeing the
    /// whole map, at war with player 2; class 2 made a ship and class 3 a fighter plane, and a
    /// sturdy town centre. Returns the fixture.
    fn sub_group_fixture() -> Fixture {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let fighter = fixture.classes[1];
        fixture.classes[2] =
            crate::classes::Class { unit_class: 4, unit_kind: 2, tech_id: 9000, ..fighter };
        fixture.classes[3] =
            crate::classes::Class { unit_class: 3, unit_kind: 12, tech_id: 9000, ..fighter };
        fixture.classes[4].hit_points = 5000;
        fixture
    }

    /// The computer players of the sub-group tests: player 1, attacks sized 400 strong.
    fn sub_group_computers<'a>(
        world: &World<'_>,
        attributes: &'a [Attribute; ATTRIBUTE_COUNT],
    ) -> Computers<'a> {
        let roster = Roster {
            citizen: 4,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        Computers::new(world, 1 << 1, attributes, roster, Difficulty::Medium)
    }

    /// A fresh attack's land and sea sub-groups through the gather (1000) and the rally (1001),
    /// at land's pace: 0 to 1000 at 1 s, 1000 to 1001 at 3.5 s (the units join and move to
    /// their rectangle's centre), 1001 to 0 at 6 s once they have arrived. The next update's
    /// time.
    fn gather_and_rally(
        computers: &Computers<'_>,
        computer: &mut Computer,
        world: &mut World<'_>,
    ) -> u32 {
        use groups::{GATHER, IDLE, RALLY};
        use intelligence::LAND;
        // In a game the computers think after the tick's path manager, which builds the
        // sub-sectors they read; these tests call them on a world not yet stepped.
        world.ensure_sub_sectors();
        computers.update_groups(computer, world, 1000);
        assert_eq!(world.groups.view((1, 0, LAND)).state, GATHER, "waiting for the request");
        computers.update_groups(computer, world, 3500);
        let land = world.groups.sub((1, 0, LAND));
        assert_eq!((land.state, land.held_count(), land.requested), (RALLY, 0, false), "taken in");
        assert_eq!(land.rally_ms, 3500 + groups::RALLY_MS, "the deadline");
        for member in &land.members {
            let rally = land.point;
            let sent = world.unit(member.id).is_some_and(|u| {
                matches!(u.order, crate::units::Order::Move { goal } if goal == rally)
                    || matches!(u.goal.target, crate::behavior::Target::Location { x, y, .. }
                        if (x, y) == rally)
            });
            assert!(sent, "every unit to the rally");
        }
        computers.update_groups(computer, world, 6000);
        assert_eq!(world.groups.view((1, 0, LAND)).state, IDLE, "arrived");
        8500
    }

    /// An attack's sub-groups (`notes/computer_players.md` 5.2.2): two land soldiers, a ship
    /// and a fighter plane against player 2's town centre and two soldiers. The group splits
    /// by movement type, each sub-group with no task in state 0; land and sea hold their units
    /// in their requests and rally first (5.2.3), the air takes its plane as it comes back to 0
    /// (slot 124) and, when it enters 0 again, its post (`ChooseSubGroupPost_004543bc`): the
    /// town as an air strike region (kind 2), which it holds for (4001) while player 2's
    /// influence stays there. Rallied, the land units scan and list player 2's units; with fighters
    /// among them each unit looks (800, deciding to attack). At the next update, 2.5 s on, land
    /// fights (3000; the player has attacked before, so it does not fall back), the sea
    /// dispatches its march, and land's units attack (300) the listed enemy that scores best,
    /// are sent at it and draw their retarget times. The groups survive a save; the same game
    /// twice.
    #[test]
    fn attack_sub_groups_fight_what_they_meet() {
        use groups::{FIGHT, HOLD, IDLE, UNIT_ATTACK, UNIT_LOOK};
        use intelligence::{AIR, LAND, SEA};
        let mut attributes = attributes();
        attributes[13] = Attribute { first: 400, second: 400, third: -1.0 };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = sub_group_fixture();
            fixture.classes[4].unit_class = 2; // A building: land's region (00455ecf).
            fixture.classes[4].combat_type = Some(0); // One the units' ammunition can hurt.
            // A seed whose first draws leave the sea its point (`ChooseSeaGuardPost` draws after
            // the rally's personality draws).
            let mut world = fixture.world(2);
            for (x, y) in [(3, 8), (4, 8), (3, 9), (4, 9)] {
                assert!(world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER));
            }
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            world.sees_all = 1 << 1;
            world.spawn(2, 4, 6.5, 6.5, None).unwrap();
            for (x, y) in [(9.5f32, 8.5f32), (8.5, 8.5)] {
                world.spawn(2, 1, x, y, None).unwrap();
            }
            let army = [(1, 8.5, 3.5), (1, 8.5, 4.5), (2, 3.5, 8.5), (3, 9.5, 3.5)]
                .map(|(class, x, y)| world.spawn(1, class, x, y, None).unwrap());
            let computers = sub_group_computers(&world, &attributes);
            let mut computer = computers.computer(&world, 1);
            computer.attacked_once = true;
            // The group as the launcher's stand-in made it from the units at hand (the
            // selection itself is `attack_group`'s to test).
            let mission = (groups::Mission::Attack, 2, (6, 6), None);
            assert_eq!(computers.form_group(&mut world, 1, mission, &army), Some(0), "made");
            let counts: Vec<_> = (world.groups.subs(1, 0).iter())
                .map(|s| (s.count(), s.held_count(), s.state, s.kind, s.active))
                .collect();
            assert_eq!(counts[LAND], (0, 2, IDLE, 0, false), "two soldiers held, no task");
            assert_eq!(counts[SEA], (0, 1, IDLE, 0, false), "a ship held, no task");
            assert_eq!(counts[AIR], (0, 1, IDLE, 0, false), "a plane held, no task");
            let now = gather_and_rally(&computers, &mut computer, &mut world);
            let air = world.groups.sub((1, 0, AIR));
            let states: Vec<_> = world.groups.subs(1, 0).iter().map(|s| s.state).collect();
            assert_eq!(states[..3], [IDLE, IDLE, IDLE], "sea, land, air");
            assert_eq!((air.count(), air.requested, air.active), (1, false, false), "its plane in");
            assert!(states[3..].iter().all(|s| *s == IDLE), "nobody in the other places");
            let regions: Vec<_> =
                (world.groups.subs(1, 0).iter()).map(|s| (s.kind, s.active, s.location)).collect();
            // The region's tile is the low corner of the town center's three tiles (0047d258).
            let (sea, town) = (world.groups.sub((1, 0, SEA)).point, (5, 5));
            let region = |point| (groups::KIND_REGION, true, point);
            // The pond is painted after the map's analysis, so no water area is labelled: the
            // sea's post (`ChooseSeaGuardPost`) finds no ship and no water, and holds its point.
            let held = (groups::KIND_ATTACK, true, sea);
            assert_eq!([regions[SEA], regions[LAND]], [held, region(town)], "the posts");
            let players = u32::from(world.player_count());
            let land = world.groups.sub((1, 0, LAND));
            assert_eq!(land.scan_ms, 6000 + players * 1500, "the next scan");
            assert_eq!(land.enemy_count, 3, "the town centre and two soldiers");
            for member in &land.members {
                let looking = (member.state, member.outcome, member.target);
                assert_eq!(looking, (UNIT_LOOK, 2, None), "every unit looks");
                assert_eq!(member.due_ms, 7000, "the unit's next second");
            }
            computers.update_groups(&mut computer, &mut world, now);
            assert_eq!(world.groups.sub((1, 0, LAND)).state, FIGHT, "land");
            let sea = world.groups.sub((1, 0, SEA)).state;
            assert_eq!(sea, groups::MARCH, "the sea marches on its point");
            let land = world.groups.sub((1, 0, LAND));
            for member in &land.members {
                assert_eq!(member.state, UNIT_ATTACK, "every unit attacks");
                let target = member.target.unwrap();
                assert!(land.listed().contains(&target), "a listed enemy");
                assert!(world.unit(member.id).is_some_and(|u| groups_aim(u, target)), "sent");
                assert!(member.retarget_ms >= now + 4000 + players * 500, "drawn");
            }
            // The air comes to 0 again with its plane a member, takes its post, then holds.
            for later in [20_000, 40_000] {
                computers.update_groups(&mut computer, &mut world, later);
            }
            let air = world.groups.sub((1, 0, AIR));
            let strike = (air.state, air.kind, air.active, air.location);
            assert_eq!(strike, (HOLD, groups::KIND_REGION, true, (5, 5)), "the town struck");
            let mut bytes = std::vec![0u8; 1 << 20];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut other = sub_group_fixture();
            let mut loaded = other.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(loaded.groups, world.groups, "the groups as saved");
            runs.push((world.groups.all_words(), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// A computer player researches an epoch in half its time (`EETechTreeEpoch::GetBuildTime`
    /// 005bd685: halved unless the player is human, slot 29): an epoch of 1001 ms queued at a
    /// town center by human player 1 and by computer player 2 starts with timers of 1001 and
    /// 500 ms (rounded down), and a plain tech of 500 ms keeps its time for the computer. The
    /// computer's epoch completes first; a save and load keeps the timers and the checksum, and
    /// two runs agree.
    #[test]
    fn computer_players_research_epochs_in_half_the_time() {
        let mut runs = Vec::new();
        let make = || {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let epoch = crate::techs::Tech {
                id: 1,
                epoch: 1,
                build_milliseconds: 1001,
                producers: [4, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            };
            fixture.techs.insert(0, epoch);
            fixture
        };
        for _ in 0..2 {
            let (mut fixture, mut second) = (make(), make());
            let mut world = fixture.world(5);
            let attributes = attributes();
            let computers =
                Computers::new(&world, 1 << 2, &attributes, estate_roster(), Difficulty::Medium);
            computers.start(&mut world);
            assert!(world.is_human(1) && !world.is_human(2) && world.is_human(0), "slot 29");
            let stock = [0, 0, 500, 500, 500, 500, 500];
            world.set_stockpile(1, stock);
            world.set_stockpile(2, stock);
            let human = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
            let computer = world.spawn(2, 4, 8.5, 8.5, None).unwrap();
            let other = world.spawn(2, 4, 8.5, 3.5, None).unwrap();
            world.order_research(1, human, 1);
            world.order_research(2, computer, 1);
            world.order_research(2, other, 9100);
            world.step();
            let timer = |world: &World<'_>, id| world.unit(id).unwrap().production_milliseconds;
            assert_eq!(timer(&world, human), 1001, "the human's whole");
            assert_eq!(timer(&world, computer), 500, "the computer's halved, rounded down");
            assert_eq!(timer(&world, other), 500, "a plain tech of 500 ms is not halved");
            let mut bytes = std::vec![0u8; 1 << 20];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut loaded = second.world(5);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(timer(&loaded, computer), 500, "saved");
            assert!(!loaded.is_human(2), "still a computer player after a load");
            crate::digest::assert_loaded(&loaded, &mut world);
            let mut done = (None, None);
            for tick in 0..40u32 {
                world.step();
                let finished = |world: &World<'_>, id| world.unit(id).unwrap().queue_length == 0;
                if done.0.is_none() && finished(&world, human) {
                    done.0 = Some(tick);
                }
                if done.1.is_none() && finished(&world, computer) {
                    done.1 = Some(tick);
                }
            }
            let (Some(slow), Some(fast)) = done else { panic!("both finish: {done:?}") };
            assert!(fast < slow, "the computer's epoch first: {fast} < {slow}");
            runs.push((done, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// Target scores (`notes/computer_players.md` 5.3), worked by hand for a fighter (melee row
    /// 0 for `ScoreTarget`, short row 1 for slot 2) and an enemy fighter three tiles east:
    /// `ScoreTarget` = 5 + trunc(50 / 9) + trunc(1 × 1) = 11; slot 2 = 9 (family) + 11 / 45 ×
    /// 20 + (1 − 9 / 400) × 20 + 0.5 × 8 (threat) + 0 (damage) + 1 × 9 (attack) + 0.5 × 21
    /// (counters) + 10 (the group's enemy) ≈ 66.939. A sturdy building that can be hurt scores
    /// −500 and gives way; the current target is kept against a better one within 28, and taken
    /// afresh without one; the town centre alone is still taken. The same twice.
    #[test]
    fn units_score_their_targets() {
        use reach::find_best;
        use targeting::{SHIPPED, Scorer, evaluate, score_target};
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = sub_group_fixture();
            fixture.classes[4].combat_type = Some(0);
            let mut world = fixture.world(3);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let me = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            let far = world.spawn(2, 1, 6.5, 3.5, None).unwrap();
            let near = world.spawn(2, 1, 5.5, 3.5, None).unwrap();
            let town = world.spawn(2, 4, 3.5, 8.5, None).unwrap();
            let unit = |id: u32| *world.unit(id).unwrap();
            let scorer = Scorer {
                rows: &SHIPPED,
                enemy: Some(2),
                members: 0,
                fighters: 0,
                breach: None,
                wonder: false,
            };
            assert_eq!(score_target(&world, &SHIPPED, &unit(me), &unit(far)), 11, "5 + 5 + 1");
            let scored = evaluate(&world, scorer, &unit(me), &unit(far));
            assert!((scored - 66.938_9).abs() < 1.0e-3, "{scored}");
            let building = evaluate(&world, scorer, &unit(me), &unit(town));
            assert!(building < 0.0, "a building that cannot move scores below: {building}");
            let listed = [town, far, near];
            let mine = unit(me);
            let mut best = |lists: (&[u32], &[u32]), current| {
                find_best(&mut world, scorer, lists, &mine, current).0.map(|f| f.0)
            };
            assert_eq!(best((&listed, &[]), None), Some(near));
            assert_eq!(best((&listed, &[]), Some(far)), Some(far));
            assert_eq!(best((&[], &[town]), None), Some(town));
            runs.push((scored, building, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// The crowding factor (slot 2's last, 00461d7a): the enemy fighter of
    /// `units_score_their_targets` with three attack goals on it keeps 1 − 3 × 0.068 of its
    /// 66.939, whatever the sub-group's units per fighter; a building scoring below zero sinks by
    /// 1 + 2 × 0.068; a count of 15 is held to 0.98. No count, no change.
    #[test]
    fn crowded_targets_score_less() {
        use targeting::{SHIPPED, Scorer, evaluate};
        let mut fixture = sub_group_fixture();
        fixture.classes[4].combat_type = Some(0);
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let me = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let far = world.spawn(2, 1, 6.5, 3.5, None).unwrap();
        let town = world.spawn(2, 4, 3.5, 8.5, None).unwrap();
        let alone = Scorer {
            rows: &SHIPPED,
            enemy: Some(2),
            members: 0,
            fighters: 0,
            breach: None,
            wonder: false,
        };
        let grouped = Scorer { members: 10, fighters: 2, ..alone };
        let score = |world: &World<'_>, scorer, t: u32| {
            evaluate(world, scorer, world.unit(me).unwrap(), world.unit(t).unwrap())
        };
        let (plain, building) = (score(&world, alone, far), score(&world, alone, town));
        let crowd = |world: &mut World<'_>, id: u32, count: u32| {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).crowding = count;
        };
        crowd(&mut world, far, 3);
        crowd(&mut world, town, 2);
        let kept = f64::from(score(&world, alone, far)) / f64::from(plain);
        assert!((kept - (1.0 - 3.0 * f64::from(0.068f32))).abs() < 1.0e-6, "{kept}");
        assert_eq!(score(&world, grouped, far), score(&world, alone, far), "q = 5 ≥ 3");
        let sunk = f64::from(score(&world, alone, town)) / f64::from(building);
        assert!((sunk - (1.0 + 2.0 * f64::from(0.068f32))).abs() < 1.0e-6, "{sunk}");
        crowd(&mut world, far, 15);
        let held = f64::from(score(&world, alone, far)) / f64::from(plain);
        assert!((held - (1.0 - f64::from(0.98f32))).abs() < 1.0e-5, "{held}");
        crowd(&mut world, far, 0);
        assert_eq!(score(&world, alone, far), plain, "no count, no change");
    }

    /// The class and unit fields the sort score reads (`notes/computer_players.md` 5.3): a
    /// siege attacker (kind 20) scores object 0x2f exactly 40 above a twin of another index
    /// (`+0x61e`); a land transport carrying two units scores 2 × 5 above an empty one
    /// (`+0x70`); a building in the walls' set 9 that cannot move, scoring below zero, is
    /// scaled by 2.1 instead of 1.4 (`+0x612`). The same twice.
    #[test]
    fn scores_read_occupants_walls_and_flagged_objects() {
        use targeting::{SHIPPED, Scorer, evaluate};
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = sub_group_fixture();
            fixture.classes[4].combat_type = Some(0);
            fixture.classes[4].counter_kinds = [0; 3];
            fixture.classes[4].unit_class = 2;
            let fighter = fixture.classes[1];
            fixture.classes.resize(48, fighter);
            fixture.classes[45] =
                crate::classes::Class { unit_class: 16, transport_capacity: 10, ..fighter };
            fixture.classes[46] = crate::classes::Class { unit_kind: 20, ..fighter };
            let mut walls = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
            let plain = {
                let mut world = fixture.world(3);
                world.set_war(1, 2, true);
                let me = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
                let town = world.spawn(2, 4, 3.5, 8.5, None).unwrap();
                let scorer = Scorer {
                    rows: &SHIPPED,
                    enemy: Some(2),
                    members: 0,
                    fighters: 0,
                    breach: None,
                    wonder: false,
                };
                evaluate(&world, scorer, world.unit(me).unwrap(), world.unit(town).unwrap())
            };
            walls[9][0] |= 1 << 4;
            fixture.sets = walls;
            let mut world = fixture.world(3);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let me = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            let town = world.spawn(2, 4, 3.5, 8.5, None).unwrap();
            let siege = world.spawn(1, 46, 3.5, 4.5, None).unwrap();
            let flagged = world.spawn(2, 47, 6.5, 4.5, None).unwrap();
            let twin = world.spawn(2, 1, 6.5, 4.5, None).unwrap();
            let carrier = world.spawn(2, 45, 6.5, 3.5, None).unwrap();
            let empty = world.spawn(2, 45, 6.5, 3.5, None).unwrap();
            for x in [5.5f32, 7.5] {
                let id = world.spawn(2, 1, x, 6.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                let aboard = world.unit_mut(index);
                aboard.held = true;
                aboard.ferry = crate::transport::Ferry::Carried { transport: carrier };
                world.moved(index);
                world.rostered(index);
            }
            let scorer = Scorer {
                rows: &SHIPPED,
                enemy: Some(2),
                members: 0,
                fighters: 0,
                breach: None,
                wonder: false,
            };
            let score = |a: u32, t: u32| {
                evaluate(&world, scorer, world.unit(a).unwrap(), world.unit(t).unwrap())
            };
            let bonus = score(siege, flagged) - score(siege, twin);
            assert!((bonus - 40.0).abs() < 1.0e-3, "+0x61e: {bonus}");
            let carried = score(me, carrier) - score(me, empty);
            assert!((carried - 10.0).abs() < 1.0e-3, "two occupants: {carried}");
            let wall = score(me, town);
            assert!(plain < 0.0 && wall < 0.0, "below zero: {plain}, {wall}");
            assert!((wall / plain - 1.5).abs() < 1.0e-4, "2.1 over 1.4: {wall} {plain}");
            runs.push((bonus, carried, wall, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// The fixture of the legs tests: a 32-tile map, soldiers that cannot enter deep water and
    /// fit a ship (population 1), and a ship (class 5, unit class 18) with room for four that
    /// sails deep water only.
    fn legs_fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        let fighter = fixture.classes[1];
        fixture.classes[2] =
            crate::classes::Class { unit_class: 4, unit_kind: 2, tech_id: 9000, ..fighter };
        (fixture.classes[4].hit_points, fixture.classes[4].unit_class) = (5000, 2);
        let deep = usize::from(crate::map::TILE_CLASS_DEEP_WATER);
        fixture.classes[1].passes[deep] = false;
        fixture.classes[1].fits[2] = true;
        fixture.classes[1].population = 1;
        let mut ship = fixture.classes[1];
        ship.unit_class = crate::transport::KINDS[2];
        (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 2.0, 2.0);
        (ship.attack, ship.combat_type, ship.hit_points) = (0.0, None, 200);
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[deep] = true;
        ship.fits = [false; 4];
        fixture.classes.push(ship);
        fixture
    }

    /// Runs the world and the groups from `from` to `to` ms, the groups every half second.
    fn run_groups(
        (computers, computer): (&Computers<'_>, &mut Computer),
        world: &mut World<'_>,
        (from, to): (u32, u32),
    ) {
        let mut now = from;
        while now < to {
            for _ in 0..10 {
                world.step();
            }
            now += 500;
            computers.update_groups(computer, world, now);
        }
    }

    /// An attack's legs on land (`notes/computer_players.md` 5.2.2, 5.2.5, 5.2.6): two soldiers
    /// rally on tile (8, 16) and, entering state 0 with no task, take the tile of player 2's
    /// only building as a kind 2 region (00455ecf). Condition 1018 holds (both sub-sectors
    /// exist), so 0 → 1004 → 2000, whose entry queries the land route planner (slot 94): done at
    /// once, its route holds the centres of the three sub-sectors from the units' to the one
    /// beside the building's (whose kind the mask refuses, so the search ends beside it). Half a
    /// second later condition 1004 reads them into legs (slot 95), the first dropped as it lies
    /// in the units' own area; 2003 takes (17, 17) and 2001 walks it (the units sent there).
    /// Moved there and idle, they take (23, 16); moved beside the region and idle, the last leg
    /// gone, 2001's dispatch holds them there (10000); with no enemy fighters slot 113 ends the
    /// region (3011 → 0), and the next pass through 1004 drops the task, so state 0 takes the
    /// same region, already done, and falls back to a guard post. The same twice.
    #[test]
    fn an_attack_walks_its_legs_to_its_region() {
        use groups::{ARRIVE, CROSS, IDLE, KIND_REGION, LEG, NEXT_LEG, ROUTE};
        use intelligence::LAND;
        let mut attributes = attributes();
        attributes[13] = Attribute { first: 400, second: 400, third: -1.0 };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = legs_fixture();
            // The building weighs in the influence grid, so the region is arrived at (slot
            // 105 wants the task player's influence in the location's cell).
            fixture.classes[4].threat_value = 2;
            let mut world = fixture.world(7);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            world.spawn(2, 4, 26.5, 16.5, None).unwrap();
            let soldiers = [8.5f32, 9.5].map(|x| world.spawn(1, 1, x, 16.5, None).unwrap());
            let computers = sub_group_computers(&world, &attributes);
            let mut computer = computers.computer(&world, 1);
            computer.attacked_once = true;
            let mission = (groups::Mission::Attack, 2, (20, 20), None);
            assert_eq!(computers.form_group(&mut world, 1, mission, &soldiers), Some(0));
            let now = gather_and_rally(&computers, &mut computer, &mut world);
            let land = || world.groups.sub((1, 0, LAND));
            let task = (land().kind, land().active, land().location, land().point);
            assert_eq!(task, (KIND_REGION, true, (25, 15), (8, 16)), "the building's low corner");
            let mut state = |world: &mut World<'_>, at: u32| {
                computers.update_groups(&mut computer, world, at);
                world.groups.sub((1, 0, LAND))
            };
            assert_eq!(state(&mut world, now).state, CROSS, "1018");
            let routed = state(&mut world, now + 2500);
            assert_eq!((routed.state, routed.legs, routed.done), (ROUTE, 0, true), "queried");
            let found = &routed.route[..usize::from(routed.found)];
            assert_eq!(found, [(10, 17), (17, 17), (23, 16)], "the route's centres");
            // The half second is the updates' that begin in 2000 (00449855), not its entry's.
            assert_eq!(routed.next_ms, now + 5000, "a whole wait before the first");
            let read = state(&mut world, now + 5000);
            assert_eq!((read.state, read.leg, read.legs), (NEXT_LEG, (17, 17), 1), "1004");
            assert_eq!((read.query, read.route[0]), (0, (23, 16)), "released, one leg left");
            assert_eq!(state(&mut world, now + 7500).state, LEG, "the leg walked");
            // State 2001's entry places them in formation (`computer::formation`): each on the
            // ring of radius 1 round the leg's tile.
            let sent = |world: &World<'_>, id: u32, to: (u16, u16)| {
                world.unit(id).is_some_and(|u| {
                    matches!(u.order, crate::units::Order::Move { goal: (x, y) }
                        if x.abs_diff(to.0) <= 1 && y.abs_diff(to.1) <= 1)
                        || matches!(
                            u.goal.target,
                            crate::behavior::Target::Location { x, y, .. }
                                if x.abs_diff(to.0) <= 1 && y.abs_diff(to.1) <= 1
                        )
                })
            };
            let put = |world: &mut World<'_>, xs: [f32; 2], y: f32| {
                for (id, x) in soldiers.iter().zip(xs) {
                    let index = world.index_of(*id).unwrap();
                    let unit = world.unit_mut(index);
                    (unit.x, unit.y, unit.order) = (x, y, crate::units::Order::Idle);
                    unit.goal = crate::behavior::Goal::default();
                    world.moved(index);
                }
            };
            assert!(soldiers.iter().all(|s| sent(&world, *s, (17, 17))), "both sent on");
            put(&mut world, [16.5, 17.5], 17.5);
            let next = state(&mut world, now + 10_000);
            assert_eq!((next.state, next.leg, next.legs), (NEXT_LEG, (23, 16), 0), "settled");
            assert_eq!(state(&mut world, now + 12_500).state, LEG, "the last leg walked");
            assert!(soldiers.iter().all(|s| sent(&world, *s, (23, 16))), "both sent on");
            put(&mut world, [23.5, 24.5], 16.5);
            // 2001's dispatch comes first: no leg left and at the point.
            assert_eq!(state(&mut world, now + 15_000).state, ARRIVE, "held at the region");
            assert!(soldiers.iter().all(|s| !sent(&world, *s, (26, 16))), "near: no order");
            assert_eq!(state(&mut world, now + 17_500).state, IDLE, "3011: the region done");
            assert_eq!(state(&mut world, now + 20_000).state, CROSS, "1018 again");
            let fallen = state(&mut world, now + 22_500);
            let task = (fallen.state, fallen.kind, fallen.location);
            // No region is left, so the guard post (`ChooseGuardPost_004769f7`) takes a random
            // point of the units' area, kind 1, as its last resort.
            assert_eq!((task.0, task.1), (IDLE, groups::KIND_DEFEND), "done, so a guard post");
            assert_ne!(task.2, (8, 16), "not the rally point");
            runs.push((world.groups.all_words(), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// A crossing (`notes/computer_players.md` 5.2.6): a channel of deep water three tiles wide
    /// at x = 15..17 splits the map; two soldiers west of it attack player 2's building east of
    /// it. The region is reachable since they fit a ship, and the route's query cuts its legs at
    /// the water. Slot 146 makes a sea-transport sub-group whose request the pool's idle ship
    /// fills, and slot 97 chooses the landing on the far shore at once; the soldiers walk to the
    /// coast, want it (2004), board (8000, 2005), ride (2006) and are set down east of the channel;
    /// with nobody left aboard (4002) the link ends and the transport disbands, its ship back with
    /// the personnel. With no ship at all the request orders one from the unit manager and the
    /// sub-group waits. The same twice.
    #[test]
    fn an_attack_crosses_water_by_ship() {
        use groups::{ABOARD, BOARD};
        use intelligence::LAND;
        let mut attributes = attributes();
        attributes[13] = Attribute { first: 400, second: 400, third: -1.0 };
        let mut runs = Vec::new();
        for afloat in [true, true, false] {
            let mut fixture = legs_fixture();
            let transport = training::sea_transport(0).unwrap();
            fixture.classes.resize(usize::from(transport) + 1, crate::classes::Class::default());
            fixture.classes[usize::from(transport)] =
                crate::classes::Class { tech_id: 9070, unit_kind: 9, ..fixture.classes[5] };
            let tech = crate::techs::Tech {
                id: 9070,
                object: i32::from(transport),
                producers: [4, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            };
            fixture.techs.insert(fixture.techs.partition_point(|t| t.id < 9070), tech);
            // A radius, so the soldiers find room to land (`FUN_0062e201`).
            fixture.classes[1].inner_collision_sphere = 0.5;
            let mut world = fixture.world(11);
            for y in 0..32 {
                for x in 15..18 {
                    if world.map().tile(x, y).is_some() {
                        assert!(world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER));
                    }
                }
            }
            world.analyze_map();
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            world.spawn(2, 4, 26.5, 16.5, None).unwrap();
            let ship = afloat.then(|| {
                let ship = world.spawn(1, transport, 16.5, 12.5, None).unwrap();
                world.add_to_personnel(1, ship);
                ship
            });
            let soldiers = [10.5f32, 11.5].map(|x| world.spawn(1, 1, x, 16.5, None).unwrap());
            let computers = sub_group_computers(&world, &attributes);
            let mut computer = computers.computer(&world, 1);
            computer.attacked_once = true;
            let mission = (groups::Mission::Attack, 2, (20, 20), None);
            assert_eq!(computers.form_group(&mut world, 1, mission, &soldiers), Some(0));
            let now = gather_and_rally(&computers, &mut computer, &mut world);
            assert_eq!(world.groups.view((1, 0, LAND)).location, (25, 15), "across the water");
            let mut seen = [false; 2];
            let mut at = now;
            for _ in 0..240 {
                run_groups((&computers, &mut computer), &mut world, (at, at + 500));
                at += 500;
                let land = world.groups.sub((1, 0, LAND));
                if land.state == BOARD {
                    let sea = world.groups.sub((1, 0, usize::from(land.partner) - 1));
                    assert_eq!(usize::from(sea.partner), LAND + 1, "linked both ways");
                    assert_eq!(sea.carrier, transport_group::BY_SEA, "by sea");
                    assert!(land.landing.0 > 17, "the far shore, chosen while ashore");
                    let held = sea.count() + sea.held_count();
                    assert_eq!((held, sea.open_count()), if afloat { (1, 0) } else { (0, 1) });
                    seen[0] = true;
                }
                // The transport puts it in 2006 and its own update may take it on to 2007 at once.
                if [ABOARD, groups::STRAGGLING].contains(&land.state) {
                    seen[1] = true;
                }
                let landed =
                    soldiers.iter().all(|s| world.unit(*s).is_some_and(|u| !u.held && u.x > 18.0));
                let riding = [ABOARD, groups::STRAGGLING].contains(&land.state);
                if seen[1] && landed && !riding {
                    break;
                }
            }
            assert_eq!(seen, [true, afloat], "boarded, and rode with a ship");
            if !afloat {
                let live = usize::from(computer.request_count);
                let asked = computer.requests[..live].iter().any(|r| r.class == transport);
                assert!(asked, "a ship asked of the unit manager");
                continue;
            }
            let land = world.groups.sub((1, 0, LAND));
            assert!(land.partner == 0 && !land.crossing, "the transport let go");
            run_groups((&computers, &mut computer), &mut world, (at, at + 6000));
            let subs = &world.groups.subs(1, 0);
            assert!(subs.iter().all(|s| s.carrier == 0), "the transport disbanded");
            assert!(world.unit(ship.unwrap()).is_some_and(|u| u.alive), "its ship lives");
            for soldier in soldiers {
                let unit = world.unit(soldier).unwrap();
                assert!(!unit.held && unit.x > 18.0, "set down east: {}", unit.x);
            }
            runs.push((world.groups.all_words(), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// Condition 1020 (slot 91, `notes/computer_players.md` 5.2.5): three soldiers rallying on
    /// medium draw one fraction at their first update in 1001; at most 0.65 switches the
    /// formation to mode 9 and ends the rally at once, and the group's split order then draws
    /// its coin, U(0, 2), but finds one cluster and splits nothing; above, the mode becomes 10
    /// and the rally ends as the units arrive. Across seeds both outcomes occur; each seed
    /// gives the same groups and checksum twice. (Seeds are spread: the first draws of small seeds
    /// are small.)
    #[test]
    fn a_rally_may_switch_its_formation() {
        use groups::{FORMATION_CLUSTERS, FORMATION_TRIED, IDLE};
        use intelligence::LAND;
        let mut attributes = attributes();
        attributes[13] = Attribute { first: 400, second: 400, third: -1.0 };
        let mut seen = [false; 2];
        for seed in 1..64u32 {
            if seen == [true, true] {
                break;
            }
            let mut runs = Vec::new();
            for _ in 0..2 {
                let mut fixture = sub_group_fixture();
                let mut world = fixture.world(seed.wrapping_mul(0x9e37_79b9));
                let soldiers = [3.5f32, 4.5, 5.5].map(|x| world.spawn(1, 1, x, 3.5, None).unwrap());
                let computers = sub_group_computers(&world, &attributes);
                let mut computer = computers.computer(&world, 1);
                let mission = (groups::Mission::Attack, 2, (8, 8), None);
                assert_eq!(computers.form_group(&mut world, 1, mission, &soldiers), Some(0));
                gather_and_rally(&computers, &mut computer, &mut world);
                let land = world.groups.sub((1, 0, LAND));
                assert_eq!((land.state, land.count(), land.active), (IDLE, 3, true), "no split");
                assert!([FORMATION_CLUSTERS, FORMATION_TRIED].contains(&land.formation));
                seen[usize::from(land.formation == FORMATION_CLUSTERS)] = true;
                runs.push((world.groups.all_words(), world.checksum()));
            }
            assert_eq!(runs[0], runs[1], "the same game twice");
        }
        assert_eq!(seen, [true, true], "both outcomes");
    }

    /// Falling back (3004, `virtual_73` and `virtual_6`): before the player's first attack, a
    /// land sub-group meeting player 2's soldiers more than six tiles from player 1's town falls
    /// back on entering the fight: its units are sent to the town's tile, its location becomes
    /// that tile and its enemy list is forgotten. Once the player has attacked, the same
    /// sub-group fights instead. The same twice.
    #[test]
    fn a_fight_far_from_home_falls_back_before_the_first_attack() {
        use groups::{FIGHT, RETREAT};
        use intelligence::LAND;
        let mut attributes = attributes();
        attributes[13] = Attribute { first: 400, second: 400, third: -1.0 };
        let mut runs = Vec::new();
        for attacked in [false, false, true] {
            let mut fixture = sub_group_fixture();
            let mut world = fixture.world(11);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            world.sees_all = 1 << 1;
            world.spawn(1, 4, 3.5, 3.5, None).unwrap();
            for (x, y) in [(9.5f32, 8.5f32), (8.5, 8.5)] {
                world.spawn(2, 1, x, y, None).unwrap();
            }
            let soldiers =
                [(8.5f32, 7.5f32), (9.5, 7.5)].map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
            let computers = sub_group_computers(&world, &attributes);
            let mut computer = computers.computer(&world, 1);
            computer.attacked_once = attacked;
            let mission = (groups::Mission::Attack, 2, (10, 10), None);
            assert!(computers.form_group(&mut world, 1, mission, &soldiers).is_some());
            let now = gather_and_rally(&computers, &mut computer, &mut world);
            computers.update_groups(&mut computer, &mut world, now);
            let land = world.groups.sub((1, 0, LAND));
            // Slot 63 places them in formation (`computer::formation`): each on the ring of
            // radius 1 round the tile.
            let home = |world: &World<'_>, id: u32| {
                world.unit(id).is_some_and(|u| {
                    matches!(u.order, crate::units::Order::Move { goal: (x, y) }
                        if x.abs_diff(3) <= 1 && y.abs_diff(3) <= 1)
                        || matches!(
                            u.goal.target,
                            crate::behavior::Target::Location { x, y, .. }
                                if x.abs_diff(3) <= 1 && y.abs_diff(3) <= 1
                        )
                })
            };
            let sent = soldiers.iter().all(|s| home(&world, *s));
            runs.push((land.state, land.location, land.enemy_count, sent, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (state, location, listed, sent, _) = runs[0];
        assert_eq!((state, location, listed, sent), (RETREAT, (3, 3), 0, true), "home");
        assert_eq!((runs[2].0, runs[2].3), (FIGHT, false), "after the first attack, a fight");
    }

    /// Whether a unit is sent at `target`, by goal or by order.
    fn groups_aim(unit: &crate::units::Unit, target: u32) -> bool {
        matches!(unit.goal.target, crate::behavior::Target::Unit { id, .. } if id == target)
            || unit.order == crate::units::Order::Attack { target }
    }

    /// Military aid: player 2, a human at peace with the computer player 1, has a town centre
    /// with three of player 3's soldiers beside it. The defence update makes a package for it
    /// (threat 1: player 2 fields nothing armed) with no expiry (a human ally), and a defence
    /// group (`BuildTownDefenseGroup` 004753a9) the selection fills with two of the four pooled
    /// soldiers, posted at the town. The next look is 30 s on; then the package re-sends, finds
    /// the town threatened and is kept, with its next re-send 20 s on. The defenders' sub-group
    /// gathers its request (1000), rallies and, listing player 3's soldiers (player 1 sees the
    /// map), fights (3000), its first unit attacking one of them. When player 2 is at war with
    /// player 1 nobody is aided. The same twice.
    #[test]
    fn computer_players_aid_their_allies() {
        use groups::{FIGHT, Mission};
        let mut attributes = attributes();
        attributes[20] = Attribute { first: 0, second: 0, third: 0.5 };
        attributes[69] = Attribute { first: 0, second: 0, third: 0.1 };
        attributes[88] = Attribute { first: 35, second: 35, third: 20.0 };
        attributes[89] = Attribute { first: 1, second: 1, third: 0.0 };
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut runs = Vec::new();
        for allied in [true, true, false] {
            let mut fixture = Fixture::new();
            fixture.players = 4;
            (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
            let mut world = fixture.world(23);
            for (a, b) in [(1, 3), (3, 1), (2, 3), (3, 2)] {
                world.set_war(a, b, true);
            }
            world.set_war(1, 2, !allied);
            world.set_war(2, 1, !allied);
            // Player 1 sees the town's attackers: shared sight with allies is not ported.
            world.sees_all = 1 << 1;
            world.spawn(2, 4, 6.5, 6.5, None).unwrap();
            for (x, y) in [(8.5f32, 8.5f32), (9.5, 8.5), (8.5, 9.5)] {
                world.spawn(3, 1, x, y, None).unwrap();
            }
            for x in [3.5f32, 4.5, 5.5, 6.5] {
                let id = world.spawn(1, 1, x, 3.5, None).unwrap();
                world.personnel[1].insert(1, id);
            }
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            (computer.activities, computer.favorite) = (1 << 6, Some(1));
            computers.defense(&mut computer, &mut world, 1000);
            let first = (world.aid[1][0], computer.defense_ms);
            let mut states = Vec::new();
            for second in 2..=12u32 {
                for _ in 0..20 {
                    world.step();
                }
                computers.update_groups(&mut computer, &mut world, second * 1000);
                states.push(world.groups.sub((1, 0, intelligence::LAND)));
            }
            let defending = world.groups.group(1, 0).mission == Some(Mission::Defend);
            let land = world.groups.sub((1, 0, intelligence::LAND));
            let aimed = land.members.first().and_then(|m| m.target);
            let owner = aimed.and_then(|t| world.unit(t)).map(|u| u.owner);
            computers.defense(&mut computer, &mut world, 31_000);
            let later = (world.aid[1][0], computer.defense_ms, defending, owner);
            runs.push((first, states, later, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let ((package, look), states, (later, next_look, defending, owner), _) = runs[0].clone();
        assert_eq!((package.ally, package.listed().len(), package.expiry_ms), (2, 1, 0));
        assert!(
            (package.threat - 1.0).abs() < 1.0e-6,
            "nothing armed to offset: {}",
            package.threat
        );
        assert_eq!(look, 31_000, "the next look 30 s on");
        let defenders = states.last().unwrap();
        assert_eq!((defenders.count(), defenders.state), (2, FIGHT), "two defenders fight");
        assert_eq!(defenders.post, groups::POST_TOWN, "posted at the town");
        let first_state = states.first().unwrap();
        assert_eq!(
            (first_state.held_count(), first_state.state),
            (2, groups::GATHER),
            "gathered first"
        );
        assert!(defending, "a defence group");
        assert_eq!(owner, Some(3), "at one of the town's attackers");
        assert_eq!(later.ally, 2, "kept while threatened");
        assert_eq!(later.next_ms, 31_000 + 20_000, "re-sent, threatened: 20 s");
        assert_eq!(next_look, 51_000, "the look follows the re-send");
        assert_eq!(runs[2].0.0.ally, 0, "no aid for an enemy");
    }

    /// The sea share: with every on-map tile water but a dry corner, and a target with no
    /// ships, the share is U(0.85, 1.15) times the water fraction over 2 (our ships plus 2). The
    /// batch of five splits by the shares, `k = trunc(5 x sea)` to sea; land has no candidate,
    /// and with 100 water tiles or fewer the sea cannot take it, so it returns to land counted
    /// twice, as the original adds it; the sea's `k` go to a drawn ship (class 3). The same
    /// twice.
    #[test]
    fn the_selector_builds_ships_on_water_maps() {
        let attributes = attributes();
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let fighter = fixture.classes[1];
            fixture.classes[3] =
                crate::classes::Class { unit_class: 4, unit_kind: 2, tech_id: 9000, ..fighter };
            let mut world = fixture.world(17);
            let (mut wet, mut dry) = (0u32, 0u32);
            for y in 0..12 {
                for x in 0..12 {
                    let corner = x + y < 9;
                    let class = if corner { 0 } else { crate::map::TILE_CLASS_DEEP_WATER };
                    let on = world.map_mut().set_class(x, y, class);
                    (wet, dry) = (wet + u32::from(on && !corner), dry + u32::from(on && corner));
                }
            }
            world.analyze_map();
            assert!(wet > 0 && dry > 0, "{wet} wet, {dry} dry");
            // The map's edge line is an area of its own, counted with the land.
            let (wet, dry) = selector::tiles(&world);
            assert!(wet > 0 && wet <= 100 && dry > 0, "{wet} wet, {dry} dry");
            world.spawn(2, 2, 3.5, 3.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            computers.refresh_selector_files(&mut world, (1, 2), 50);
            let shares = computers.shares(&mut world, (1, 2));
            let (sea, fraction) = (shares[intelligence::SEA], wet as f32 / (wet + dry) as f32);
            assert!(sea >= 0.85 * fraction / 2.0 - 1.0e-5, "{shares:?}");
            assert!(sea <= 1.15 * fraction / 2.0 + 1.0e-5, "{shares:?}");
            assert!((shares[intelligence::LAND] - (1.0 - sea)).abs() < 1.0e-6, "land the rest");
            let selection = computers.select(&mut world, &computer, 2, (5, 100));
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a count")]
            let k = (sea * 5.0) as u32;
            assert!(k > 0, "some ships: {sea}");
            assert_eq!((selection.count, selection.classes[0]), (1, (3, k)), "{selection:?}");
            assert_eq!(selection.land, 2 * (5 - k), "land's count twice");
            runs.push((shares, selection, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// The fixture's research tech 9100 renumbered 1100, whose thousands file it in the first
    /// epoch's queue as the original files research (`QueueResearch` 00485f57: `id / 1000 - 1`;
    /// 9100 would wait for epoch 8).
    fn first_epoch_research(fixture: &mut Fixture) {
        for tech in fixture.techs.iter_mut().filter(|t| t.id == 9100) {
            tech.id = 1100;
        }
        fixture.techs.sort_by_key(|t| t.id);
        assert!(fixture.techs.iter().any(|t| t.id == 1100), "renumbered");
    }

    /// The fixture with techs 1101 to 1103 added beside 1100: four research techs at the town
    /// centre, none a gather-rate upgrade, all free. With `upgrade`, also 1150, a citizens'
    /// gather-rate upgrade costing `upgrade` gold.
    fn research_fixture(upgrade: Option<i32>) -> Fixture {
        let mut fixture = Fixture::new();
        first_epoch_research(&mut fixture);
        let base = *fixture.techs.iter().find(|t| t.id == 1100).unwrap();
        for id in [1101, 1102, 1103] {
            let at = fixture.techs.partition_point(|t| t.id < id);
            fixture.techs.insert(at, crate::techs::Tech { id, research_event: -1, ..base });
        }
        if let Some(gold) = upgrade {
            let first = u16::try_from(fixture.event_effects.len()).unwrap();
            let effect = crate::effects::Effect {
                kind: 2,
                object: 0x20,
                attribute: 0x1a,
                add: 1.0,
                ..Default::default()
            };
            fixture.effects.push(effect);
            fixture.event_effects.push(u16::try_from(fixture.effects.len() - 1).unwrap());
            fixture.events.push(crate::effects::Event { first, count: 1 });
            let event = i32::try_from(fixture.events.len() - 1).unwrap();
            let mut costs = [0; STOCKPILE_SLOTS];
            costs[5] = gold;
            let at = fixture.techs.partition_point(|t| t.id < 1150);
            let upgrade = crate::techs::Tech { id: 1150, research_event: event, costs, ..base };
            fixture.techs.insert(at, upgrade);
        }
        assert!(fixture.techs.windows(2).all(|w| w[0].id < w[1].id), "still sorted");
        fixture
    }

    /// Plays two minutes of a computer player with a town centre and every resource in hand
    /// (food enough that training citizens leaves some) on `fixture`; returns the techs researched
    /// (by id), the candidates (by id) at 50 s and at the end, and the checksum.
    fn research_run(fixture: &mut Fixture, seed: u32) -> (Vec<i32>, Vec<i32>, Vec<i32>, u64) {
        let mut attributes = attributes();
        // Attribute 15, research every 100 s; attribute 23 does not change it on medium.
        attributes[15] = Attribute { first: 100, second: 0, third: 0.0 };
        // Combat's gold threshold (attribute 63) out of reach, so the plan's second list holds
        // research (2) alone and every plan runs it (`ComputeActivityPlan` 0042f912).
        attributes[63] = Attribute { first: 1_000_000, second: 0, third: 0.0 };
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let mut world = fixture.world(seed);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 1000, 100, 100, 500, 100]);
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let ids = |world: &World<'_>| {
            let research = world.research[1];
            let candidates = &research.candidates[..usize::from(research.count)];
            candidates.iter().map(|p| world.rules.techs[usize::from(*p)].id).collect::<Vec<_>>()
        };
        let mut early = Vec::new();
        for tick in 0..2400 {
            world.step_with(&mut |w| computers.step(w));
            if tick == 1000 {
                early = ids(&world);
            }
        }
        let techs = world.rules.techs;
        // Techs making objects are researched by the units placed (`EEPlayer::AddUnit`), not
        // chosen, so only the research techs are listed.
        let researched = (0..techs.len())
            .filter(|p| techs[*p].object < 0)
            .filter(|p| world.researched(1, u16::try_from(*p).unwrap()))
            .map(|p| techs[p].id)
            .collect();
        (researched, early, ids(&world), world.checksum())
    }

    /// The research order: the candidates are the four research techs in the tree's order
    /// (techs making objects are not candidates). Nothing is researched at 50 s, as the first
    /// random research comes one 100 s interval after the first think. By two minutes one tech
    /// was queued and started, chosen after the candidates were shuffled with the game's
    /// generator: it left the candidates, which keep the shuffled order of the rest. The same
    /// seed gives the same game twice; across seeds, more than one tech is chosen first.
    #[test]
    fn research_follows_a_shuffled_order() {
        let mut first = std::collections::BTreeSet::new();
        for seed in 1..=8u32 {
            let (researched, early, late, checksum) =
                research_run(&mut research_fixture(None), seed);
            let again = research_run(&mut research_fixture(None), seed);
            assert_eq!(
                (&researched, &early, &late, checksum),
                (&again.0, &again.1, &again.2, again.3)
            );
            assert_eq!(early, [1100, 1101, 1102, 1103], "the tree's order, before any draw");
            assert_eq!(researched.len(), 1, "one research in two minutes: {researched:?}");
            assert_eq!(late.len(), 3, "the chosen one left the candidates");
            assert!(!late.contains(&researched[0]), "and is not among them");
            first.insert(researched[0]);
        }
        assert!(first.len() > 1, "the shuffle varies the choice: {first:?}");
    }

    /// Filing a research tech whose producer (the town centre, class 4) the player has none
    /// of asks for the producer first, a building queued (`QueueResearch` 00485f57), and files
    /// the tech; with a town centre standing nothing is asked.
    #[test]
    fn research_asks_for_its_missing_producer() {
        let attributes = attributes();
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        for standing in [false, true] {
            let mut fixture = research_fixture(None);
            // The town centre a building (unit class 2), so it is queued, not trained.
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(3);
            world.spawn(1, if standing { 4 } else { 2 }, 6.5, 6.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            // The unit manager's records (`computer::records`), which the filing asks.
            computers.start(&mut world);
            let mut computer = computers.computer(&world, 1);
            let tech = *world.rules.techs.iter().find(|t| t.id == 1100).unwrap();
            assert!(computers.producer_asked(&mut computer, &world, &tech), "filed either way");
            let asked = computer.requests[..usize::from(computer.request_count)]
                .iter()
                .any(|r| r.building && r.class == 4);
            assert_eq!(asked, !standing, "the town centre asked for only when none stands");
        }
    }

    /// The random research asks the computer player's `CanBuildTech` (004302e9 → 0055574d) with
    /// the price (`AttemptRandomResearch` 004858d9: count 1, afford, mode 3). A gather-rate
    /// upgrade at exactly the player's gold (500) passes it and is chosen first, and the strict
    /// price test (`FUN_0046d68f`, below the stock) then holds research back: nothing researched,
    /// the candidates never shuffled. One costing more (600) fails `CanBuildTech`, so the first
    /// pass finds nothing, the candidates are shuffled and another tech is researched. One
    /// costing less (400) is researched first.
    #[test]
    fn an_unaffordable_gathering_upgrade_holds_research_back() {
        let (researched, _, late, _) = research_run(&mut research_fixture(Some(500)), 3);
        assert!(researched.is_empty(), "nothing researched: {researched:?}");
        assert_eq!(late, [1100, 1101, 1102, 1103, 1150], "unshuffled");
        let (researched, _, _, _) = research_run(&mut research_fixture(Some(600)), 3);
        assert!(!researched.is_empty(), "another researched");
        assert!(!researched.contains(&1150), "not the upgrade: {researched:?}");
        let (researched, _, late, _) = research_run(&mut research_fixture(Some(400)), 3);
        assert_eq!(researched, [1150], "affordable, the upgrade first");
        assert_eq!(late, [1100, 1101, 1102, 1103], "and the others left unshuffled");
    }

    /// Own-town tasks: player 1, a computer player, has a town centre and four soldiers; player
    /// 2 fields only a citizen, so no army threatens the town and the task's enemy is player 2,
    /// the only hostile player, which leads the threat with no army (`ComputeTownThreat`). The
    /// town gets a package and a defence group (`BuildTownDefenseGroup` 004753a9) of the two
    /// pooled soldiers the selection chose, posted at the town with task kind 1, mode 2, and the
    /// package is still kept 30 s on, threat 0 and expired, because the town is ours and its
    /// group lives. It survives a save. At peace with everyone
    /// the town gets no task. The same game twice.
    #[test]
    fn computer_players_guard_their_own_towns() {
        use groups::Mission;
        let mut attributes = attributes();
        attributes[20] = Attribute { first: 0, second: 0, third: 0.5 };
        attributes[89] = Attribute { first: 1, second: 1, third: 0.0 };
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut runs = Vec::new();
        for war in [true, true, false] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
            fixture.classes[2].unit_class = 6;
            let mut world = fixture.world(29);
            world.set_war(1, 2, war);
            world.set_war(2, 1, war);
            world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            for x in [3.5f32, 4.5, 5.5, 6.5] {
                let id = world.spawn(1, 1, x, 3.5, None).unwrap();
                world.personnel[1].insert(1, id);
            }
            world.spawn(2, 2, 8.5, 8.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            (computer.activities, computer.favorite) = (1 << 6, Some(1));
            computers.defense(&mut computer, &mut world, 1000);
            let made = world.aid[1].iter().copied().find(|p| p.ally == 1);
            for second in 2..=31u32 {
                for _ in 0..20 {
                    world.step();
                }
                computers.update_groups(&mut computer, &mut world, second * 1000);
            }
            computers.defense(&mut computer, &mut world, 31_000);
            let kept = world.aid[1].iter().copied().find(|p| p.ally == 1);
            let mut bytes = std::vec![0u8; 1 << 20];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut other = Fixture::new();
            other.players = 3;
            let mut loaded = other.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(loaded.aid, world.aid, "as saved");
            assert!(*loaded.groups == *world.groups, "the groups as saved");
            let group = *world.groups.group(1, 0);
            let land = world.groups.sub((1, 0, intelligence::LAND));
            let count = world.groups.members(1, 0);
            runs.push((made, kept, (group, land, count), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (made, kept, (group, land, count), _) = runs[0].clone();
        let made = made.expect("a task at the town");
        assert_eq!(made.listed(), &[land.id], "its land sub-group");
        assert_eq!((group.mission, group.enemy), (Some(Mission::Defend), 2), "against player 2");
        assert_eq!(count, 2, "two defenders the selection chose");
        assert_eq!((land.post, land.kind, land.mode), (groups::POST_TOWN, 1, 2), "at the town");
        assert!(land.active, "an active task");
        assert!(made.threat == 0.0 && made.expiry_ms == 1000, "unthreatened, expiring at once");
        assert_eq!(kept.map(|p| (p.town, p.ids)), Some((made.town, made.ids)), "kept");
        assert!(runs[2].0.is_none(), "nobody hostile: no task");
    }

    /// The repair pass (`RepairBuildings` 0046d77d), on scripted citizens: a town center at
    /// half its 600 hit points is below 0.8 and takes the nearer of two idle citizens, which
    /// repairs it; a second at 500 of 600 (0.83) is left alone, and so is the farther citizen.
    /// The first think repairs (the timer starts at 0) and the next pass is 31 s later. The
    /// same twice.
    #[test]
    fn computer_players_repair_their_buildings() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            crate::behavior::with_citizen_script(
                |fixture| {
                    fixture.classes[2].repair_rate = 10.0;
                    fixture.classes[4].unit_class = 2;
                },
                |world| {
                    let attributes = attributes();
                    world.set_stockpile(1, [0, 0, 0, 100, 0, 0, 0]);
                    let hall = world.spawn(1, 4, 5.5, 5.5, Some(300)).unwrap();
                    let other = world.spawn(1, 4, 1.5, 6.5, Some(500)).unwrap();
                    let near = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
                    let far = world.spawn(1, 2, 6.5, 0.5, None).unwrap();
                    // At work: an idle citizen loses the repair as it is given
                    // (`repairs::tests::a_repair_waits_on_the_citizen_s_action`).
                    let tree = world.spawn(0, 3, 8.5, 3.5, None).unwrap();
                    [near, far].iter().for_each(|id| world.order_gather(1, *id, tree));
                    let computers = Computers::new(
                        world,
                        1 << 1,
                        &attributes,
                        estate_roster(),
                        Difficulty::Easy,
                    );
                    // The unit manager files the citizens as the players start.
                    computers.start(world);
                    let mut computer = computers.computer(world, 1);
                    assert_eq!(computer.repair_ms, 0, "the first think repairs");
                    let sent = computers.repair(&computer, world);
                    let site = |id: u32| repairing(world, id);
                    let (near_site, far_site) = (site(near), site(far));
                    for _ in 0..200 {
                        world.step();
                    }
                    let repaired = world.unit(hall).unwrap().hit_points;
                    let untouched = world.unit(other).unwrap().hit_points;
                    computers.economy(&mut computer, world, 0);
                    runs.push((
                        sent,
                        near_site,
                        far_site,
                        repaired,
                        untouched,
                        computer.repair_ms,
                        world.checksum(),
                    ));
                },
            );
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (sent, near_site, far_site, repaired, untouched, repair_ms, _) = runs[0];
        assert_eq!(sent, 1, "one damaged building, one citizen");
        assert!(near_site.is_some(), "the nearer citizen's goal is the hall");
        assert_eq!(far_site, None, "the farther one is left at work");
        assert!(repaired > 300, "the hall was repaired: {repaired}");
        assert_eq!(untouched, 500, "above 0.8 nobody repairs");
        assert_eq!(repair_ms, 31_000, "the next pass 31 s on");
    }

    /// The building at the head of `id`'s goals, when that is a build or repair.
    fn repairing(world: &World<'_>, id: u32) -> Option<u32> {
        match world.unit(id).unwrap().goal.target {
            crate::behavior::Target::Build { site, .. } => Some(site),
            _ => None,
        }
    }

    /// The repair pass takes the nearest free citizen on the building's own area
    /// (`FUN_0046ea9c`): with a column of deep water at x = 4, the nearer citizen, west of the
    /// hall across the water, is passed over for one farther east, on the hall's land.
    /// With the water gone (the map analysed again) the western one is taken. The same twice.
    #[test]
    fn repairs_take_a_citizen_on_the_building_s_land() {
        let mut runs = Vec::new();
        for water in [true, true, false] {
            crate::behavior::with_citizen_script(
                |fixture| {
                    fixture.classes[2].repair_rate = 10.0;
                    fixture.classes[4].unit_class = 2;
                },
                |world| {
                    if water {
                        for y in 0..12 {
                            if world.map().tile(4, y).is_some() {
                                let deep = crate::map::TILE_CLASS_DEEP_WATER;
                                assert!(world.map_mut().set_class(4, y, deep));
                            }
                        }
                        world.analyze_map();
                    }
                    assert_eq!(world.area_at((3, 5)) != world.area_at((5, 5)), water);
                    let attributes = attributes();
                    // Its low corner, the tile the area is read at, is east of the water.
                    let hall = world.spawn(1, 4, 6.5, 5.5, Some(300)).unwrap();
                    let west = world.spawn(1, 2, 3.5, 5.5, None).unwrap();
                    let east = world.spawn(1, 2, 8.5, 5.5, None).unwrap();
                    // Both at work, the action an order to gather gives.
                    let tree = world.spawn(0, 3, 8.5, 8.5, None).unwrap();
                    [west, east].iter().for_each(|id| world.order_gather(1, *id, tree));
                    let computers = Computers::new(
                        world,
                        1 << 1,
                        &attributes,
                        estate_roster(),
                        Difficulty::Easy,
                    );
                    computers.start(world);
                    let computer = computers.computer(world, 1);
                    assert_eq!(computers.repair(&computer, world), 1, "one building, one citizen");
                    let sent = |id: u32| repairing(world, id).is_some();
                    runs.push((sent(west), sent(east), world.unit(hall).is_some()));
                },
            );
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        assert_eq!(runs[0], (false, true, true), "the citizen on the hall's land");
        assert_eq!(runs[2], (true, false, true), "one land: the nearest");
    }

    /// A new epoch researches the computer player's kind-7 techs of that epoch for nothing
    /// (`RefreshForNewEpoch` 0043d330): at the first think nothing (the start did it); after
    /// moving to epoch 1, its upgrade line 2010 is researched with no stock spent, its plain
    /// tech 2020 is not, and epoch 2's upgrade 3010 waits. The same twice.
    #[test]
    fn a_new_epoch_researches_the_upgrade_lines() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            let attributes = attributes();
            let mut fixture = Fixture::new();
            let base = *fixture.techs.iter().find(|t| t.id == 9100).unwrap();
            for (id, kind, epoch) in [(2010, 7, 1u8), (2020, 0, 1), (3010, 7, 2)] {
                let at = fixture.techs.partition_point(|t| t.id < id);
                let tech = crate::techs::Tech { id, kind, epoch, research_event: -1, ..base };
                fixture.techs.insert(at, tech);
            }
            let mut world = fixture.world(3);
            world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 50, 50, 50, 50, 50]);
            let computers =
                Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            let position = |world: &World<'_>, id| {
                u16::try_from(world.rules.techs.iter().position(|t| t.id == id).unwrap()).unwrap()
            };
            computers.military(&mut computer, &mut world, 0);
            let before = world.researched(1, position(&world, 2010));
            world.set_epoch(1, 1);
            computers.military(&mut computer, &mut world, 1000);
            let after = [2010, 2020, 3010].map(|id| world.researched(1, position(&world, id)));
            runs.push((before, after, world.player(1).unwrap().stockpile, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (before, after, stockpile, _) = runs[0];
        assert!(!before, "nothing at the first think");
        assert_eq!(after, [true, false, false], "epoch 1's upgrade line only");
        assert_eq!(stockpile, [0, 0, 50, 50, 50, 50, 50], "for nothing");
    }

    /// The plan timer (`SetNextPlanTime` 0043dcf4) stores the sum as a float: 30 s after 0 is
    /// 30000; after 2^24 + 1 ms the sum 16807217 lies halfway on the float grid of 2 and goes
    /// to the even 16807216, a millisecond early, where integers would give 16807217.
    #[test]
    fn the_plan_timer_rounds_through_a_float() {
        let attributes = attributes();
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        let computers =
            Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
        assert_eq!(computers.next_plan_ms(0), 30_000, "attribute 68's 30 s");
        assert_eq!(computers.next_plan_ms((1 << 24) + 1), 16_807_216, "on the float grid");
        assert_eq!(computers.next_plan_ms(1000), 31_000, "exact below 2^24");
    }

    /// A save (`crate::saving`) puts the plan off: the next think times it attribute 68's 30 s
    /// from then (`EEComputerPlayer::Save` 0043ded9 clears `+0xef6`, which `Think` 0043f91a
    /// finds), and takes its own time as the building counts' (`+0x74`, `Save_0046dc72`). The
    /// marks go with a save of the port's own, and a game not saved keeps its timers.
    #[test]
    fn a_save_times_the_plan_and_the_counts_again() {
        let attributes = attributes();
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let computers =
            Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
        let think = |world: &mut World<'_>, now: u32, mut computer: Computer| {
            computers.first_think(&mut computer, world, now);
            computers.think(&mut computer, world, now);
            computer
        };
        let first = computers.computer(&world, 1);
        let first = think(&mut world, 1000, first);
        assert_eq!(first.plan_ms, 31_000, "the first think's plan");
        let second = think(&mut world, 2000, first);
        assert_eq!(second.plan_ms, 31_000, "kept by a think with no save");
        let counts = second.counts_ms;
        computers.put(&mut world, second);
        world.game_saved();
        world.game_saved();
        let held = computers.computer(&world, 1);
        assert!(held.replan && held.counted, "marked, however often");
        assert_eq!((held.plan_ms, held.counts_ms), (31_000, counts), "no timer moved yet");
        let mut words = Vec::new();
        held.visit(&mut |word| words.push(word));
        let mut words = words.into_iter();
        let mut read = Computer::BLANK;
        assert_eq!(read.read(&mut || words.next(), 1), Some(()), "the words are whole");
        assert_eq!(read, held, "the marks are saved");
        let third = think(&mut world, 3000, held);
        assert_eq!((third.plan_ms, third.replan), (33_000, false), "timed again, once");
        assert_eq!((third.counts_ms, third.counted), (3000, false), "as if just counted");
        assert_eq!(think(&mut world, 4000, third).plan_ms, 33_000, "and kept from there");
    }

    /// The computer player's `CanBuildTech` (004302e9): an available power (kind 5) is refused,
    /// the same tech as a plain research passes, and an epoch's id passes outright, even one the
    /// player could not research.
    #[test]
    fn computer_players_never_research_powers() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let plain = *world.rules.techs.iter().find(|t| t.id == 9100).unwrap();
        assert!(world.available(1, &plain), "the fixture's tech is open");
        let power = crate::techs::Tech { kind: crate::techs::POWER_KIND, ..plain };
        assert!(research::can_build_tech(&world, 1, &plain), "a plain research");
        assert!(!research::can_build_tech(&world, 1, &power), "never a power");
        let epoch = crate::techs::Tech { id: 13, ..plain };
        assert!(research::can_build_tech(&world, 1, &epoch), "an epoch's id outright");
        world.set_epoch(1, 0);
        assert!(research::can_build_tech(&world, 1, &epoch), "whatever the player's epoch");
    }

    /// The Cheat toggle's cost hook (`AdjustCost` 00430fbd): with the shipped reduction
    /// (attribute 67's third 1.0 on medium, attribute 96's 1 and 1 on easy and hard), a computer
    /// player's costs are a hundredth through a float store, then rounded ties to even: 50 to 0,
    /// 150 to 2, 250 to 2, 200 to 2. Cheat off, they are whole; a human's are never touched; a
    /// negative amount is held at 0. Paying and refunding take the hundredth.
    #[test]
    fn the_cheat_toggle_scales_a_computer_player_s_costs() {
        let mut attributes = attributes();
        attributes[67] = Attribute { first: -1, second: -1, third: 1.0 };
        attributes[96] = Attribute { first: 1, second: 1, third: 0.0 };
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        assert_eq!(world.adjust_cost(1, 200), 200, "no computer yet");
        for difficulty in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, estate_roster(), difficulty);
            computers.lend_cost_reduction(&mut world);
            assert_eq!(world.adjust_cost(1, 200), 2, "a hundredth");
            assert_eq!(world.adjust_cost(1, 50), 0, "a half, to even");
            assert_eq!(world.adjust_cost(1, 150), 2, "one and a half, to even");
            assert_eq!(world.adjust_cost(1, 250), 2, "two and a half, to even");
            assert_eq!(world.adjust_cost(2, 200), 200, "a human pays in full");
        }
        world.ai_toggles[1] &= !crate::world::AI_CHEAT;
        assert_eq!(world.adjust_cost(1, 200), 200, "Cheat off");
        assert_eq!(world.adjust_cost(1, -5), 0, "held at 0");
        world.ai_toggles[1] |= crate::world::AI_CHEAT;
        world.player_state_mut(1).stockpile = [0, 0, 100, 0, 0, 0, 0];
        assert!(!world.pay(1, &[0, 0, 20_000, 0, 0, 0, 0]), "200 is more than 100");
        assert!(world.pay(1, &[0, 0, 300, 0, 0, 0, 0]), "a hundredth of 300");
        assert_eq!(world.player(1).unwrap().stockpile[2], 97, "3 taken");
        let refund = world.adjusted(1, &[0, 0, 300, 0, 0, 0, 0]);
        assert_eq!(refund, [0, 0, 3, 0, 0, 0, 0], "what was paid comes back");
    }

    /// A difficulty that is none of the three, as a trigger's Set AI Variable can write
    /// (005b0679): the modifiers take it for medium (their 1.0) and so does the population
    /// limit's share, the other attributes by difficulty give the third, the deathmatch's scales
    /// are 1.0 and the island timer is 60,000 minutes, wrapping.
    #[test]
    fn a_difficulty_past_hard_is_medium_to_some_and_hard_to_others() {
        let attributes = attributes();
        let world_of = &mut Fixture::new();
        world_of.players = 3;
        let world = world_of.world(3);
        let of = |raw: i32| {
            let difficulty = variables::difficulty_of(raw);
            Computers::new(&world, 1 << 1, &attributes, estate_roster(), difficulty)
        };
        for raw in [-1, 3, 7] {
            let other = of(raw);
            assert_eq!(other.modifier_x87(29).store(), 1.0, "medium's modifier");
            assert_eq!(other.by_difficulty(LIMIT_SHARE), of(1).by_difficulty(98));
            assert_eq!(other.by_difficulty(116), of(2).by_difficulty(116), "hard's");
            assert_eq!(other.whole_by_difficulty(115), of(2).whole_by_difficulty(115), "hard's");
            assert_eq!(other.catch_up_bounds(), of(1).catch_up_bounds(), "unscaled");
            assert_eq!((other.deathmatch_scale(122), other.deathmatch_scale(123)), (1.0, 1.0));
            assert_eq!(other.island_expansion_ms(5), 3_600_000_005, "sixty thousand minutes");
        }
    }

    /// The hit hook (slot 33, 0043163c): player 2, at war with player 1, strikes player 1's
    /// citizen and town centre; the time is stamped, the citizen and building flags are set and
    /// player 1 is at war. With no stock at all, the flags alone let activity 6 run. Exactly
    /// 60 s after the last hit it is still at war; a millisecond later, with no attack under
    /// way, it cools to contact and the flags clear. A blow from a player at peace marks no war.
    /// The same game twice gives the same state.
    #[test]
    fn hits_put_a_computer_player_at_war_and_cool_down() {
        let attributes = attributes();
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[2].unit_class = 6;
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(7);
            world.set_war(1, 2, true);
            let center = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            let enemy = world.spawn(2, 1, 8.5, 6.5, None).unwrap();
            let computers =
                Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
            for _ in 0..10 {
                world.step();
            }
            let slot = |w: &World<'_>, id: u32| {
                u32::try_from(w.units().iter().position(|u| u.id == id).unwrap()).unwrap()
            };
            let now = world.tick() * crate::time::TICK_MILLISECONDS;
            for target in [citizen, center] {
                world.harm(slot(&world, target), 1, enemy);
            }
            computers.take_hits(&mut world);
            let mut computer = computers.computer(&world, 1);
            assert_eq!(computer.hit_ms, now, "the time of the hit");
            assert!(computer.hit_building && computer.hit_citizen, "both flags");
            assert_eq!(world.war(1).state, 2, "at war");
            assert_eq!(world.war(1).attack_goals, 0, "no attack of its own");
            world.player_state_mut(1).stockpile = [0; STOCKPILE_SLOTS];
            computers.plan(&mut computer, &mut world, now);
            assert_eq!(computer.activities, 1 << 6, "defense alone, from the flags");
            computer.plan_ms = now + 70_000;
            computers.war(&mut computer, &mut world, now + 60_000);
            assert_eq!(world.war(1).state, 2, "not yet: strictly over 60 s");
            assert_eq!(computer.plan_ms, now + 70_000, "nor a plan before its time");
            computers.war(&mut computer, &mut world, now + 60_001);
            assert_eq!(world.war(1).state, 1, "cooled to contact");
            assert_eq!(computer.plan_ms, 0, "and the plan is due at once (004413f3)");
            assert!(!computer.hit_building && !computer.hit_citizen, "flags cleared");
            computers.put(&mut world, computer);
            world.set_war(1, 2, false);
            world.harm(slot(&world, citizen), 1, enemy);
            computers.take_hits(&mut world);
            let computer = computers.computer(&world, 1);
            assert_eq!(world.war(1).state, 1, "a blow at peace marks no war");
            assert!(computer.hit_citizen, "but the flag is set");
            runs.push((world.checksum(), computers.hash(0)));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// The first think (`FUN_0043f91a`): attribute 101's 100 extra resources go to gold and
    /// iron, and the island expansion timer is set to attribute 121's medium 6 minutes after the
    /// think. The epoch frequency modifier is attribute 29's (1.0 on medium) unless the game is
    /// a deathmatch, when it is attribute 107's third times 0.01 (`+0xbec`).
    #[test]
    fn the_first_think_adds_the_extra_resources() {
        let mut attributes = attributes();
        attributes[101] = Attribute { first: 100, second: 0, third: 0.0 };
        attributes[121] = Attribute { first: 8, second: 6, third: 4.0 };
        attributes[107] = Attribute { first: 150, second: 70, third: 40.0 };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(5);
            world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            world.player_state_mut(1).stockpile = [0; STOCKPILE_SLOTS];
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, estate_roster(), Difficulty::Medium);
            world.step();
            let now = world.tick() * crate::time::TICK_MILLISECONDS;
            computers.step(&mut world);
            let computer = computers.computer(&world, 1);
            assert!(computer.thought, "thought once");
            assert_eq!(computer.island_ms, now + 6 * 60_000, "attribute 121, medium");
            let stockpile = world.player(1).unwrap().stockpile;
            assert_eq!((stockpile[5], stockpile[6]), (100, 100), "gold and iron");
            runs.push((world.checksum(), computers.hash(0)));
            assert_eq!(computers.epoch_frequency_modifier().double(), 1.0, "medium's 1");
            assert!(is_deathmatch(4, false), "preset 4 with the flag clear");
            assert!(!is_deathmatch(4, true) && !is_deathmatch(3, false));
            computers.set_deathmatch(true);
            let deathmatch = computers.epoch_frequency_modifier().store();
            assert!((0.399..0.401).contains(&deathmatch), "attribute 107's third: {deathmatch}");
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// The catch-up (00431533) runs inside the human's research, for every computer player in
    /// slot order (`OnTechResearched` 0055a569): human 3 reaches epoch 3; computer 1, at epoch 1
    /// with its epoch time far off, takes attribute 102's 1 to 12 minutes from now; computer 2,
    /// already at epoch 3, keeps its time but still draws. Two draws in all; epoch 9 draws a
    /// minute or two whatever the attributes.
    #[test]
    fn the_catch_up_runs_as_a_human_reaches_an_epoch() {
        let mut attributes = attributes();
        attributes[102] = Attribute { first: 1, second: 12, third: 0.0 };
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        world.set_epoch(1, 1);
        world.set_epoch(2, 3);
        world.set_epoch(3, 3);
        let mut computers =
            Computers::new(&world, 0b110, &attributes, estate_roster(), Difficulty::Medium);
        computers.lend_cost_reduction(&mut world);
        assert_eq!(world.computer_state.catch_up[1], Some((60_000, 720_000)), "lent");
        for player in [1, 2] {
            let mut computer = computers.computer(&world, player);
            computer.epoch_ms = u32::MAX;
            computers.put(&mut world, computer);
        }
        let before = world.random_state();
        world.epoch_researched(3, 3);
        let mut replay = rts_engine::random::Random::with_state(before);
        let first = replay.integer_stored(60_000, 720_000);
        let _second = replay.integer_stored(60_000, 720_000);
        assert_eq!(world.random_state(), replay.state(), "a draw a computer player");
        let now = world.tick() * crate::time::TICK_MILLISECONDS;
        let first = u32::try_from(first).unwrap() + now;
        assert_eq!(computers.computer(&world, 1).epoch_ms, first, "behind: replaced");
        assert_eq!(computers.computer(&world, 2).epoch_ms, u32::MAX, "level: kept");
        world.set_epoch(3, 9);
        world.epoch_researched(3, 9);
        let ms = computers.computer(&world, 1).epoch_ms - now;
        assert!((60_000..=120_000).contains(&ms), "a minute or two: {ms}");
    }

    /// The plan's two lists (`ComputeActivityPlan` 0042f912): at peace with the attack past and
    /// no stone, the first list holds citizens' gathering (1), defense (6) and exploration (7)
    /// only, so two of the second list's houses (9), research (2) and combat (8) run, chosen by
    /// its shuffle: two draws. Over seeds every one of the three is sometimes left out, and one
    /// seed gives the same plan twice.
    #[test]
    fn the_plan_shuffles_its_second_list() {
        let attributes = attributes();
        let mut left_out = [false; 10];
        for seed in 0..24u32 {
            let mut plans = Vec::new();
            for _ in 0..2 {
                let mut fixture = Fixture::new();
                let mut world = fixture.world(seed);
                world.set_stockpile(1, [0, 0, 500, 500, 0, 500, 500]);
                let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
                let computers =
                    Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
                let mut computer = computers.computer(&world, 1);
                (computer.attack_ms, computer.epoch_ms) = (0, u32::MAX);
                let before = world.random_state();
                computers.plan(&mut computer, &mut world, 1000);
                assert_ne!(world.random_state(), before, "the shuffle draws");
                plans.push(computer.activities);
            }
            assert_eq!(plans[0], plans[1], "one seed, one plan");
            let plan = plans[0];
            assert_eq!(
                plan & (1 << 1 | 1 << 6 | 1 << 7),
                1 << 1 | 1 << 6 | 1 << 7,
                "the first list"
            );
            assert_eq!(plan & (1 << 3 | 1 << 0 | 1 << 4), 0, "the attack is past; no stone");
            assert_eq!(plan.count_ones(), 5, "attribute 66 + 1 run");
            for activity in [9, 2, 8] {
                left_out[activity] |= plan >> activity & 1 == 0;
            }
        }
        assert!(left_out[9] && left_out[2] && left_out[8], "each sometimes left out");
    }

    /// With starting-resources preset 5 the plan runs every activity whatever the stockpile, and
    /// draws nothing (0042f912, `IsGameTypeFive` 00431156); preset 4 is the deathmatch.
    #[test]
    fn unlimited_resources_plan_every_activity() {
        let attributes = attributes();
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0; 7]);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let before = world.random_state();
        computers.set_resources(Some(4));
        assert!(computers.deathmatch && !computers.unlimited, "the deathmatch");
        computers.set_resources(Some(5));
        assert!(computers.unlimited && !computers.deathmatch, "unlimited");
        computers.plan(&mut computer, &mut world, 1000);
        assert_eq!(computer.activities, 0b11_1101_1111, "every activity but 5, which has no flag");
        assert_eq!(world.random_state(), before, "no draw");
    }

    /// `SetNextAttackTime` (0043dd2f): the first attack is attribute 1's 20 to 40 minutes, plus
    /// attribute 18's per epoch of the game's span, held to attribute 19's bounds; a later one
    /// is attribute 6's, plus attribute 22's third per epoch, rounded.
    #[test]
    fn attacks_are_timed_by_the_epochs_and_held_to_bounds() {
        let mut attributes = attributes();
        attributes[19] = Attribute { first: 0, second: 299, third: 0.0 };
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut fixture = Fixture::new();
        let mut world = fixture.world(9);
        world.set_epochs_from_settings(1, 0, 4);
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let at = computers.next_attack_ms(&mut world, 1, 1000, true);
        assert!((1000 + 20 * 60_000..=1000 + 40 * 60_000).contains(&at), "20 to 40 minutes");
        assert_eq!((at - 1000) % 60_000, 0, "whole minutes");
        attributes[18] = Attribute { first: 3, second: 0, third: 0.0 };
        attributes[22] = Attribute { first: 0, second: 0, third: 0.5 };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let at = computers.next_attack_ms(&mut world, 1, 0, true);
        assert!((35 * 60_000..=55 * 60_000).contains(&at), "plus 3 for each of 5 epochs: {at}");
        let later = computers.next_attack_ms(&mut world, 1, 0, false);
        // 14 to 17, plus round(0.5 × 5) = 2 (ties to even).
        assert!((16 * 60_000..=19 * 60_000).contains(&later), "later: {later}");
        attributes[19] = Attribute { first: 25, second: 30, third: 0.0 };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let held = computers.next_attack_ms(&mut world, 1, 0, false);
        assert_eq!(held, 25 * 60_000, "held up to attribute 19's first");
        let held = computers.next_attack_ms(&mut world, 1, 0, true);
        assert_eq!(held, 30 * 60_000, "held down to attribute 19's second");
    }

    /// Set AI Variable reaches the attack timer (`computer::variables`): case 6 posts a
    /// re-timing, which the next step makes at the effect's time with the player's new range
    /// (5 to 5 minutes, after its first think a later attack, which marks the first attack
    /// done); case 21 holds only the later
    /// attacks (here up to 3 minutes), case 19 only the first; another player keeps the table.
    #[test]
    fn ai_variables_retime_the_attack_with_the_new_range() {
        use super::variables::Values;
        let mut attributes = attributes();
        attributes[19] = Attribute { first: 0, second: 299, third: 0.0 };
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(9);
        let mut computers = Computers::new(&world, 0b110, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        computer.thought = true;
        computers.put(&mut world, computer);
        let five = Values { first: 5, second: 5, float: 0.0 };
        assert!(world.ai_variables.set(1, 6, five, (1, 2000)));
        assert_eq!(computers.take_retimes(&mut world), 1, "player 1 re-timed");
        let retimed = computers.computer(&world, 1);
        assert_eq!(retimed.attack_ms, 2000 + 5 * 60_000, "from 2000");
        assert!(retimed.attacked_once, "a later attack's timer sets `+0xf05`");
        let three = Values { first: 3, second: 1, float: 0.0 };
        assert!(world.ai_variables.set(1, 21, three, (1, 0)));
        computers.load_player(&world, 1);
        assert_eq!(computers.next_attack_ms(&mut world, 1, 0, false), 3 * 60_000, "held");
        let first = computers.next_attack_ms(&mut world, 1, 0, true);
        assert!(first >= 20 * 60_000, "the first attack keeps attribute 19's bounds");
        computers.load_player(&world, 2);
        assert_eq!(computers.attributes, attributes, "player 2 reads the table");
        assert_eq!(computers.take_retimes(&mut world), 0, "taken once");
    }

    /// The launcher runs whatever the plan and re-times the attack even when it makes no group
    /// (`LaunchAttacks` 0046f4ff): with combat (activity 8) off and no enemy in sight, a due
    /// attack is re-timed to a later one (attribute 6's 14 to 17 minutes), and the Airport's
    /// flag (`+0xf05`) is set; but not while the base is unset.
    #[test]
    fn a_due_attack_is_retimed_without_a_group() {
        let attributes = attributes();
        let mut fixture = Fixture::new();
        let mut world = fixture.world(4);
        world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        // A Town Center alone sets no base, and the launcher passes over an unset one whole,
        // its re-timing too (0046f5d8).
        let mut computer = computers.computer(&world, 1);
        (computer.attack_ms, computer.activities, computer.thought) = (500, 0, true);
        computers.military(&mut computer, &mut world, 1000);
        assert!(!computer.attacked_once && computer.attack_ms == 500, "no base, no launch");
        // A citizen sets the base.
        world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        computers.military(&mut computer, &mut world, 1000);
        assert!(computer.attacked_once, "the later timer's flag");
        assert!((1000 + 14 * 60_000..=1000 + 17 * 60_000).contains(&computer.attack_ms));
    }

    /// The original's queues grow, so a request past the last place stops the game: left out, its
    /// building would be built there and not here.
    #[test]
    #[should_panic(expected = "the requests of a computer player are full: 24576, 24576 fit")]
    fn a_request_past_the_last_place_stops_the_game() {
        let attributes = attributes();
        let mut fixture = Fixture::new();
        let mut world = fixture.world(4);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let request = Request { class: 4, ..NO_REQUESTS[0] };
        for at in usize::from(computer.request_count)..=REQUESTS_MAX {
            computer.file(at, request);
        }
    }
}
